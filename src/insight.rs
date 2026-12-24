//! What a player is good and bad at, measured against everyone else in your saved matches.

use crate::model::*;
use crate::review::{Detail, has_smite};
use serde_json::Value;
use std::collections::HashMap;

const MIN_GAMES: usize = 3;
const MIN_BASELINE: usize = 8;
const NOTABLE: f32 = 0.35;
/// Smaller gaps are noise, however consistent they look.
const MIN_GAP: f32 = 0.08;

/// One player's per-minute numbers from one match.
#[derive(Clone, Debug, Default)]
pub struct Perf {
    pub role: Option<Role>,
    pub cs: f32,
    pub gold: f32,
    pub damage: f32,
    pub vision: f32,
    pub deaths: f32,
    pub objectives: f32,
    pub takedown_share: Option<f32>,
}

impl Perf {
    pub fn read(p: &Value, minutes: f32, team_kills: Option<u32>) -> Self {
        let stat = |k: &str| p["stats"][k].as_f64().unwrap_or(0.0) as f32;
        Perf {
            role: Self::lane_hint(p),
            cs: (stat("totalMinionsKilled") + stat("neutralMinionsKilled")) / minutes,
            gold: stat("goldEarned") / minutes,
            damage: stat("totalDamageDealtToChampions") / minutes,
            vision: stat("visionScore") / minutes,
            deaths: stat("deaths") / minutes * 10.0,
            objectives: stat("damageDealtToObjectives") / minutes,
            takedown_share: team_kills.filter(|k| *k > 0).map(|k| (stat("kills") + stat("assists")) / k as f32),
        }
    }

