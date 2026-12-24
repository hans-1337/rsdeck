//! Sample game and match history for `--demo`. Nothing here is written to the real database.

use crate::engine::Shared;
use crate::insight::{Baseline, Perf};
use crate::model::*;
use crate::review::Detail;
use std::sync::Arc;

struct Rng(u64);

impl Rng {
    fn next(&mut self, lo: u32, hi: u32) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        lo + ((self.0 >> 33) as u32) % (hi - lo + 1)
    }
}

pub fn fill_stats(s: &mut Shared) {
    let mut rng = Rng(77);
    let now = chrono::Utc::now().timestamp();
    let pool = [103, 103, 103, 134, 134, 61, 7, 238, 99, 112];
    let (mut matches, mut ranks) = (Vec::new(), Vec::new());
    let (mut ladder, mut wins, mut losses) = (1330_i32, 40, 41);
    for i in 0..80_i64 {
        let win = rng.next(0, 99) < 46 + (i as u32) / 8;
        let duration = rng.next(1300, 2300);
        let minutes = duration as f32 / 60.0;
        let ts = now - (80 - i) * 31_000;
        let queue = if rng.next(0, 9) < 8 { 420 } else { 440 };
        matches.push(MatchRow {
            id: i,
            ts,
            duration: duration as i64,
            queue,
            champ: pool[rng.next(0, 9) as usize],
            win,
            kills: rng.next(2, 9) + if win { 3 } else { 0 },
            deaths: rng.next(1, 7) + if win { 0 } else { 2 },
            assists: rng.next(3, 13),
            cs: (minutes * (6.2 + i as f32 / 70.0 + rng.next(0, 18) as f32 / 10.0)) as u32,
            gold: (minutes * rng.next(370, 470) as f32) as u32,
            damage: (minutes * rng.next(520, 980) as f32) as u32,
            vision: (minutes * rng.next(6, 13) as f32 / 10.0) as u32,
            items: vec![3020, 3118, 4645, 3157],
        });
        if queue == 420 {
            ladder += if win { rng.next(20, 25) as i32 } else { -(rng.next(17, 21) as i32) };
            if win { wins += 1 } else { losses += 1 }
            let tier = ["GOLD", "PLATINUM", "EMERALD"][((ladder / 400).clamp(3, 5) - 3) as usize];
            ranks.push(RankSnapshot {
                ts,
                queue: "RANKED_SOLO_5x5".into(),
                tier: tier.into(),
                division: ["IV", "III", "II", "I"][((ladder % 400) / 100) as usize].into(),
                lp: ladder % 100,
                wins,
                losses,
            });
        }
    }
    let read = |text: &str| serde_json::from_str(text).unwrap_or_default();
    let game = read(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/game.json")));
    let timeline = read(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/timeline.json")));
    let mut details = Vec::new();
    if let Ok(sample) = Detail::parse(&game, &timeline) {
        for (i, row) in matches.iter_mut().rev().take(15).enumerate() {
            let mut d = sample.clone();
            let p = &mut d.players[i % 5];
            p.puuid = "demo".into();
            p.name = "You".into();
            (row.champ, row.win, row.duration) = (p.champ, p.win, sample.duration);
            (row.kills, row.deaths, row.assists) = (p.kills, p.deaths, p.assists);
            (row.cs, row.gold, row.damage, row.vision) = (p.cs, p.gold, p.damage, p.vision);
            row.items = p.items.clone();
            (d.id, d.ts) = (row.id, row.ts);
            details.push(d);
        }
    }
    details.reverse();
    s.baseline = Arc::new(Baseline::from_matches(&details));
    s.details = Arc::new(details);
    s.my_puuid = "demo".into();
    s.matches = Arc::new(matches);
    s.ranks = Arc::new(ranks);
}

pub fn fill_game(s: &mut Shared, scene: &str) {
    let mut rng = Rng(5);
    let mode = match scene {
        "idle" => return,
        "aram" | "aram-select" => Mode::Aram,
        "arena" | "arena-select" => Mode::Arena,
        _ => Mode::Rift,
    };
    let select = scene.ends_with("select");
    if mode != Mode::Rift {
        let champs = [51, 37, 102, 50, 105, 412, 126, 876, 104, 893, 22, 99, 63, 21, 86, 122];
        let team = if mode == Mode::Aram { 5 } else { 2 };
        let count = match (mode, select) {
            (Mode::Aram, false) => 10,
            (_, true) => team,
            _ => 16,
        };
        let players = champs[..count].iter().enumerate().map(|(i, champ)| Player {
            name: format!("Demo player {}", i + 1),
            tag: "DEMO".into(),
            champ: *champ,
            ally: i < team,
            me: i == 0,
            level: 9,
            kills: if select { 0 } else { rng.next(0, 9) },
            deaths: if select { 0 } else { rng.next(1, 8) },
            assists: if select { 0 } else { rng.next(2, 18) },
            cs: if select { 0 } else { rng.next(10, 60) },
            items: if i == 0 && !select { vec![3006] } else { Vec::new() },
            ..Default::default()
        });
        let players: Vec<Player> = players.collect();
        if !select {
            for p in players.iter().filter(|p| !p.me) {
                s.profiles.insert(p.riot_id().unwrap_or_default(), Load::Ready(Profile {
                    tier: Some("GOLD".into()),
                    division: "II".into(),
                    champs: vec![ChampStat { champ: p.champ, play: 3, win: 2 }],
                    ..Default::default()
                }));
            }
        }
        s.game = Some(Game {
            stage: if select { Stage::Select } else { Stage::Live },
            players,
            time: 612.0,
            gold: 1350.0,
            locked_in: true,
            mode,
            pool: if select && mode == Mode::Aram { vec![22, 99, 63, 21] } else { Vec::new() },
        });
        return;
    }
    let roster: [(u32, bool, &[u32]); 10] = [
        (86, true, &[3006, 6631]),
        (254, true, &[3111, 3071]),
        (103, true, &[3020, 3118, 1058]),
        (145, true, &[3006, 6672]),
        (111, true, &[3047, 3190]),
        (122, false, &[3047, 6631]),
        (64, false, &[3111, 3071]),
        (238, false, &[3158, 3142, 1036]),
        (222, false, &[3006, 3031]),
        (412, false, &[3158, 3190]),
    ];
    let tiers = ["PLATINUM", "EMERALD", "EMERALD", "DIAMOND", "GOLD"];
    let mut players = Vec::new();
    for (i, (champ, ally, items)) in roster.into_iter().enumerate() {
        let (role, me) = (Role::ALL[i % 5], i == 2);
        let player = Player {
            name: if me { "You".into() } else { format!("Demo player {}", i + 1) },
            tag: "DEMO".into(),
            champ,
            role: Some(role),
            ally,
            me,
            level: rng.next(9, 12),
            kills: rng.next(0, 6),
            deaths: rng.next(0, 5),
            assists: rng.next(1, 8),
            cs: if role == Role::Support { rng.next(12, 30) } else { rng.next(95, 135) },
            items: items.to_vec(),
            dead: i == 6,
        };
        let play = rng.next(20, 160);
        let on_champ = rng.next(5, 60);
        s.profiles.insert(player.riot_id().unwrap_or_default(), Load::Ready(Profile {
            tier: Some(tiers[rng.next(0, 4) as usize].into()),
            division: ["IV", "III", "II", "I"][rng.next(0, 3) as usize].into(),
            games: (0..6)
                .map(|_| Perf {
                    role: Some(role),
                    cs: rng.next(40, 90) as f32 / 10.0,
                    damage: rng.next(300, 1100) as f32,
                    vision: rng.next(5, 25) as f32 / 10.0,
                    deaths: rng.next(5, 35) as f32 / 10.0,
                    objectives: rng.next(50, 700) as f32,
                    ..Default::default()
                })
                .collect(),
            season: false,
            lp: rng.next(0, 99) as i32,
            wins: play * rng.next(46, 57) / 100,
            champs: vec![ChampStat { champ, play: on_champ, win: on_champ * rng.next(42, 62) / 100 }],
        }));
        players.push(player);
    }
    s.game = Some(Game {
        stage: Stage::Live,
        players,
        time: 874.0,
        gold: 1140.0,
        locked_in: true,
        mode: Mode::Rift,
        pool: Vec::new(),
    });
}
