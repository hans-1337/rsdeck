//! Turns one saved match and its timeline into positions, moments and ratings.

use crate::insight::Perf;
use crate::model::*;
use anyhow::{Context, Result};
use serde_json::Value;

#[derive(Clone, Debug, Default)]
pub struct Participant {
    pub id: usize,
    pub blue: bool,
    pub champ: u32,
    pub role: Option<Role>,
    pub name: String,
    pub puuid: String,
    pub win: bool,
    pub kills: u32,
    pub deaths: u32,
    pub assists: u32,
    pub cs: u32,
    pub gold: u32,
    pub damage: u32,
    pub vision: u32,
    pub items: Vec<u32>,
    pub perf: Perf,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub gold: u32,
    pub cs: u32,
    pub pos: Option<(f32, f32)>,
}

#[derive(Clone, Debug)]
pub struct Frame {
    pub t: f32,
    pub players: Vec<Snapshot>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Kill { killer: usize, victim: usize, assists: Vec<usize> },
    Monster { killer: usize, assists: Vec<usize>, name: String },
    Tower { killer: usize, assists: Vec<usize>, blue_lost: bool, name: String },
}

#[derive(Clone, Debug)]
pub struct Event {
    pub t: f32,
    pub pos: (f32, f32),
    pub kind: Kind,
}

#[derive(Clone, Debug)]
pub struct Detail {
    pub id: i64,
    pub ts: i64,
    pub duration: i64,
    pub rift: bool,
    pub map: u64,
    /// Ratings in player order, worked out once because every lane and champion page uses them.
    pub scores: Vec<Rating>,
    pub players: Vec<Participant>,
    pub frames: Vec<Frame>,
    pub events: Vec<Event>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    pub t: f32,
    pub who: usize,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Rating {
    pub fighting: f32,
    pub farming: f32,
    pub macro_play: f32,
    pub game_sense: f32,
}

impl Rating {
    pub const NAMES: [&'static str; 4] = ["Fighting", "Farming", "Macro", "Game sense"];

    pub fn scores(&self) -> [f32; 4] {
        [self.fighting, self.farming, self.macro_play, self.game_sense]
    }

    pub fn summary(&self) -> String {
        let mut named: Vec<(f32, &str)> = self.scores().into_iter().zip(Self::NAMES).collect();
        named.sort_by(|a, b| b.0.total_cmp(&a.0));
        let good: Vec<String> = named.iter().filter(|n| n.0 >= 65.0).take(2).map(|n| n.1.to_lowercase()).collect();
        let bad = named.last().filter(|n| n.0 < 35.0).map(|n| n.1.to_lowercase());
        match (good.is_empty(), bad) {
            (false, Some(b)) => format!("Good {}, weak {b}", good.join(" and ")),
            (false, None) => format!("Good {}", good.join(" and ")),
            (true, Some(b)) => format!("Weak {b}"),
            (true, None) => "Steady game".into(),
        }
    }
}

pub fn grade(score: f32) -> &'static str {
    match score {
        s if s >= 80.0 => "S",
        s if s >= 65.0 => "A",
        s if s >= 45.0 => "B",
        s if s >= 30.0 => "C",
        _ => "D",
    }
}

impl Detail {
    pub fn parse(game: &Value, timeline: &Value) -> Result<Self> {
        let list = game["participants"].as_array().context("Match has no players")?;
        let duration = game["gameDuration"].as_i64().unwrap_or(0);
        let minutes = (duration as f32 / 60.0).max(1.0);
        let team_kills = |team: &Value| -> u32 {
            list.iter().filter(|p| p["teamId"] == *team).map(|p| p["stats"]["kills"].as_u64().unwrap_or(0) as u32).sum()
        };
        let rift = game["mapId"].as_u64() == Some(11);
        let mut players: Vec<Participant> = list
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let s = &p["stats"];
                let stat = |k: &str| s[k].as_u64().unwrap_or(0) as u32;
                let id = p["participantId"].as_u64().unwrap_or(i as u64 + 1) as usize;
                let who = game["participantIdentities"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|x| x["participantId"].as_u64() == Some(id as u64))
                    .map_or(&Value::Null, |x| &x["player"]);
                Participant {
                    id,
                    blue: p["teamId"].as_u64() == Some(100),
                    champ: p["championId"].as_u64().unwrap_or(0) as u32,
                    role: None,
                    name: who["gameName"].as_str().unwrap_or_default().to_owned(),
                    puuid: who["puuid"].as_str().unwrap_or_default().to_owned(),
                    win: s["win"] == true,
                    kills: stat("kills"),
                    deaths: stat("deaths"),
                    assists: stat("assists"),
                    cs: stat("totalMinionsKilled") + stat("neutralMinionsKilled"),
                    gold: stat("goldEarned"),
                    damage: stat("totalDamageDealtToChampions"),
                    vision: stat("visionScore"),
                    items: (0..7).map(|n| stat(&format!("item{n}"))).filter(|n| *n != 0).collect(),
                    perf: Perf::read(p, minutes, Some(team_kills(&p["teamId"]))),
                }
            })
            .collect();
        if rift {
            for blue in [true, false] {
                let team: Vec<usize> = (0..players.len()).filter(|i| players[*i].blue == blue).collect();
                let hints: Vec<&Value> = team.iter().map(|i| &list[*i]).collect();
                for (i, role) in team.iter().zip(team_roles(&hints)) {
                    players[*i].role = role;
                    players[*i].perf.role = role;
                }
            }
        }

