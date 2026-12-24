//! The two APIs League itself serves on this machine: the client (LCU) and the running game.

use crate::ddragon::DDragon;
use crate::insight::Perf;
use crate::model::*;
use anyhow::{Context, Result, bail};
use reqwest::Method;
use reqwest::blocking::Client;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;

/// Certificate checks are off because Riot self-signs both servers, so this client must only
/// ever be used for 127.0.0.1.
pub fn loopback_client() -> Result<Client> {
    Ok(Client::builder()
        .danger_accept_invalid_certs(true)
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()?)
}

#[derive(Clone)]
pub struct Lcu {
    http: Client,
    base: String,
    password: String,
}

impl Lcu {
    pub fn connect(http: &Client) -> Option<Self> {
        lockfiles().into_iter().find_map(|path| {
            let (port, password) = parse_lockfile(&std::fs::read_to_string(path).ok()?)?;
            let lcu = Lcu { http: http.clone(), base: format!("https://127.0.0.1:{port}"), password };
            lcu.get("/lol-gameflow/v1/gameflow-phase").ok().map(|_| lcu)
        })
    }

    fn request(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value> {
        let mut req =
            self.http.request(method, format!("{}{path}", self.base)).basic_auth("riot", Some(&self.password)).timeout(Duration::from_secs(10));
        if let Some(body) = body {
            req = req.json(&body);
        }
        let reply = req.send()?;
        let status = reply.status();
        let text = reply.text()?;
        let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if !status.is_success() {
            bail!("League client: {}", value["message"].as_str().unwrap_or(status.as_str()));
        }
        Ok(value)
    }

    fn get(&self, path: &str) -> Result<Value> {
        self.request(Method::GET, path, None)
    }

    pub fn phase(&self) -> Result<String> {
        Ok(self.get("/lol-gameflow/v1/gameflow-phase")?.as_str().unwrap_or("None").to_owned())
    }

    pub fn mode(&self) -> Mode {
        self.get("/lol-gameflow/v1/session").map_or(Mode::Other, |s| {
            let q = &s["gameData"]["queue"];
            Mode::of(q["mapId"].as_u64().or(s["map"]["id"].as_u64()).unwrap_or(0), q["gameMode"].as_str().unwrap_or_default())
        })
    }

    /// The champion cards ARAM deals you. Empty outside of that step.
    pub fn champion_cards(&self) -> Vec<u32> {
        self.get("/lol-lobby-team-builder/champ-select/v1/subset-champion-list").map(|v| champion_ids(&v)).unwrap_or_default()
    }

    pub fn account(&self) -> Result<Account> {
        let s = self.get("/lol-summoner/v1/current-summoner")?;
        let region = self.get("/riotclient/region-locale")?;
        let text = |k: &str| s[k].as_str().unwrap_or_default().to_owned();
        let puuid = text("puuid");
        if puuid.is_empty() {
            bail!("Not signed in yet");
        }
        Ok(Account {
            puuid,
            name: text("gameName"),
            region: region["region"].as_str().unwrap_or_default().to_owned(),
            icon: s["profileIconId"].as_u64().unwrap_or(0) as u32,
            level: s["summonerLevel"].as_u64().unwrap_or(0) as u32,
        })
    }

    /// The highest-mastery champion and the total mastery score, when the client reports them.
    pub fn mastery(&self) -> Option<(u32, u32)> {
        let list = self.get("/lol-champion-mastery/v1/local-player/champion-mastery").ok()?;
        let top = list.as_array()?.iter().max_by_key(|c| c["championPoints"].as_u64().unwrap_or(0))?;
        let champ = top["championId"].as_u64()? as u32;
        let score =
            self.get("/lol-champion-mastery/v1/local-player/champion-mastery-score").ok().and_then(|v| v.as_u64()).unwrap_or(0);
        Some((champ, score as u32))
    }

    pub fn champ_select(&self) -> Result<Game> {
        parse_champ_select(&self.get("/lol-champ-select/v1/session")?)
    }

    pub fn matches(&self) -> Result<Vec<MatchRow>> {
        let mut all: Vec<MatchRow> = Vec::new();
        for start in (0..100).step_by(20) {
            let path = format!(
                "/lol-match-history/v1/products/lol/current-summoner/matches?begIndex={start}&endIndex={}",
                start + 19
            );
            let page = match self.get(&path) {
                Ok(v) => parse_matches(&v),
                Err(e) if start == 0 => return Err(e),
                Err(_) => break,
            };
            if page.is_empty() || all.iter().any(|m| m.id == page[0].id) {
                break;
            }
            all.extend(page);
        }
        Ok(all)
    }

    /// Full scoreboard and minute-by-minute timeline. Modes without a timeline return null for it.
    pub fn match_detail(&self, id: i64) -> Result<(Value, Value)> {
        let game = self.get(&format!("/lol-match-history/v1/games/{id}"))?;
        let timeline = match self.get(&format!("/lol-match-history/v1/game-timelines/{id}")) {
            Ok(t) => t,
            Err(_) if game["mapId"].as_u64() != Some(11) => Value::Null,
            Err(e) => return Err(e),
        };
        Ok((game, timeline))
    }

    pub fn profile(&self, name: &str, tag: &str) -> Result<Profile> {
        let url = reqwest::Url::parse_with_params(
            &format!("{}/lol-summoner/v1/alias/lookup", self.base),
            &[("gameName", name), ("tagLine", tag)],
        )?;
        let alias = self.get(&format!("{}?{}", url.path(), url.query().unwrap_or_default()))?;
        let puuid = alias["puuid"].as_str().filter(|p| !p.is_empty()).context("Player not found")?;
        let ranked = self.get(&format!("/lol-ranked/v1/ranked-stats/{puuid}"))?;
        let history = self
            .get(&format!("/lol-match-history/v1/products/lol/{puuid}/matches?begIndex=0&endIndex=19"))
            .unwrap_or_default();
        let solo = parse_ranks(&ranked, 0).into_iter().next();
        let mut champs: Vec<ChampStat> = Vec::new();
        for m in parse_matches(&history) {
            match champs.iter_mut().find(|c| c.champ == m.champ) {
                Some(c) => {
                    c.play += 1;
                    c.win += m.win as u32;
                }
                None => champs.push(ChampStat { champ: m.champ, play: 1, win: m.win as u32 }),
            }
        }
        let games = history["games"]["games"].as_array().into_iter().flatten();
        let games = games
            .filter(|g| g["mapId"].as_u64() == Some(11) && g["gameDuration"].as_i64() >= Some(600))
            .map(|g| Perf::read(&g["participants"][0], g["gameDuration"].as_f64().unwrap_or(600.0) as f32 / 60.0, None))
            .collect();
        let solo = solo.unwrap_or_default();
        Ok(Profile {
            tier: Some(solo.tier).filter(|t| !t.is_empty()),
            division: solo.division,
            lp: solo.lp,
            wins: solo.wins,
            champs,
            games,
            season: false,
        })
    }

    pub fn ranks(&self) -> Result<Vec<RankSnapshot>> {
        let v = self.get("/lol-ranked/v1/current-ranked-stats")?;
        Ok(parse_ranks(&v, chrono::Utc::now().timestamp()))
    }

    /// Replaces only pages this app created; the player's own pages are never touched.
    pub fn import_runes(&self, page: &RunePage, title: &str) -> Result<()> {
        let pages = self.get("/lol-perks/v1/pages")?;
        for p in pages.as_array().into_iter().flatten() {
            let ours = p["name"].as_str().is_some_and(|n| n.starts_with("RSDeck") || n.starts_with("Riftdeck"));
            if ours && let Some(id) = p["id"].as_u64() {
                self.request(Method::DELETE, &format!("/lol-perks/v1/pages/{id}"), None)?;
            }
        }
        self.request(
            Method::POST,
            "/lol-perks/v1/pages",
            Some(json!({
                "name": format!("RSDeck: {title}"),
                "primaryStyleId": page.primary_style,
                "subStyleId": page.sub_style,
                "selectedPerkIds": page.perk_ids(),
                "current": true,
            })),
        )
        .context("Rune import failed. If every page slot is used, delete one page in the client")?;
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
pub struct Account {
    pub puuid: String,
    pub name: String,
    pub region: String,
    pub icon: u32,
    pub level: u32,
}

fn lockfiles() -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from(r"C:\Riot Games\League of Legends")];
    let installs = std::fs::read_to_string(r"C:\ProgramData\Riot Games\RiotClientInstalls.json").unwrap_or_default();
    if let Ok(v) = serde_json::from_str::<Value>(&installs) {
        let known = v["associated_client"].as_object().into_iter().flat_map(|m| m.keys());
        dirs.extend(known.filter(|d| d.contains("League of Legends")).map(PathBuf::from));
    }
    dirs.into_iter().map(|d| d.join("lockfile")).collect()
}

fn parse_lockfile(s: &str) -> Option<(u16, String)> {
    let mut parts = s.trim().split(':').skip(2);
    Some((parts.next()?.parse().ok()?, parts.next()?.to_owned()))
}

/// Accepts plain ids as well as objects that carry a `championId`.
fn champion_ids(v: &Value) -> Vec<u32> {
    let id = |x: &Value| x.as_u64().or(x["championId"].as_u64()).filter(|i| *i > 0).map(|i| i as u32);
    v.as_array().into_iter().flatten().filter_map(id).collect()
}

fn parse_champ_select(s: &Value) -> Result<Game> {
    let my_cell = s["localPlayerCellId"].as_i64().context("No champion select")?;
    let mut players = Vec::new();
    for (team, ally) in [("myTeam", true), ("theirTeam", false)] {
        for p in s[team].as_array().into_iter().flatten() {
            let id = |k: &str| p[k].as_i64().filter(|v| *v > 0).unwrap_or(0) as u32;
            let champ = match id("championId") {
                0 if ally => id("championPickIntent"),
                c => c,
            };
            players.push(Player {
                champ,
                role: Role::from_riot(p["assignedPosition"].as_str().unwrap_or_default()),
                ally,
                me: ally && p["cellId"].as_i64() == Some(my_cell),
                ..Default::default()
            });
        }
    }
    let actions = s["actions"].as_array().into_iter().flatten().flat_map(|a| a.as_array().into_iter().flatten());
    let locked_in = actions.into_iter().any(|a| {
        a["actorCellId"].as_i64() == Some(my_cell) && a["type"] == "pick" && a["completed"] == true
    });
    let mut pool = champion_ids(&s["benchChampions"]);
    pool.extend(champion_ids(&s["benchChampionIds"]));
    Ok(Game { stage: Stage::Select, players, time: 0.0, gold: 0.0, locked_in, mode: Mode::Other, pool })
}

pub fn live_game(http: &Client, dd: &DDragon) -> Result<Game> {
    let v: Value =
        http.get("https://127.0.0.1:2999/liveclientdata/allgamedata").send()?.error_for_status()?.json()?;
    parse_live(&v, dd)
}

fn parse_live(v: &Value, dd: &DDragon) -> Result<Game> {
    let all = v["allPlayers"].as_array().context("Game is still loading")?;
    let my_id = v["activePlayer"]["riotId"].as_str().unwrap_or_default();
    let is_me = |p: &Value| !my_id.is_empty() && p["riotId"].as_str() == Some(my_id);
    let my_team = all.iter().find(|p| is_me(p)).map(|p| p["team"].clone()).context("Spectating")?;
    let players = all
        .iter()
        .map(|p| {
            let score = |k: &str| p["scores"][k].as_u64().unwrap_or(0) as u32;
            let text = |k: &str| p[k].as_str().unwrap_or_default();
            let champ = dd.champ_by_raw(text("rawChampionName")).or_else(|| dd.champ_by_name(text("championName")));
            Player {
                name: text("riotIdGameName").to_owned(),
                tag: text("riotIdTagLine").to_owned(),
                champ: champ.map_or(0, |c| c.key),
                role: Role::from_riot(text("position")),
                ally: p["team"] == my_team,
                me: is_me(p),
                level: p["level"].as_u64().unwrap_or(0) as u32,
                kills: score("kills"),
                deaths: score("deaths"),
                assists: score("assists"),
                cs: score("creepScore"),
                items: p["items"].as_array().into_iter().flatten().filter_map(|i| Some(i["itemID"].as_u64()? as u32)).collect(),
                dead: p["isDead"] == true,
            }
        })
        .collect();
    Ok(Game {
        stage: Stage::Live,
        players,
        time: v["gameData"]["gameTime"].as_f64().unwrap_or(0.0) as f32,
        gold: v["activePlayer"]["currentGold"].as_f64().unwrap_or(0.0) as f32,
        locked_in: true,
        mode: Mode::of(
            v["gameData"]["mapNumber"].as_u64().unwrap_or(0),
            v["gameData"]["gameMode"].as_str().unwrap_or_default(),
        ),
        pool: Vec::new(),
    })
}

fn parse_matches(v: &Value) -> Vec<MatchRow> {
    let games = v["games"]["games"].as_array().into_iter().flatten();
    games
        .filter_map(|g| {
            let p = g["participants"].get(0)?;
            let s = &p["stats"];
            let stat = |k: &str| s[k].as_u64().unwrap_or(0) as u32;
            Some(MatchRow {
                id: g["gameId"].as_i64()?,
                ts: g["gameCreation"].as_i64()? / 1000,
                duration: g["gameDuration"].as_i64()?,
                queue: g["queueId"].as_i64().unwrap_or(0),
                champ: p["championId"].as_u64()? as u32,
                win: s["win"].as_bool()?,
                kills: stat("kills"),
                deaths: stat("deaths"),
                assists: stat("assists"),
                cs: stat("totalMinionsKilled") + stat("neutralMinionsKilled"),
                gold: stat("goldEarned"),
                damage: stat("totalDamageDealtToChampions"),
                vision: stat("visionScore"),
                items: (0..6).map(|i| stat(&format!("item{i}"))).filter(|i| *i != 0).collect(),
            })
        })
        .collect()
}

fn parse_ranks(v: &Value, ts: i64) -> Vec<RankSnapshot> {
    ["RANKED_SOLO_5x5", "RANKED_FLEX_SR"]
        .iter()
        .filter_map(|q| {
            let r = &v["queueMap"][q];
            let tier = r["tier"].as_str().filter(|t| !t.is_empty() && *t != "NONE" && *t != "UNRANKED")?;
            Some(RankSnapshot {
                ts,
                queue: q.to_string(),
                tier: tier.to_owned(),
                division: r["division"].as_str().unwrap_or_default().to_owned(),
                lp: r["leaguePoints"].as_i64().unwrap_or(0) as i32,
                wins: r["wins"].as_u64().unwrap_or(0) as u32,
                losses: r["losses"].as_u64().unwrap_or(0) as u32,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lockfile() {
        assert_eq!(parse_lockfile("LeagueClient:1234:54321:s3cret:https"), Some((54321, "s3cret".into())));
        assert_eq!(parse_lockfile(""), None);
    }

    #[test]
    fn rune_import_deletes_only_our_pages() {
        use std::io::{BufRead, BufReader, Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let log = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for _ in 0..3 {
                let (stream, _) = server.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let (mut first, mut line, mut length) = (String::new(), String::new(), 0);
                reader.read_line(&mut first).unwrap();
                while reader.read_line(&mut line).unwrap() > 2 {
                    if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                    line.clear();
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let reply = r#"[{"id":1,"name":"My page"},{"id":2,"name":"RSDeck: Ahri Mid"}]"#;
                write!(reader.get_mut(), "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{reply}", reply.len()).unwrap();
                seen.push((first.trim().to_owned(), String::from_utf8(body).unwrap()));
            }
            seen
        });
        let lcu = Lcu { http: loopback_client().unwrap(), base, password: "x".into() };
        let page = RunePage {
            primary_style: 8100,
            primary: vec![8112, 8139, 8140, 8106],
            sub_style: 8200,
            sub: vec![8210, 8226],
            shards: vec![5005, 5008, 5001],
            ..Default::default()
        };
        lcu.import_runes(&page, "Ahri vs Zed").unwrap();
        let seen = log.join().unwrap();
        assert_eq!(seen[1].0, "DELETE /lol-perks/v1/pages/2 HTTP/1.1");
        let sent: Value = serde_json::from_str(&seen[2].1).unwrap();
        assert_eq!(sent["name"], "RSDeck: Ahri vs Zed");
        assert_eq!(sent["selectedPerkIds"].as_array().unwrap().len(), 9);
        assert_eq!(sent["current"], true);
    }

    #[test]
    fn champ_select_finds_me_and_lock_in() {
        let s = json!({
            "localPlayerCellId": 2,
            "myTeam": [
                {"cellId": 1, "championId": 0, "championPickIntent": 64, "assignedPosition": "jungle"},
                {"cellId": 2, "championId": 103, "assignedPosition": "middle"}
            ],
            "theirTeam": [{"cellId": 5, "championId": 238, "assignedPosition": ""}, {"cellId": 6, "championId": 0}],
            "actions": [[{"actorCellId": 2, "type": "ban", "completed": true}],
                        [{"actorCellId": 2, "type": "pick", "completed": false}]]
        });
        let g = parse_champ_select(&s).unwrap();
        assert_eq!(g.me().unwrap().champ, 103);
        assert_eq!(g.me().unwrap().role, Some(Role::Mid));
        assert_eq!(g.players[0].champ, 64);
        assert!(!g.locked_in, "a completed ban is not a lock-in");
        assert_eq!(g.lane_opponent(Some(238)).unwrap().champ, 238);
    }

    #[test]
    fn a_real_aram_game_has_a_mode_and_no_lanes() {
        let v = serde_json::from_str(include_str!("../tests/fixtures/aram-live.json")).unwrap();
        let game = parse_live(&v, &DDragon::default()).unwrap();
        assert_eq!((game.mode, game.players.len()), (Mode::Aram, 10));
        assert_eq!(game.players.iter().filter(|p| p.ally).count(), 5);
        assert!(game.me().is_some() && game.players.iter().all(|p| p.role.is_none()));
    }

    #[test]
    fn aram_bench_and_cards_are_read() {
        let s = json!({
            "localPlayerCellId": 0, "benchEnabled": true,
            "benchChampions": [{"championId": 22, "isPriority": false}, {"championId": 99}],
            "myTeam": [{"cellId": 0, "championId": 51, "assignedPosition": ""}], "theirTeam": [], "actions": []
        });
        assert_eq!(parse_champ_select(&s).unwrap().pool, [22, 99]);
        assert_eq!(champion_ids(&json!([1, 0, 2])), [1, 2]);
        assert!(champion_ids(&json!({"message": "none"})).is_empty());
    }

    #[test]
    fn matches_combine_lane_and_jungle_cs() {
        let v = json!({"games": {"games": [{
            "gameId": 7, "gameCreation": 1_700_000_000_000_i64, "gameDuration": 1800, "queueId": 420,
            "participants": [{"championId": 103, "stats": {
                "win": true, "kills": 5, "deaths": 0, "assists": 7,
                "totalMinionsKilled": 200, "neutralMinionsKilled": 10, "item0": 3118, "item1": 0
            }}]
        }]}});
        let m = &parse_matches(&v)[0];
        assert_eq!((m.cs, m.ts, m.items.len()), (210, 1_700_000_000, 1));
        assert_eq!(m.kda(), 12.0);
    }

    /// Read-only check against a running client: cargo test live_client -- --ignored --nocapture
    #[test]
    #[ignore = "needs the League client"]
    fn live_client() {
        let lcu = Lcu::connect(&loopback_client().unwrap()).expect("League client is not running");
        let mine = lcu.matches().unwrap();
        println!("matches(): {}", mine.len());
        let me = lcu.account().unwrap().puuid;
        for m in mine.iter().filter(|m| m.queue == 420).take(1) {
            let (game, _) = lcu.match_detail(m.id).unwrap();
            for who in game["participantIdentities"].as_array().unwrap() {
                let p = &who["player"];
                if p["puuid"] == me.as_str() {
                    continue;
                }
                let found = lcu.profile(p["gameName"].as_str().unwrap(), p["tagLine"].as_str().unwrap());
                let line = found.map(|f| format!("{:?} {} {}W, {} champions, {} games", f.tier, f.division, f.wins, f.champs.len(), f.games.len()));
                println!("queue {}: {}", m.queue, line.unwrap_or_else(|e| format!("failed: {}", e.root_cause())));
            }
        }
    }
}