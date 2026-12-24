//! Everything known about your games on one champion or in one lane: grades, skills, lane lead and trends.

use crate::ddragon::DDragon;
use crate::engine::Shared;
use crate::insight::{Perf, Trait, Traits};
use crate::model::*;
use crate::review::{Detail, Kind, Participant, Rating, grade};
use crate::stats::{Sum, by_champion, champion_bar, day, plural};
use crate::theme::*;
use crate::widgets::*;
use eframe::egui::{Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

/// Height `show` needs for a champion.
pub const HEIGHT: f32 = 286.0;
const PHASES: [(&str, f32, f32); 3] =
    [("First 14 min", 0.0, 840.0), ("14 to 25 min", 840.0, 1500.0), ("After 25 min", 1500.0, f32::MAX)];

pub struct Focus<'a> {
    s: &'a Shared,
    rows: Vec<&'a MatchRow>,
    mine: Vec<(&'a Detail, &'a Participant)>,
    pub sum: Sum,
    pub traits: Traits,
}

impl<'a> Focus<'a> {
    pub fn new(s: &'a Shared, rows: Vec<&'a MatchRow>, mine: Vec<(&'a Detail, &'a Participant)>) -> Self {
        let perfs: Vec<&Perf> = mine.iter().map(|m| &m.1.perf).collect();
        Self { s, traits: s.baseline.traits(&perfs), sum: Sum::of(&rows), rows, mine }
    }

    /// Matches on Summoner's Rift with saved details. Only those can be graded.
    pub fn graded(&self) -> usize {
        self.mine.iter().filter(|m| m.0.rift).count()
    }

    fn scores(&self) -> Option<[f32; 4]> {
        let all: Vec<[f32; 4]> =
            self.mine.iter().filter(|m| m.0.rift).filter_map(|(d, p)| Some(d.rating_of(p.id)?.scores())).collect();
        let n = all.len() as f32;
        (n > 0.0).then(|| std::array::from_fn(|i| all.iter().map(|s| s[i]).sum::<f32>() / n))
    }

    /// 50 is an average player in your matches.
    pub fn overall(&self) -> Option<f32> {
        self.scores().map(|s| s.iter().sum::<f32>() / 4.0)
    }

    /// Average gold lead over the lane opponent, minute by minute, while at least half of the games still run.
    fn lead(&self) -> Vec<(String, f32)> {
        let games: Vec<(&Detail, usize, usize)> = self
            .mine
            .iter()
            .filter_map(|(d, p)| {
                let slot = |id| d.players.iter().position(|x| x.id == id);
                Some((*d, slot(p.id)?, slot(d.opponent(p)?.id)?))
            })
            .collect();
        let mut out = Vec::new();
        for minute in 0.. {
            let diffs: Vec<f32> = games
                .iter()
                .filter_map(|(d, me, foe)| {
                    let f = d.frames.get(minute)?;
                    Some(f.players[*me].gold as f32 - f.players[*foe].gold as f32)
                })
                .collect();
            if diffs.is_empty() || diffs.len() * 2 < games.len() {
                break;
            }
            out.push((format!("{minute}:00"), diffs.iter().sum::<f32>() / diffs.len() as f32));
        }
        out
    }

    /// Kills with assists and deaths per game in each part of the game, counting only games that got there.
    fn phases(&self) -> [(f32, f32); 3] {
        PHASES.map(|(_, from, to)| {
            let reached: Vec<_> = self.mine.iter().filter(|m| m.0.duration as f32 > from && !m.0.events.is_empty()).collect();
            let (mut good, mut bad) = (0, 0);
            for (d, p) in &reached {
                for e in d.events.iter().filter(|e| e.t >= from && e.t < to) {
                    if let Kind::Kill { killer, victim, assists } = &e.kind {
                        good += (*killer == p.id || assists.contains(&p.id)) as u32;
                        bad += (*victim == p.id) as u32;
                    }
                }
            }
            let n = reached.len().max(1) as f32;
            (good as f32 / n, bad as f32 / n)
        })
    }