        let point = |v: &Value| Some((v["x"].as_f64()? as f32, v["y"].as_f64()? as f32));
        let raw = timeline["frames"].as_array().cloned().unwrap_or_default();
        let frames = raw
            .iter()
            .map(|f| Frame {
                t: f["timestamp"].as_f64().unwrap_or(0.0) as f32 / 1000.0,
                players: players
                    .iter()
                    .map(|p| {
                        let s = &f["participantFrames"][p.id.to_string()];
                        let n = |k: &str| s[k].as_u64().unwrap_or(0) as u32;
                        Snapshot {
                            gold: n("totalGold"),
                            cs: n("minionsKilled") + n("jungleMinionsKilled"),
                            pos: point(&s["position"]),
                        }
                    })
                    .collect(),
            })
            .collect();
        let mut events: Vec<Event> =
            raw.iter().flat_map(|f| f["events"].as_array().into_iter().flatten()).filter_map(read_event).collect();
        events.sort_by(|a, b| a.t.total_cmp(&b.t));
        let mut detail = Detail {
            map: game["mapId"].as_u64().unwrap_or(0),
            scores: Vec::new(),
            id: game["gameId"].as_i64().unwrap_or(0),
            ts: game["gameCreation"].as_i64().unwrap_or(0) / 1000,
            duration,
            rift,
            players,
            frames,
            events,
        };
        detail.scores = detail.ratings();
        Ok(detail)
    }

    pub fn rating_of(&self, id: usize) -> Option<&Rating> {
        self.scores.get(self.players.iter().position(|p| p.id == id)?)
    }

    pub fn player(&self, id: usize) -> Option<&Participant> {
        self.players.iter().find(|p| p.id == id)
    }

    pub fn by_puuid(&self, puuid: &str) -> Option<&Participant> {
        self.players.iter().find(|p| !puuid.is_empty() && p.puuid == puuid)
    }

    pub fn opponent(&self, p: &Participant) -> Option<&Participant> {
        self.players.iter().find(|o| o.blue != p.blue && o.role.is_some() && o.role == p.role)
    }

    /// Riot stores one position per minute, so fights the player took part in fill the gaps.
    pub fn path(&self, id: usize, until: f32) -> Vec<(f32, (f32, f32))> {
        let slot = self.players.iter().position(|p| p.id == id);
        let mut out: Vec<(f32, (f32, f32))> =
            self.frames.iter().filter_map(|f| Some((f.t, f.players.get(slot?)?.pos?))).collect();
        out.extend(self.events.iter().filter(|e| e.involves(id)).map(|e| (e.t, e.pos)));
        out.retain(|p| p.0 <= until);
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out
    }

    pub fn moments(&self) -> Vec<Moment> {
        let mut out = Vec::new();
        let mut first = true;
        for p in &self.players {
            let kills: Vec<f32> = self
                .events
                .iter()
                .filter(|e| matches!(&e.kind, Kind::Kill { killer, .. } if *killer == p.id))
                .map(|e| e.t)
                .collect();
            let mut run = 0;
            for (i, t) in kills.iter().enumerate() {
                // The game allows 10 seconds between kills, and 30 for the fifth.
                let limit = if run == 4 { 30.0 } else { 10.0 };
                run = if i > 0 && t - kills[i - 1] <= limit && run < 5 { run + 1 } else { 1 };
                let ended = kills.get(i + 1).is_none_or(|n| n - t > if run == 4 { 30.0 } else { 10.0 }) || run == 5;
                if ended && run >= 2 {
                    let name = ["Double kill", "Triple kill", "Quadra kill", "Pentakill"][run - 2];
                    out.push(Moment { t: *t, who: p.id, text: name.into() });
                }
            }
        }
        for e in &self.events {
            match &e.kind {
                Kind::Kill { killer, .. } if first && *killer != 0 => {
                    first = false;
                    out.push(Moment { t: e.t, who: *killer, text: "First blood".into() });
                }
                Kind::Monster { killer, name, .. } => out.push(Moment { t: e.t, who: *killer, text: name.clone() }),
                Kind::Tower { killer, name, .. } => out.push(Moment { t: e.t, who: *killer, text: name.clone() }),
                _ => {}
            }
        }
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        out
    }

    /// Deaths the player's team did not answer with a kill within 15 seconds.
    pub fn unanswered_deaths(&self, p: &Participant) -> usize {
        let on_team = |id: usize| self.player(id).is_some_and(|x| x.blue == p.blue);
        self.events
            .iter()
            .filter(|e| matches!(&e.kind, Kind::Kill { victim, .. } if *victim == p.id))
            .filter(|death| {
                !self.events.iter().any(|e| {
                    matches!(&e.kind, Kind::Kill { killer, .. } if on_team(*killer)) && (e.t - death.t).abs() <= 15.0
                })
            })
            .count()
    }

    pub fn objectives_joined(&self, id: usize) -> usize {
        self.events.iter().filter(|e| !matches!(e.kind, Kind::Kill { .. }) && e.involves(id)).count()
    }

    fn ratings(&self) -> Vec<Rating> {
        let all = |f: &dyn Fn(&Participant) -> f32| -> Vec<f32> { self.players.iter().map(f).collect() };
        let kp = z_scores(&all(&|p| p.perf.takedown_share.unwrap_or(0.0)));
        let damage = z_scores(&all(&|p| p.perf.damage));
        let structures = z_scores(&all(&|p| p.perf.objectives));
        let joined = z_scores(&all(&|p| self.objectives_joined(p.id) as f32));
        let lost = z_scores(&all(&|p| self.unanswered_deaths(p) as f32));
        let lane = |p: &Participant, f: &dyn Fn(&Perf) -> f32| match self.opponent(p) {
            Some(o) => {
                let (a, b) = (f(&p.perf), f(&o.perf));
                if a + b > 0.0 { (a - b) / (a + b) * 5.0 } else { 0.0 }
            }
            None => 0.0,
        };
        let score = |z: f32| (50.0 + 22.0 * z).clamp(0.0, 100.0);
        self.players
            .iter()
            .enumerate()
            .map(|(i, p)| Rating {
                fighting: score(0.5 * kp[i] + 0.7 * damage[i]),
                farming: score(0.6 * lane(p, &|x| x.gold) * 1.5 + 0.6 * lane(p, &|x| x.cs)),
                macro_play: score(0.6 * structures[i] + 0.6 * joined[i]),
                game_sense: score(0.6 * lane(p, &|x| x.vision) - 0.7 * lost[i]),
            })
            .collect()
    }
}

