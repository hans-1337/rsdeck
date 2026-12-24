//! Reads the visible game state and points out what matters now.
//!
//! Riot forbids apps that dictate decisions, so a tip states a situation and offers several options.
//! Only scoreboard information is used.

use crate::ddragon::DDragon;
use crate::insight::{Baseline, Skill};
use crate::model::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tone {
    Good,
    Watch,
    Bad,
}

#[derive(Clone, Debug)]
pub struct Tip {
    pub tone: Tone,
    pub title: String,
    pub options: &'static str,
}

fn worth(dd: &DDragon, p: &Player) -> i32 {
    p.items.iter().filter_map(|i| dd.item(*i)).map(|i| i.gold as i32).sum()
}

pub fn tips(game: &Game, dd: &DDragon, base: &Baseline, opponent: Option<&Player>, next: Option<u32>) -> Vec<Tip> {
    let Some(me) = game.me().filter(|_| game.stage == Stage::Live && game.time > 90.0) else { return Vec::new() };
    if !matches!(game.mode, Mode::Rift | Mode::Aram) {
        return Vec::new();
    }
    // ARAM has no recall, wards, jungle or side lanes.
    let pick = |rift: &'static str, aram: &'static str| if game.mode == Mode::Aram { aram } else { rift };
    let mut out = Vec::new();
    let mut add = |tone, title: String, options| out.push(Tip { tone, title, options });

    let down = |ally: bool| game.players.iter().filter(|p| p.ally == ally && p.dead).count();
    let (allies, enemies) = (down(true), down(false));
    if enemies >= allies + 2 && !me.dead {
        add(
            Tone::Good,
            format!("{enemies} enemies are down, {allies} on your team"),
            pick(
                "Options: a tower, the next dragon or Baron, or enemy jungle camps",
                "Options: push the wave into a tower, take the health relics, or chase the rest",
            ),
        );
    } else if allies >= enemies + 2 {
        add(
            Tone::Bad,
            format!("{allies} allies are down, {enemies} on their team"),
            pick(
                "Options: clear waves near your towers, or give up the objective and take farm elsewhere",
                "Options: clear the wave from range, or back up to the next tower until they return",
            ),
        );
    }

    if let Some(item) = next.and_then(|id| dd.item(id)).filter(|i| i.gold > 0 && game.gold >= i.gold as f32) {
        add(
            Tone::Watch,
            format!("You can afford {}", item.name),
            pick(
                "Options: recall after pushing the wave, or hold until the next objective",
                "Options: buy on your next death, or keep fighting while your team is ahead",
            ),
        );
    }

    if let Some(o) = opponent {
        let gold = worth(dd, me) - worth(dd, o);
        let levels = me.level as i32 - o.level as i32;
        let cs = me.cs as i32 - o.cs as i32;
        let name = dd.champ_name(o.champ);
        let plural = if levels.abs() == 1 { "" } else { "s" };
        let facts = format!("{levels:+} level{plural}, {cs:+} CS, {gold:+} item gold");
        let lead = gold as f32 / 800.0 + levels as f32 * 0.7 + cs as f32 / 25.0;
        if lead >= 1.0 {
            add(
                Tone::Good,
                format!("You're ahead of {name}: {facts}"),
                "Options: hold the wave to deny farm, roam with your lead, or push for the tower",
            );
        } else if lead <= -1.0 {
            add(
                Tone::Bad,
                format!("You're behind {name}: {facts}"),
                "Options: farm near your tower, ask for a gank, or trade only when their key spell is used",
            );
        }
    }

    let mut team: Vec<(i32, u32)> =
        game.players.iter().filter(|p| p.ally).map(|p| (worth(dd, p), p.champ)).collect();
    team.sort_by_key(|t| std::cmp::Reverse(t.0));
    if let [first, second, ..] = team[..]
        && first.0 - second.0 >= 1000
    {
        if first.1 == me.champ {
            add(
                Tone::Good,
                format!("You're the strongest on your team by {} item gold", crate::widgets::thousands((first.0 - second.0).max(0) as u32)),
                pick(
                    "Options: lead fights with your team near, pressure a side lane, or start an objective",
                    "Options: start fights with your team near, or stand further back so you stay alive",
                ),
            );
        } else {
            add(
                Tone::Watch,
                format!("{} is carrying your team right now", dd.champ_name(first.1)),
                pick(
                    "Options: fight around them, ward for them, or draw pressure on the other side",
                    "Options: fight around them, save a defensive spell for them, or leave them the relics",
                ),
            );
        }
    }

    let minutes = game.time / 60.0;
    if let Some(role) = me.role.filter(|r| *r != Role::Support && minutes >= 8.0)
        && let Some(usual) = base.usual(role, Skill::Farming)
        && (me.cs as f32 / minutes) < usual - 1.5
    {
        add(
            Tone::Watch,
            format!("{:.1} CS/min, usual in your games is {usual:.1}", me.cs as f32 / minutes),
            "Options: catch side waves between fights, or take free camps on the way",
        );
    }
    if me.deaths >= 4 && me.deaths > me.kills + me.assists {
        add(
            Tone::Bad,
            format!("{} deaths so far", me.deaths),
            pick(
                "Options: stay with a teammate, ward before pushing, or let the wave come to you",
                "Options: stay behind your front line, or buy a defensive item next",
            ),
        );
    }
    let foes: Vec<bool> =
        game.players.iter().filter(|p| !p.ally).filter_map(|p| dd.champ(p.champ)).map(|c| c.magic > c.attack).collect();
    let magic = foes.iter().filter(|m| **m).count();
    for (n, kind, options) in [
        (magic, "magic", "Options: magic resist boots, an early resist item, or stay on damage while you're ahead"),
        (foes.len() - magic, "physical", "Options: armor boots, an early armor item, or stay on damage while you're ahead"),
    ] {
        if n >= 4 {
            add(Tone::Watch, format!("{n} of {} enemies deal mostly {kind} damage", foes.len()), options);
        }
    }
    out.truncate(4);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(me: Player, foe: Player) -> Game {
        Game {
            stage: Stage::Live,
            players: vec![Player { champ: 1, me: true, ally: true, ..me }, Player { champ: 2, ..foe }],
            time: 600.0,
            gold: 0.0,
            locked_in: true,
            mode: Mode::Rift,
            pool: Vec::new(),
        }
    }

    fn titles(g: &Game) -> Vec<String> {
        let tips = tips(g, &DDragon::default(), &Baseline::default(), g.players.get(1), None);
        assert!(tips.iter().all(|t| t.options.contains(" or ")), "a tip must leave the choice to the player");
        tips.into_iter().map(|t| t.title).collect()
    }

    #[test]
    fn lane_lead_and_deficit() {
        let strong = Player { level: 9, cs: 90, ..Default::default() };
        let weak = Player { level: 7, cs: 50, ..Default::default() };
        assert!(titles(&game(strong.clone(), weak.clone()))[0].contains("ahead"));
        assert!(titles(&game(weak, strong))[0].contains("behind"));
    }

    #[test]
    fn aram_tips_never_mention_recall_or_wards() {
        let mut g = game(Player { deaths: 6, ..Default::default() }, Player::default());
        g.mode = Mode::Aram;
        let list = tips(&g, &DDragon::default(), &Baseline::default(), None, None);
        assert!(!list.is_empty());
        assert!(list.iter().all(|t| !["recall", "ward", "jungle", "side lane"].iter().any(|w| t.options.contains(w))));
    }

    #[test]
    fn even_games_and_champion_select_stay_quiet() {
        let mut g = game(Player { level: 6, ..Default::default() }, Player { level: 6, ..Default::default() });
        assert!(titles(&g).is_empty());
        g.players[0].level = 12;
        g.stage = Stage::Select;
        assert!(titles(&g).is_empty());
    }
}