    pub fn lane_hint(p: &Value) -> Option<Role> {
        if has_smite(p) {
            return Some(Role::Jungle);
        }
        match (p["timeline"]["lane"].as_str()?, p["timeline"]["role"].as_str()?) {
            ("TOP", _) => Some(Role::Top),
            ("MIDDLE" | "MID", _) => Some(Role::Mid),
            ("BOTTOM", "SUPPORT") => Some(Role::Support),
            ("BOTTOM", "CARRY") => Some(Role::Adc),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Skill {
    Farming,
    Damage,
    Vision,
    Survival,
    Teamfights,
    Objectives,
}

impl Skill {
    pub const ALL: [Skill; 6] =
        [Skill::Farming, Skill::Damage, Skill::Vision, Skill::Survival, Skill::Teamfights, Skill::Objectives];

    pub fn title(self) -> String {
        let name = self.name();
        name[..1].to_uppercase() + &name[1..]
    }

    pub fn name(self) -> &'static str {
        match self {
            Skill::Farming => "farming",
            Skill::Damage => "damage",
            Skill::Vision => "vision",
            Skill::Survival => "staying alive",
            Skill::Teamfights => "joining fights",
            Skill::Objectives => "objectives",
        }
    }

    fn value(self, p: &Perf) -> Option<f32> {
        Some(match self {
            Skill::Farming => p.cs,
            Skill::Damage => p.damage,
            Skill::Vision => p.vision,
            Skill::Survival => p.deaths,
            Skill::Teamfights => p.takedown_share?,
            Skill::Objectives => p.objectives,
        })
    }

    fn number(self, v: f32) -> String {
        match self {
            Skill::Farming | Skill::Vision | Skill::Survival => format!("{v:.1}"),
            Skill::Damage | Skill::Objectives => format!("{v:.0}"),
            Skill::Teamfights => format!("{:.0}%", v * 100.0),
        }
    }

    fn unit(self) -> &'static str {
        match self {
            Skill::Farming => "CS/min",
            Skill::Damage | Skill::Objectives => "damage/min",
            Skill::Vision => "vision/min",
            Skill::Survival => "deaths per 10 min",
            Skill::Teamfights => "of team kills",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Trait {
    pub skill: Skill,
    pub strength: f32,
    value: f32,
    usual: f32,
}

impl Trait {
    pub fn explain(&self) -> String {
        let s = self.skill;
        format!("{} {}, role average {}", s.number(self.value), s.unit(), s.number(self.usual))
    }

    pub fn reading(&self) -> String {
        format!("{} {}", self.skill.number(self.value), self.skill.unit())
    }

    /// 0.5 is the role average and longer is always better, also for deaths.
    pub fn level(&self) -> f32 {
        let (v, usual) = (self.value.max(0.001), self.usual.max(0.001));
        let ratio = if self.skill == Skill::Survival { usual / v } else { v / usual };
        (ratio / 2.0).clamp(0.03, 1.0)
    }

    fn clear(&self) -> bool {
        (self.value - self.usual).abs() >= self.usual * MIN_GAP
    }
}

#[derive(Clone, Debug, Default)]
pub struct Traits {
    pub good: Vec<Trait>,
    pub bad: Vec<Trait>,
}

#[derive(Clone, Debug, Default)]
pub struct Baseline(HashMap<(Role, Skill), (f32, f32)>);

impl Baseline {
    pub fn from_matches(matches: &[Detail]) -> Self {
        let perfs: Vec<&Perf> =
            matches.iter().filter(|d| d.rift && d.duration >= 600).flat_map(|d| d.players.iter().map(|p| &p.perf)).collect();
        let mut out = HashMap::new();
        for role in Role::ALL {
            for skill in Skill::ALL {
                let v: Vec<f32> =
                    perfs.iter().filter(|p| p.role == Some(role)).filter_map(|p| skill.value(p)).collect();
                if v.len() >= MIN_BASELINE {
                    let mean = v.iter().sum::<f32>() / v.len() as f32;
                    let sd = (v.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / v.len() as f32).sqrt();
                    if sd > 0.0 {
                        out.insert((role, skill), (mean, sd));
                    }
                }
            }
        }
        Baseline(out)
    }

    pub fn usual(&self, role: Role, skill: Skill) -> Option<f32> {
        self.0.get(&(role, skill)).map(|b| b.0)
    }

    /// Every skill with enough games, strongest first.
    pub fn readings(&self, games: &[&Perf]) -> Vec<Trait> {
        let mut all = Vec::new();
        for skill in Skill::ALL {
            let rows: Vec<(f32, f32, f32)> = games
                .iter()
                .filter_map(|p| {
                    let (mean, sd) = *self.0.get(&(p.role?, skill))?;
                    let v = skill.value(p)?;
                    let z = (v - mean) / sd;
                    Some((if skill == Skill::Survival { -z } else { z }, v, mean))
                })
                .collect();
            if rows.len() < MIN_GAMES {
                continue;
            }
            // Supports aren't meant to farm, so their CS says nothing about them.
            let supports = games.iter().filter(|p| p.role == Some(Role::Support)).count();
            if skill == Skill::Farming && supports * 2 > games.len() {
                continue;
            }
            let mean = |f: &dyn Fn(&(f32, f32, f32)) -> f32| rows.iter().map(f).sum::<f32>() / rows.len() as f32;
            all.push(Trait { skill, strength: mean(&|r| r.0), value: mean(&|r| r.1), usual: mean(&|r| r.2) });
        }
        all.sort_by(|a, b| b.strength.total_cmp(&a.strength));
        all
    }

    pub fn traits(&self, games: &[&Perf]) -> Traits {
        let all = self.readings(games);
        Traits {
            good: all.iter().filter(|t| t.clear() && t.strength >= NOTABLE).take(3).cloned().collect(),
            bad: all.iter().rev().filter(|t| t.clear() && t.strength <= -NOTABLE).take(3).cloned().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn baseline() -> Baseline {
        Baseline(HashMap::from([
            ((Role::Mid, Skill::Farming), (7.0, 1.0)),
            ((Role::Mid, Skill::Survival), (2.0, 0.5)),
            ((Role::Support, Skill::Farming), (1.0, 0.2)),
        ]))
    }

    #[test]
    fn more_deaths_is_a_weakness() {
        let p = Perf { role: Some(Role::Mid), cs: 8.5, deaths: 3.0, ..Default::default() };
        let t = baseline().traits(&[&p, &p, &p]);
        assert_eq!(t.good.iter().map(|t| t.skill).collect::<Vec<_>>(), [Skill::Farming]);
        assert_eq!(t.bad.iter().map(|t| t.skill).collect::<Vec<_>>(), [Skill::Survival]);
    }

    #[test]
    fn stays_quiet_on_small_samples_and_support_farm() {
        let mid = Perf { role: Some(Role::Mid), cs: 12.0, deaths: 2.0, ..Default::default() };
        assert!(baseline().traits(&[&mid, &mid]).good.is_empty());
        let sup = Perf { role: Some(Role::Support), cs: 3.0, ..Default::default() };
        assert!(baseline().traits(&[&sup, &sup, &sup]).good.is_empty());
    }

    #[test]
    fn baseline_needs_enough_players() {
        let one = [crate::review::tests::fixture()];
        assert!(Baseline::from_matches(&one).usual(Role::Mid, Skill::Farming).is_none());
        let many = vec![crate::review::tests::fixture(); 5];
        assert!(Baseline::from_matches(&many).usual(Role::Mid, Skill::Farming).is_some());
    }
}