impl Event {
    pub fn involves(&self, id: usize) -> bool {
        match &self.kind {
            Kind::Kill { killer, victim, assists } => *killer == id || *victim == id || assists.contains(&id),
            Kind::Monster { killer, assists, .. } | Kind::Tower { killer, assists, .. } => {
                *killer == id || assists.contains(&id)
            }
        }
    }
}

fn z_scores(v: &[f32]) -> Vec<f32> {
    let n = v.len().max(1) as f32;
    let mean = v.iter().sum::<f32>() / n;
    let sd = (v.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / n).sqrt();
    v.iter().map(|x| if sd > 0.0 { (x - mean) / sd } else { 0.0 }).collect()
}

fn read_event(e: &Value) -> Option<Event> {
    let id = |k: &str| e[k].as_u64().unwrap_or(0) as usize;
    let text = |k: &str| e[k].as_str().unwrap_or_default();
    let assists: Vec<usize> =
        e["assistingParticipantIds"].as_array().into_iter().flatten().filter_map(|a| Some(a.as_u64()? as usize)).collect();
    let killer = id("killerId");
    let kind = match text("type") {
        "CHAMPION_KILL" => Kind::Kill { killer, victim: id("victimId"), assists },
        "ELITE_MONSTER_KILL" => {
            let name = match (text("monsterType"), text("monsterSubType")) {
                ("DRAGON", "FIRE_DRAGON") => "Infernal dragon",
                ("DRAGON", "WATER_DRAGON") => "Ocean dragon",
                ("DRAGON", "EARTH_DRAGON") => "Mountain dragon",
                ("DRAGON", "AIR_DRAGON") => "Cloud dragon",
                ("DRAGON", "HEXTECH_DRAGON") => "Hextech dragon",
                ("DRAGON", "CHEMTECH_DRAGON") => "Chemtech dragon",
                ("DRAGON", "ELDER_DRAGON") => "Elder dragon",
                ("DRAGON", _) => "Dragon",
                ("BARON_NASHOR", _) => "Baron",
                ("RIFTHERALD", _) => "Rift Herald",
                ("HORDE", _) => "Voidgrub",
                ("ATAKHAN", _) => "Atakhan",
                _ => "Objective",
            };
            Kind::Monster { killer, assists, name: name.into() }
        }
        "BUILDING_KILL" => {
            let name = if text("buildingType") == "INHIBITOR_BUILDING" { "Inhibitor destroyed" } else { "Tower destroyed" };
            Kind::Tower { killer, assists, blue_lost: id("teamId") == 100, name: name.into() }
        }
        _ => return None,
    };
    Some(Event {
        t: e["timestamp"].as_f64()? as f32 / 1000.0,
        pos: (e["position"]["x"].as_f64()? as f32, e["position"]["y"].as_f64()? as f32),
        kind,
    })
}