    pub fn show(&self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing = vec2(10.0, 4.0);
        match self.scores() {
            Some(scores) => cols(ui, &[0.8, 1.25, 1.3], 28.0, |c| {
                self.grades(&mut c[0], scores);
                self.skills(&mut c[1]);
                caption(&mut c[2], "Gold lead over your lane opponent");
                let format = |v: f32| match v.abs().round() as u32 {
                    0 => "0".to_owned(),
                    n => format!("{}{}", if v < 0.0 { "\u{2212}" } else { "+" }, thousands(n)),
                };
                let points = self.lead();
                line_chart(&mut c[2], Line { id: "lead", points: &points, format: &format, reference: Some(0.0), height: 176.0 });
            }),
            None => {
                caption(ui, "Damage per minute, game by game");
                self.trend(ui, "damage", 140.0, |m| m.damage as f32 / m.minutes(), &|v| thousands(v.max(0.0) as u32));
                ui.label(muted("Grades and lane numbers need saved Summoner's Rift matches.", 12.0));
                ui.add_space(8.0);
            }
        }
        ui.add_space(8.0);
        self.strip(ui);
        ui.add_space(8.0);
        self.form(ui);
    }

    /// The second half of the lane window.
    pub fn show_lane(&self, ui: &mut Ui, dd: &DDragon) {
        ui.add_space(12.0);
        cols(ui, &[1.0, 1.0, 1.0], 28.0, |c| {
            caption(&mut c[0], "CS per minute, game by game");
            self.trend(&mut c[0], "cs", 170.0, |m| m.cs as f32 / m.minutes(), &|v| format!("{v:.1}"));
            caption(&mut c[1], "Champions you play here");
            c[1].spacing_mut().item_spacing.y = 0.0;
            for (champ, games) in by_champion(&self.rows).into_iter().take(4) {
                champion_bar(&mut c[1], dd, champ, &Sum::of(&games));
            }
            self.fights(&mut c[2]);
        });
    }

    fn trend(&self, ui: &mut Ui, id: &str, height: f32, value: impl Fn(&MatchRow) -> f32, format: &dyn Fn(f32) -> String) {
        let points: Vec<(String, f32)> = self.rows.iter().map(|m| (day(m.ts), value(m))).collect();
        line_chart(ui, Line { id, points: &points, format, reference: None, height });
    }

