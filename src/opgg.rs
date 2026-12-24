use crate::ddragon::DDragon;
use crate::model::*;
use crate::store;
use anyhow::{Context, Result, anyhow, bail};
use reqwest::blocking::Client;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::time::Duration;

pub type Meta = HashMap<Role, Vec<MetaEntry>>;

fn call(http: &Client, tool: &str, mut arguments: Value) -> Result<Value> {
    arguments["client_app"] = json!(format!("rsdeck/{}", env!("CARGO_PKG_VERSION")));
    let reply: Value = http
        .post("https://mcp-api.op.gg/mcp")
        .header("Accept", "application/json, text/event-stream")
        .json(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": tool, "arguments": arguments }
        }))
        .send()
        .context("The build service is unreachable")?
        .error_for_status()?
        .json()?;
    if let Some(err) = reply.get("error") {
        bail!("Build service: {}", err["message"].as_str().unwrap_or("unknown error"));
    }
    let result = &reply["result"];
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    if result["isError"].as_bool() == Some(true) {
        bail!("Build service: {}", text.chars().take(160).collect::<String>());
    }
    parse_reply(text)
}

pub fn champion_param(display_name: &str) -> String {
    display_name
        .chars()
        .filter(|c| !matches!(c, '\'' | '.' | '’'))
        .map(|c| if c.is_alphanumeric() { c.to_ascii_uppercase() } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("_")
}

/// Riot offers no champion statistics, so these come from OP.GG and are saved for a few days or until the patch changes.
pub fn load_build(http: &Client, dd: &DDragon, key: BuildKey, keep: Duration) -> Result<Build> {
    let versus = key.versus.map_or("any".to_owned(), |v| v.to_string());
    let place = if key.mode == Mode::Aram { "aram-tier" } else { key.role.opgg() };
    let file = format!("cache/builds/{}/{}-{place}-{versus}.json", dd.version, key.champ);
    if let Some(saved) = store::load_json(&file, Some(keep)) {
        return Ok(saved);
    }
    let build = fetch_build(http, dd, key)?;
    let _ = store::save_json(&file, &build);
    Ok(build)
}

pub fn load_meta(http: &Client, dd: &DDragon, keep: Duration) -> Result<Meta> {
    let file = format!("cache/builds/{}/meta.json", dd.version);
    if let Some(saved) = store::load_json(&file, Some(keep)) {
        return Ok(saved);
    }
    let meta = fetch_meta(http, dd)?;
    let _ = store::save_json(&file, &meta);
    Ok(meta)
}

fn fetch_build(http: &Client, dd: &DDragon, key: BuildKey) -> Result<Build> {
    let name = |id| dd.champ(id).map(|c| champion_param(&c.name)).ok_or_else(|| anyhow!("Unknown champion {id}"));
    let me = name(key.champ)?;
    match key.versus {
        Some(enemy) => fetch_guide(http, &me, &name(enemy)?, key.role),
        None => {
            const SAMPLE: &str = "pick_rate,play,win}";
            let mut fields = vec![
                "data.summary.average_stats.{win_rate,play,tier,rank}".to_owned(),
                "data.strong_counters[].{champion_id,play,my_win_rate}".to_owned(),
                "data.weak_counters[].{champion_id,play,my_win_rate}".to_owned(),
                format!("data.skills.{{order[],{SAMPLE}"),
                format!(
                    "data.runes.{{primary_page_id,primary_rune_ids[],secondary_page_id,secondary_rune_ids[],stat_mod_ids[],{SAMPLE}"
                ),
            ];
            for f in [
                "summoner_spells", "starter_items", "boots", "core_items", "skill_masteries",
                "fourth_items[]", "fifth_items[]", "sixth_items[]",
            ] {
                fields.push(format!("data.{f}.{{ids[],{SAMPLE}"));
            }
            let reply = call(http, "lol_get_champion_analysis", json!({
                "game_mode": if key.mode == Mode::Aram { "aram" } else { "ranked" }, "champion": me, "position": key.role.opgg(),
                "desired_output_fields": fields,
            }))?;
            let mut build = build_from(&reply["data"]);
            // Only the matchup guide carries the full counter list, whichever opponent is asked for.
            if key.mode == Mode::Rift
                && let Some(any) = build.counters.first().and_then(|c| dd.champ(c.champ))
                && let Ok(guide) = fetch_guide(http, &me, &champion_param(&any.name), key.role)
                && guide.counters.len() > build.counters.len()
            {
                build.counters = guide.counters;
            }
            Ok(build)
        }
    }
}

fn fetch_guide(http: &Client, me: &str, enemy: &str, role: Role) -> Result<Build> {
    let reply = call(http, "lol_get_lane_matchup_guide", json!({
        "position": role.opgg(), "my_champion": me, "opponent_champion": enemy,
    }))?;
    Ok(build_from(&reply["data"]))
}

fn fetch_meta(http: &Client, dd: &DDragon) -> Result<Meta> {
    let fields: Vec<String> = Role::ALL
        .iter()
        .map(|r| format!("data.positions.{}[].{{champion,role_rate,win_rate,tier,play}}", r.opgg()))
        .collect();
    let reply = call(http, "lol_list_lane_meta_champions", json!({
        "position": "all", "desired_output_fields": fields,
    }))?;
    Ok(meta_from(&reply, dd))
}

fn meta_from(reply: &Value, dd: &DDragon) -> Meta {
    Role::ALL
        .iter()
        .map(|role| {
            let entries = list(&reply["data"]["positions"][role.opgg()])
                .iter()
                .filter_map(|v| {
                    Some(MetaEntry {
                        champ: dd.champ_by_name(v["champion"].as_str()?)?.key,
                        role_rate: num(&v["role_rate"]),
                        win_rate: num(&v["win_rate"]),
                        play: int(&v["play"]),
                        tier: int(&v["tier"]),
                    })
                })
                .collect();
            (*role, entries)
        })
        .collect()
}

pub fn fetch_profile(http: &Client, name: &str, tag: &str, region: &str) -> Result<Profile> {
    let reply = call(http, "lol_get_summoner_profile", json!({
        "game_name": name, "tag_line": tag, "region": region,
        "desired_output_fields": [
            "data.summoner.league_stats[].{game_type,win,lose}",
            "data.summoner.league_stats[].tier_info.{division,lp,tier}",
            "data.summoner.most_champions.champion_stats[].{id,play,win}",
        ],
    }))?;
    let s = &reply["data"]["summoner"];
    let solo = list(&s["league_stats"]).iter().find(|l| l["game_type"] == "SOLORANKED").cloned().unwrap_or_default();
    let tier = &solo["tier_info"];
    Ok(Profile {
        tier: tier["tier"].as_str().filter(|t| !t.is_empty()).map(str::to_owned),
        division: ["", "I", "II", "III", "IV"].get(int(&tier["division"]) as usize).unwrap_or(&"").to_string(),
        lp: int(&tier["lp"]) as i32,
        wins: int(&solo["win"]),
        champs: list(&s["most_champions"]["champion_stats"])
            .iter()
            .map(|c| ChampStat { champ: int(&c["id"]), play: int(&c["play"]), win: int(&c["win"]) })
            .collect(),
        games: Vec::new(),
        season: true,
    })
}

pub fn load_augments(http: &Client, dd: &DDragon, champ: u32, keep: Duration) -> Result<Vec<Augment>> {
    let file = format!("cache/augments/{}/{champ}.json", dd.version);
    if let Some(saved) = store::load_json(&file, Some(keep)) {
        return Ok(saved);
    }
    let augments = fetch_augments(http, champ)?;
    let _ = store::save_json(&file, &augments);
    Ok(augments)
}

fn fetch_augments(http: &Client, champ: u32) -> Result<Vec<Augment>> {
    let reply = call(http, "lol_list_aram_augments", json!({
        "champion_id": champ,
        "desired_output_fields": [
            "data.augments[].id", "data.augments[].name", "data.augments[].tier",
            "data.augments[].performance", "data.augments[].popular",
        ],
    }))?;
    let mut out: Vec<Augment> = list(&reply["data"]["augments"])
        .iter()
        .map(|a| Augment {
            id: int(&a["id"]),
            name: a["name"].as_str().unwrap_or_default().to_owned(),
            rarity: int(&a["tier"]),
            performance: num(&a["performance"]),
            popular: num(&a["popular"]),
        })
        .filter(|a| !a.name.is_empty())
        .collect();
    out.sort_by(|a, b| b.performance.total_cmp(&a.performance));
    Ok(out)
}

fn num(v: &Value) -> f32 {
    v.as_f64().unwrap_or(0.0) as f32
}

fn int(v: &Value) -> u32 {
    v.as_u64().unwrap_or(0) as u32
}

fn list(v: &Value) -> &[Value] {
    match v {
        Value::Array(a) => a,
        Value::Null => &[],
        single => std::slice::from_ref(single),
    }
}

fn ids(v: &Value) -> Vec<u32> {
    list(v).iter().map(int).collect()
}

fn strings(v: &Value) -> Vec<String> {
    list(v).iter().filter_map(|s| s.as_str().map(str::to_owned)).collect()
}

fn sample(v: &Value) -> Sample {
    Sample { play: int(&v["play"]), win: int(&v["win"]), pick: num(&v["pick_rate"]) }
}

fn sets(v: &Value) -> Vec<ItemSet> {
    list(v).iter().map(|s| ItemSet { ids: ids(&s["ids"]), sample: sample(s) }).filter(|s| !s.ids.is_empty()).collect()
}

fn build_from(d: &Value) -> Build {
    let avg = &d["summary"]["average_stats"];
    let depth = |n: u32| {
        list(&d["single_items"]).iter().find(|s| int(&s["depth"]) == n).map(|s| sets(&s["items"])).unwrap_or_default()
    };
    let or_depth = |field: &str, n| {
        let direct = sets(&d[field]);
        if direct.is_empty() { depth(n) } else { direct }
    };
    let mut runes: Vec<RunePage> = list(&d["runes"])
        .iter()
        .map(|r| RunePage {
            primary_style: int(&r["primary_page_id"]),
            primary: ids(&r["primary_rune_ids"]),
            sub_style: int(&r["secondary_page_id"]),
            sub: ids(&r["secondary_rune_ids"]),
            shards: ids(&r["stat_mod_ids"]),
            sample: sample(r),
        })
        .filter(|r| r.perk_ids().len() == 9)
        .collect();
    runes.sort_by(|a, b| b.sample.score().total_cmp(&a.sample.score()));

    let mut counters: Vec<Counter> = list(&d["counters"])
        .iter()
        .map(|c| Counter { champ: int(&c["champion_id"]), play: int(&c["play"]), win_rate: sample(c).win_rate() })
        .collect();
    if counters.is_empty() {
        counters = list(&d["strong_counters"])
            .iter()
            .chain(list(&d["weak_counters"]))
            .map(|c| Counter { champ: int(&c["champion_id"]), play: int(&c["play"]), win_rate: num(&c["my_win_rate"]) })
            .collect();
    }
    counters.sort_by(|a, b| b.win_rate.total_cmp(&a.win_rate));

    let text = |k: &str| d[k].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    Build {
        win_rate: num(&avg["win_rate"]),
        play: int(&avg["play"]),
        tier: int(&avg["tier"]),
        rank: int(&avg["rank"]),
        spells: sets(&d["summoner_spells"]),
        starters: sets(&d["starter_items"]),
        boots: sets(&d["boots"]),
        cores: sets(&d["core_items"]),
        fourth: or_depth("fourth_items", 4),
        fifth: or_depth("fifth_items", 5),
        sixth: or_depth("sixth_items", 6),
        runes,
        skill_order: list(&d["skills"]).first().map(|s| strings(&s["order"])).unwrap_or_default(),
        skill_max: list(&d["skill_masteries"]).first().map(|s| strings(&s["ids"])).unwrap_or_default(),
        counters,
        tip: text("opponent_champion_tip"),
        play_style: text("recommended_play_style"),
        lane_winner: text("lane_advantage_champion"),
        solo_kill_winner: text("lane_solo_kill_advantage_champion"),
    }
}

/// OP.GG answers either in JSON or in a compact `class Foo: a,b` header plus a constructor
/// expression with positional arguments. Both end up as plain JSON values here.
fn parse_reply(text: &str) -> Result<Value> {
    let text = text.trim();
    if text.starts_with(['{', '[']) {
        return Ok(serde_json::from_str(text)?);
    }
    let mut classes = HashMap::new();
    let mut rest = text;
    while let Some(line) = rest.strip_prefix("class ") {
        let (line, tail) = line.split_once('\n').unwrap_or((line, ""));
        let (name, fields) = line.split_once(':').context("Unexpected OP.GG reply")?;
        classes.insert(name.trim(), fields.split(',').map(str::trim).collect::<Vec<_>>());
        rest = tail.trim_start();
    }
    let mut parser = Parser { src: rest, pos: 0, classes };
    parser.value(0)
}

struct Parser<'a> {
    src: &'a str,
    pos: usize,
    classes: HashMap<&'a str, Vec<&'a str>>,
}