pub fn has_smite(p: &Value) -> bool {
    p["spell1Id"] == 11 || p["spell2Id"] == 11
}

/// Riot lists matchmade teams in lane order. When that doesn't hold, fall back to spells and lane hints.
fn team_roles(team: &[&Value]) -> Vec<Option<Role>> {
    if team.len() != 5 {
        return vec![None; team.len()];
    }
    if has_smite(team[1]) && team.iter().filter(|p| has_smite(p)).count() == 1 {
        return Role::ALL.map(Some).to_vec();
    }
    let mut roles = vec![None; 5];
    for (i, p) in team.iter().enumerate() {
        if let Some(role) = Perf::lane_hint(p).filter(|r| !roles.contains(&Some(*r))) {
            roles[i] = Some(role);
        }
    }
    let mut free = Role::ALL.into_iter().filter(|r| !roles.contains(&Some(*r))).collect::<Vec<_>>().into_iter();
    roles.iter().map(|r| r.or_else(|| free.next())).collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn fixture() -> Detail {
        Detail::parse(
            &serde_json::from_str(include_str!("../tests/fixtures/game.json")).unwrap(),
            &serde_json::from_str(include_str!("../tests/fixtures/timeline.json")).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn reads_a_real_match() {
        let d = fixture();
        assert_eq!((d.players.len(), d.frames.len()), (10, 44));
        for team in d.players.chunks(5) {
            assert_eq!(team.iter().map(|p| p.role).collect::<Vec<_>>(), Role::ALL.map(Some));
        }
        let kills = d.events.iter().filter(|e| matches!(e.kind, Kind::Kill { .. })).count();
        assert_eq!(kills, 108);
        assert_eq!(d.moments().iter().filter(|m| m.text == "First blood").count(), 1);
        assert_eq!(d.ratings().len(), 10);
        assert!(d.ratings().iter().flat_map(|r| r.scores()).all(|s| (0.0..=100.0).contains(&s)));
    }

    #[test]
    fn path_is_ordered_and_stops_at_the_slider() {
        let path = fixture().path(2, 600.0);
        assert!(path.len() > 10);
        assert!(path.windows(2).all(|w| w[0].0 <= w[1].0) && path.iter().all(|p| p.0 <= 600.0));
    }

    fn kills(times: &[f32]) -> Detail {
        Detail {
            id: 0,
            ts: 0,
            duration: 1800,
            rift: true,
            map: 11,
            scores: vec![],
            players: vec![
                Participant { id: 1, blue: true, ..Default::default() },
                Participant { id: 6, blue: false, ..Default::default() },
            ],
            frames: vec![],
            events: times
                .iter()
                .map(|t| Event { t: *t, pos: (0.0, 0.0), kind: Kind::Kill { killer: 1, victim: 6, assists: vec![] } })
                .collect(),
        }
    }

    #[test]
    fn multikills_follow_the_game_timers() {
        let names = |times: &[f32]| -> Vec<String> {
            kills(times).moments().into_iter().map(|m| m.text).filter(|t| t != "First blood").collect()
        };
        assert_eq!(names(&[10.0, 18.0, 26.0, 34.0, 60.0]), ["Pentakill"]);
        assert_eq!(names(&[10.0, 18.0, 40.0]), ["Double kill"]);
        assert_eq!(names(&[10.0, 18.0, 26.0, 34.0]), ["Quadra kill"]);
        assert!(names(&[10.0, 30.0]).is_empty());
    }

    #[test]
    fn traded_deaths_are_not_held_against_you() {
        let mut d = kills(&[100.0, 300.0]);
        d.events.push(Event { t: 105.0, pos: (0.0, 0.0), kind: Kind::Kill { killer: 6, victim: 1, assists: vec![] } });
        assert_eq!(d.unanswered_deaths(&d.players[1].clone()), 1);
    }
}