    fn grades(&self, ui: &mut Ui, scores: [f32; 4]) {
        caption(ui, "How well you play it");
        let overall = scores.iter().sum::<f32>() / 4.0;
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::hover());
        let p = ui.painter();
        let badge = Rect::from_min_size(rect.min + vec2(0.0, 2.0), vec2(56.0, 56.0));
        p.rect_filled(badge, 16, accent());
        p.text(badge.center(), Align2::CENTER_CENTER, grade(overall), bold(30.0), on_accent());
        p.text(badge.right_top() + vec2(12.0, 7.0), Align2::LEFT_TOP, format!("{overall:.0} of 100"), bold(17.0), INK);
        p.text(badge.right_top() + vec2(12.0, 31.0), Align2::LEFT_TOP, format!("{} graded", plural(self.graded())), regular(12.0), MUTED);
        r.on_hover_text("Average of the four grades below. 50 is an average player in your matches. It isn't a rank.");
        for (name, score) in Rating::NAMES.into_iter().zip(scores) {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 23.0), Sense::hover());
            let p = ui.painter();
            let y = rect.center().y;
            p.text(pos2(rect.left(), y), Align2::LEFT_CENTER, name, regular(13.0), INK);
            p.text(pos2(rect.right(), y), Align2::RIGHT_CENTER, grade(score), bold(14.0), INK);
            bar(ui, pos2(rect.left() + 86.0, y), rect.width() - 110.0, score / 100.0, accent());
        }
    }

    fn skills(&self, ui: &mut Ui) {
        caption(ui, "Against the average player of your role");
        let perfs: Vec<&Perf> = self.mine.iter().map(|m| &m.1.perf).collect();
        let all = self.s.baseline.readings(&perfs);
        if all.is_empty() {
            ui.label(muted("Shows up after 3 saved games.", 13.0));
        }
        all.iter().for_each(|t| skill_row(ui, t));
    }

    fn strip(&self, ui: &mut Ui) {
        let n = self.rows.len().max(1) as f32;
        let mean = |f: &dyn Fn(&MatchRow) -> f32| self.rows.iter().map(|m| f(m)).sum::<f32>() / n;
        let shares: Vec<f32> = self.mine.iter().filter_map(|m| m.1.perf.takedown_share).collect();
        let share = shares.iter().sum::<f32>() / shares.len().max(1) as f32;
        let figures = [
            (thousands(mean(&|m| m.gold as f32 / m.minutes()) as u32), "Gold per min"),
            (thousands(mean(&|m| m.damage as f32 / m.minutes()) as u32), "Damage per min"),
            (format!("{:.1}", mean(&|m| m.vision as f32 / m.minutes())), "Vision per min"),
            (if shares.is_empty() { "–".into() } else { format!("{:.0}%", share * 100.0) }, "Of team kills"),
            (format!("{:.1}", mean(&|m| m.deaths as f32)), "Deaths per game"),
            (clock(mean(&|m| m.duration as f32)), "Average length"),
        ];
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
        let step = rect.width() / figures.len() as f32;
        for (i, (value, label)) in figures.into_iter().enumerate() {
            let at = rect.left_top() + vec2(step * i as f32, 0.0);
            ui.painter().text(at, Align2::LEFT_TOP, value, bold(17.0), INK);
            ui.painter().text(at + vec2(0.0, 23.0), Align2::LEFT_TOP, label, regular(12.0), MUTED);
        }
    }

    fn form(&self, ui: &mut Ui) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
        let label = ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, "Latest games", regular(12.0), MUTED);
        for (i, m) in self.rows.iter().rev().take(14).rev().enumerate() {
            let cell = Rect::from_min_size(pos2(label.right() + 12.0 + i as f32 * 27.0, rect.top()), vec2(23.0, 23.0));
            let (fill, ink, letter) = if m.win { (accent(), on_accent(), "W") } else { (GRID, MUTED, "L") };
            ui.painter().rect_filled(cell, 7, fill);
            ui.painter().text(cell.center(), Align2::CENTER_CENTER, letter, bold(12.0), ink);
            let line = format!("{}: {} / {} / {}", day(m.ts), m.kills, m.deaths, m.assists);
            ui.interact(cell, ui.scope_id().with(("form", i)), Sense::hover()).on_hover_text(line);
        }
    }

    fn fights(&self, ui: &mut Ui) {
        caption(ui, "Fights per game");
        let phases = self.phases();
        let top = phases.iter().flat_map(|p| [p.0, p.1]).fold(1.0_f32, f32::max);
        for ((name, ..), (good, bad)) in PHASES.iter().zip(phases) {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
            ui.painter().text(rect.left_top(), Align2::LEFT_TOP, *name, bold(13.0), INK);
            for (i, (v, color)) in [(good, accent()), (bad, FOE)].into_iter().enumerate() {
                let y = rect.top() + 24.0 + i as f32 * 12.0;
                bar(ui, pos2(rect.left(), y), rect.width() - 40.0, v / top, color);
                ui.painter().text(pos2(rect.right(), y), Align2::RIGHT_CENTER, format!("{v:.1}"), regular(12.0), INK);
            }
        }
        ui.horizontal(|ui| {
            for (color, label) in [(accent(), "Kills and assists"), (FOE, "Deaths")] {
                let (dot, _) = ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 4.0, color);
                ui.label(muted(label, 12.0));
            }
        });
    }
}

fn caption(ui: &mut Ui, s: &str) {
    ui.label(muted(s, 12.0));
}

fn bar(ui: &Ui, from: Pos2, width: f32, share: f32, color: Color32) {
    let track = Rect::from_min_size(from - vec2(0.0, 3.0), vec2(width, 6.0));
    ui.painter().rect_filled(track, 3, GRID);
    if share > 0.0 {
        ui.painter().rect_filled(track.with_max_x(track.left() + (width * share.min(1.0)).max(4.0)), 3, color);
    }
}

fn skill_row(ui: &mut Ui, t: &Trait) {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 25.0), Sense::hover());
    let y = rect.center().y;
    ui.painter().text(pos2(rect.left(), y), Align2::LEFT_CENTER, t.skill.title(), regular(13.0), INK);
    ui.painter().text(pos2(rect.right(), y), Align2::RIGHT_CENTER, t.reading(), regular(12.0), MUTED);
    let (from, width) = (rect.left() + 100.0, rect.width() - 100.0 - 132.0);
    bar(ui, pos2(from, y), width, t.level(), if t.level() >= 0.5 { accent() } else { FOE });
    ui.painter().vline(from + width / 2.0, y - 6.0..=y + 6.0, Stroke::new(2.0, INK));
    r.on_hover_text(t.explain());
}