impl<'a> Parser<'a> {
    fn peek(&mut self) -> Option<u8> {
        let bytes = self.src.as_bytes();
        while bytes.get(self.pos).is_some_and(|b| b.is_ascii_whitespace()) {
            self.pos += 1;
        }
        bytes.get(self.pos).copied()
    }

    fn sequence(&mut self, close: u8, depth: usize) -> Result<Vec<Value>> {
        self.pos += 1;
        let mut out = Vec::new();
        loop {
            match self.peek() {
                Some(b) if b == close => {
                    self.pos += 1;
                    return Ok(out);
                }
                Some(b',') => self.pos += 1,
                Some(_) => out.push(self.value(depth + 1)?),
                None => bail!("Truncated OP.GG reply"),
            }
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value> {
        if depth > 64 {
            bail!("OP.GG reply is nested too deeply");
        }
        let first = self.peek().context("Empty OP.GG reply")?;
        let start = self.pos;
        let bytes = self.src.as_bytes();
        match first {
            b'[' => Ok(Value::Array(self.sequence(b']', depth)?)),
            b'"' => {
                self.pos += 1;
                while let Some(&b) = bytes.get(self.pos) {
                    self.pos += if b == b'\\' { 2 } else { 1 };
                    if b == b'"' {
                        return Ok(serde_json::from_str(&self.src[start..self.pos])?);
                    }
                }
                bail!("Unterminated string in OP.GG reply")
            }
            _ => {
                while bytes.get(self.pos).is_some_and(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(b)) {
                    self.pos += 1;
                }
                let word = &self.src[start..self.pos];
                if word.is_empty() {
                    bail!("Unexpected character in OP.GG reply");
                }
                if self.peek() == Some(b'(') {
                    let fields = self.classes.get(word).cloned().unwrap_or_default();
                    let args = self.sequence(b')', depth)?;
                    return Ok(Value::Object(fields.iter().map(|f| f.to_string()).zip(args).collect::<Map<_, _>>()));
                }
                Ok(match word {
                    "null" | "None" => Value::Null,
                    "true" | "True" => Value::Bool(true),
                    "false" | "False" => Value::Bool(false),
                    n => serde_json::from_str(n)?,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_overall_analysis() {
        let reply = parse_reply(include_str!("../tests/fixtures/analysis.txt")).unwrap();
        let b = build_from(&reply["data"]);
        assert_eq!(b.cores[0].ids, [3118, 4645, 3157]);
        assert_eq!(b.runes[0].perk_ids(), [8112, 8139, 8140, 8106, 8210, 8226, 5005, 5008, 5001]);
        assert_eq!(b.fourth.len(), 3);
        assert_eq!(b.skill_max, ["Q", "W", "E"]);
        assert_eq!(b.counters.len(), 6);
        assert_eq!(b.full_path().len(), 6);
    }

    #[test]
    fn parses_matchup_guide() {
        let reply = parse_reply(include_str!("../tests/fixtures/guide.json")).unwrap();
        let b = build_from(&reply["data"]);
        assert_eq!(b.counters.len(), 52);
        let zed = b.against(238).unwrap();
        assert!((zed.win_rate - 2104.0 / 4119.0).abs() < 1e-4);
        assert!(b.tip.unwrap().contains("Charm"));
        assert!(!b.fourth.is_empty());
        assert_eq!(b.skill_order.len(), 15);
    }

    #[test]
    fn parses_aram_analysis() {
        let reply = parse_reply(include_str!("../tests/fixtures/aram.txt")).unwrap();
        let b = build_from(&reply["data"]);
        assert_eq!((b.full_path().len(), b.runes.len(), b.skill_order.len()), (5, 1, 15));
        assert!(b.win_rate > 0.4 && b.counters.is_empty());
    }

    #[test]
    #[ignore = "asks OP.GG"]
    fn live_opgg() {
        let http = Client::new();
        let f = fetch_profile(&http, "Hide on bush", "KR1", "KR").unwrap();
        println!("{:?} {} {} LP, {} wins, {} champions", f.tier, f.division, f.lp, f.wins, f.champs.len());
        assert!(!f.champs.is_empty());
    }

    #[test]
    fn parses_escapes_and_nulls() {
        let v = parse_reply("class A: x,y,z\n\nA(\"Kai\\\"Sa, (x)\",null,[-1.5,2])").unwrap();
        assert_eq!(v, json!({"x": "Kai\"Sa, (x)", "y": null, "z": [-1.5, 2]}));
        assert!(parse_reply("class A: x\n\nA([1,2").is_err());
    }

    #[test]
    fn champion_names_match_opgg_format() {
        for (name, want) in [
            ("Kai'Sa", "KAISA"),
            ("Dr. Mundo", "DR_MUNDO"),
            ("Nunu & Willump", "NUNU_WILLUMP"),
            ("Jarvan IV", "JARVAN_IV"),
        ] {
            assert_eq!(champion_param(name), want);
        }
    }

    #[test]
    fn meta_fixture_has_every_role() {
        let reply = parse_reply(include_str!("../tests/fixtures/meta.txt")).unwrap();
        for role in Role::ALL {
            assert!(list(&reply["data"]["positions"][role.opgg()]).len() > 20);
        }
    }
}