/// Points along each lane as shares of the map picture, from the bottom left base to the top right one.
fn lane_line(role: Role) -> &'static [(f32, f32)] {
    match role {
        Role::Top => &[
            (0.09, 0.74), (0.09, 0.30), (0.095, 0.21), (0.115, 0.155), (0.155, 0.115), (0.21, 0.09), (0.30, 0.083), (0.74, 0.083),
        ],
        Role::Mid => &[(0.26, 0.74), (0.74, 0.26)],
        Role::Adc | Role::Support => &[
            (0.26, 0.915), (0.70, 0.915), (0.79, 0.905), (0.845, 0.885), (0.885, 0.845), (0.907, 0.79), (0.915, 0.70), (0.915, 0.26),
        ],
        Role::Jungle => &[],
    }
}

const JUNGLE: [[(f32, f32); 4]; 4] = [
    [(0.16, 0.30), (0.40, 0.53), (0.27, 0.66), (0.16, 0.62)],
    [(0.30, 0.16), (0.62, 0.16), (0.66, 0.27), (0.53, 0.40)],
    [(0.84, 0.70), (0.60, 0.47), (0.73, 0.34), (0.84, 0.38)],
    [(0.70, 0.84), (0.38, 0.84), (0.34, 0.73), (0.47, 0.60)],
];

fn badge_at(role: Role) -> (f32, f32) {
    match role {
        Role::Top => (0.17, 0.13),
        Role::Jungle => (0.47, 0.265),
        Role::Mid => (0.5, 0.5),
        Role::Adc => (0.52, 0.915),
        Role::Support => (0.845, 0.76),
    }
}

/// The clickable map. Returns the lane that was clicked.
pub fn lane_map(ui: &mut Ui, dd: &DDragon, size: f32, lanes: &[(Role, Focus)]) -> Option<Role> {
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), size), Sense::hover());
    let map = Rect::from_center_size(area.center(), vec2(size, size));
    ui.painter().rect_filled(map, 22, PAGE);
    picture(ui, &dd.map_image(11), map, 22, Color32::from_gray(120));
    outline(ui, map, 22, GRID);
    let r = ui.interact(map, ui.scope_id().with("lanes"), Sense::click());
    let at = |(x, y): (f32, f32)| map.min + vec2(x, y) * size;
    let badge = |role| Rect::from_center_size(at(badge_at(role)), vec2(176.0, 58.0));
    let hovered = r.hover_pos().and_then(|m| lane_under(m, size, &at, &badge));
    let p = ui.painter().with_clip_rect(map);
    if let Some(role) = hovered {
        for (width, strength) in [(0.055, 0.18), (0.034, 0.40), (0.017, 0.9)] {
            let line = lane_line(role).iter().map(|q| at(*q)).collect::<Vec<_>>();
            if !line.is_empty() {
                p.add(Shape::line(line, Stroke::new(width * size, LANE.gamma_multiply(strength))));
            }
        }
        if role == Role::Jungle {
            for quad in JUNGLE {
                let points = quad.iter().map(|q| at(*q)).collect();
                p.add(Shape::convex_polygon(points, LANE.gamma_multiply(0.26), Stroke::new(2.0, LANE.gamma_multiply(0.6))));
            }
        }
    }
    for role in Role::ALL {
        let rect = badge(role);
        let on = hovered == Some(role);
        let focus = lanes.iter().find(|l| l.0 == role).map(|l| &l.1);
        p.rect_filled(rect, 16, if on { RAISED } else { SURFACE });
        p.rect_stroke(rect, 16, Stroke::new(1.5, if on { accent() } else { AXIS }), eframe::egui::StrokeKind::Inside);
        let icon = Rect::from_min_size(rect.min + vec2(13.0, 16.0), vec2(26.0, 26.0));
        lane_icon(&p, icon, role, if focus.is_some() { accent() } else { MUTED });
        let x = icon.right() + 12.0;
        p.text(pos2(x, rect.top() + 9.0), Align2::LEFT_TOP, role.label(), bold(15.0), INK);
        let line = match focus {
            Some(f) => format!("{:.0}% won · {}", f.sum.win * 100.0, plural(f.sum.games)),
            None => "No games yet".into(),
        };
        p.text(pos2(x, rect.top() + 31.0), Align2::LEFT_TOP, line, regular(12.0), MUTED);
        if let Some(score) = focus.and_then(|f| f.overall()) {
            p.text(rect.right_top() + vec2(-14.0, 8.0), Align2::RIGHT_TOP, grade(score), bold(18.0), accent());
        }
    }
    let ready = hovered.filter(|role| lanes.iter().any(|l| l.0 == *role));
    let r = if ready.is_some() { r.on_hover_cursor(eframe::egui::CursorIcon::PointingHand) } else { r };
    ready.filter(|_| r.clicked())
}

fn lane_under(m: Pos2, size: f32, at: &impl Fn((f32, f32)) -> Pos2, badge: &impl Fn(Role) -> Rect) -> Option<Role> {
    if let Some(role) = Role::ALL.into_iter().find(|r| badge(*r).contains(m)) {
        return Some(role);
    }
    let near = |role: Role| {
        lane_line(role).windows(2).any(|w| {
            let (a, b) = (at(w[0]), at(w[1]));
            let t = ((m - a).dot(b - a) / (b - a).length_sq()).clamp(0.0, 1.0);
            (a + (b - a) * t).distance(m) < size * 0.05
        })
    };
    if near(Role::Adc) {
        // Two players share this lane, so the closer label wins.
        let far = |r: Role| badge(r).center().distance(m);
        return Some(if far(Role::Adc) <= far(Role::Support) { Role::Adc } else { Role::Support });
    }
    if let Some(role) = [Role::Top, Role::Mid].into_iter().find(|r| near(*r)) {
        return Some(role);
    }
    let inside = |quad: &[(f32, f32); 4]| {
        let q = quad.map(at);
        let side = |i: usize| {
            let (a, b) = (q[i], q[(i + 1) % 4]);
            (b.x - a.x) * (m.y - a.y) - (b.y - a.y) * (m.x - a.x)
        };
        (0..4).all(|i| side(i) >= 0.0) || (0..4).all(|i| side(i) <= 0.0)
    };
    JUNGLE.iter().any(inside).then_some(Role::Jungle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::tests::fixture;

    #[test]
    fn hover_finds_every_lane() {
        let at = |(x, y): (f32, f32)| pos2(x * 700.0, y * 700.0);
        let badge = |role| Rect::from_center_size(at(badge_at(role)), vec2(176.0, 58.0));
        let under = |x, y| lane_under(at((x, y)), 700.0, &at, &badge);
        assert_eq!(under(0.09, 0.6), Some(Role::Top));
        assert_eq!(under(0.35, 0.65), Some(Role::Mid));
        assert_eq!(under(0.3, 0.915), Some(Role::Adc));
        assert_eq!(under(0.915, 0.5), Some(Role::Support));
        assert_eq!(under(0.22, 0.5), Some(Role::Jungle));
        assert_eq!(under(0.02, 0.98), None);
    }

    #[test]
    fn numbers_come_from_the_players_own_games() {
        let s = Shared::default();
        let d = fixture();
        let mid = d.players.iter().find(|p| p.role == Some(Role::Mid)).unwrap();
        let foe = d.opponent(mid).unwrap();
        let f = Focus::new(&s, Vec::new(), vec![(&d, mid)]);
        assert_eq!(f.graded(), 1);
        assert!((0.0..=100.0).contains(&f.overall().unwrap()));
        let lead: Vec<f32> = f.lead().iter().map(|p| p.1).collect();
        let slot = |id| d.players.iter().position(|p| p.id == id).unwrap();
        let last = &d.frames[d.frames.len() - 1].players;
        assert_eq!(*lead.last().unwrap(), last[slot(mid.id)].gold as f32 - last[slot(foe.id)].gold as f32);
        let deaths: f32 = f.phases().iter().map(|p| p.1).sum();
        assert_eq!(deaths, mid.deaths as f32);
    }
}
