//! The page behind a click on a match: map replay, income chart and ratings.

use crate::ddragon::DDragon;
use crate::engine::Shared;
use crate::review::{Detail, Kind, Participant, Rating, grade};
use crate::stats::{day, queue_name};
use crate::theme::*;
use crate::widgets::*;
use eframe::egui::{self, Align, Align2, Color32, CursorIcon, Layout, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

#[derive(Clone, Copy, PartialEq)]
enum Layer {
    Path,
    Deaths,
    Kills,
    Everything,
}

#[derive(Clone, Copy, PartialEq)]
enum Series {
    Gold,
    Cs,
    Takedowns,
    Deaths,
}

pub struct MatchView {
    pub id: i64,
    who: usize,
    until: Option<f32>,
    layer: Layer,
    series: Series,
    my_side: bool,
    moment_page: usize,
}

impl MatchView {
    pub fn new(id: i64, who: usize) -> Self {
        Self { id, who, until: None, layer: Layer::Everything, series: Series::Gold, my_side: true, moment_page: 0 }
    }

    fn team(&self, p: &Participant) -> Color32 {
        if p.blue == self.my_side { accent() } else { FOE }
    }

    /// Returns true when the page should close.
    pub fn show(&mut self, ui: &mut Ui, s: &Shared, dd: &DDragon, d: &Detail) -> bool {
        let mut close = false;
        let end = d.duration as f32;
        let me = d.by_puuid(&s.my_puuid);
        self.my_side = me.is_none_or(|p| p.blue);
        let queue = s.matches.iter().find(|m| m.id == d.id).map_or("", |m| queue_name(m.queue));
        ui.horizontal(|ui| {
            close = ui.button("Back").clicked();
            let won = me.is_some_and(|p| p.win);
            ui.label(strong(if won { "Victory" } else { "Defeat" }, 26.0));
            let kills = |mine: bool| {
                d.players.iter().filter(|p| (p.blue == self.my_side) == mine).map(|p| p.kills).sum::<u32>()
            };
            ui.label(muted(format!("{queue} · {} · {}", clock(end), day(d.ts)), 14.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(muted(format!("Enemy team {}", kills(false)), 16.0));
                ui.label(strong(format!("Your team {}", kills(true)), 16.0));
            });
        });
        let until = self.until.unwrap_or(end).min(end);
        let has_map = [11, 12].contains(&d.map) && !d.frames.is_empty();
        let room = ui.available_height();
        // Card padding, border and the gap to the next card.
        const FRAME: f32 = 32.0;
        let table = 54.0 + d.players.len() as f32 * 34.0 + 8.0;
        let right = |this: &mut Self, ui: &mut Ui| {
            if !d.frames.is_empty() {
                let chart = (room - table - 2.0 * FRAME - 12.0 - 72.0).max(120.0);
                card(ui, |ui| this.chart(ui, dd, d, chart));
            }
            card(ui, |ui| this.ratings(ui, dd, d));
        };
        if !has_map {
            right(self, ui);
            return close;
        }
        cols(ui, &[1.0, 1.42], 12.0, |c| {
            // Layer switch, legend and slider around the map, then at least five moments below it.
            let size = (c[0].available_width() - FRAME).min(room - 2.0 * FRAME - 12.0 - 100.0 - 172.0);
            card(&mut c[0], |ui| {
                segmented(ui, &mut self.layer, &[
                    (Layer::Everything, "Everything".into()),
                    (Layer::Path, "Movement".into()),
                    (Layer::Kills, "Kills".into()),
                    (Layer::Deaths, "Deaths".into()),
                ]);
                self.map(ui, dd, d, until, size);
                let mut t = until;
                ui.horizontal(|ui| {
                    ui.spacing_mut().slider_width = ui.available_width() - 60.0;
                    ui.add(egui::Slider::new(&mut t, 0.0..=end).show_value(false)).on_hover_text(
                        "The trail covers the 10 minutes before the slider. Riot records one position per minute plus every fight, so lines between points are estimates.",
                    );
                    ui.label(strong(clock(t), 14.0));
                });
                if t != until {
                    self.until = Some(t);
                }
            });
            let left = c[0].available_height() - FRAME;
            card(&mut c[0], |ui| {
                ui.set_min_height(left);
                self.moments(ui, dd, d, left);
            });
            right(self, &mut c[1]);
        });
        close
    }

    fn map(&self, ui: &mut Ui, dd: &DDragon, d: &Detail, until: f32, size: f32) {
        let (area, r) = ui.allocate_exact_size(vec2(ui.available_width(), size), Sense::hover());
        let rect = Rect::from_center_size(area.center(), vec2(size, size));
        ui.painter().rect_filled(rect, 12, PAGE);
        picture(ui, &dd.map_image(d.map), rect, 12, Color32::from_gray(150));
        // Playable bounds in game units, as Riot documents them.
        let (xs, ys) = if d.map == 12 { (-28.0..=12849.0, -19.0..=12858.0) } else { (-120.0..=14870.0, -120.0..=14980.0) };
        let at = |(x, y): (f32, f32)| -> Pos2 {
            pos2(
                egui::remap(x, xs.clone(), rect.left()..=rect.right()),
                egui::remap(y, ys.clone(), rect.bottom()..=rect.top()),
            )
        };
        let p = ui.painter().with_clip_rect(rect);
        let mut marks: Vec<(Pos2, String)> = Vec::new();
        if matches!(self.layer, Layer::Path | Layer::Everything) {
            let since = if self.layer == Layer::Path { 0.0 } else { until - 600.0 };
            let path: Vec<_> = d.path(self.who, until).into_iter().filter(|p| p.0 >= since).collect();
            let deaths: Vec<f32> = d
                .events
                .iter()
                .filter(|e| matches!(e.kind, Kind::Kill { victim, .. } if victim == self.who))
                .map(|e| e.t)
                .collect();
            let n = path.len().max(2) as f32;
            for (i, w) in path.windows(2).enumerate() {
                // After a death the player restarts at the fountain, so there is no walk to draw.
                if deaths.contains(&w[0].0) {
                    continue;
                }
                let age = 0.25 + 0.75 * i as f32 / n;
                p.line_segment([at(w[0].1), at(w[1].1)], Stroke::new(2.0, accent().gamma_multiply(age)));
            }
            for (t, pos) in &path {
                p.circle_filled(at(*pos), 2.5, accent());
                marks.push((at(*pos), format!("Here at {}", clock(*t))));
            }
        }
        let name = |id: usize| d.player(id).map_or("Minions or towers", |x| dd.champ_name(x.champ)).to_owned();
        for e in d.events.iter().filter(|e| e.t <= until) {
            let pos = at(e.pos);
            match &e.kind {
                Kind::Kill { killer, victim, assists } => {
                    let (killed, died) = (*killer == self.who, *victim == self.who);
                    let show = match self.layer {
                        Layer::Everything => killed || died,
                        Layer::Kills => killed || assists.contains(&self.who),
                        Layer::Deaths => died,
                        Layer::Path => false,
                    };
                    if !show {
                        continue;
                    }
                    if died {
                        let s = 6.0;
                        for (a, b) in [(vec2(-s, -s), vec2(s, s)), (vec2(-s, s), vec2(s, -s))] {
                            p.line_segment([pos + a, pos + b], Stroke::new(5.0, PAGE));
                        }
                        for (a, b) in [(vec2(-s, -s), vec2(s, s)), (vec2(-s, s), vec2(s, -s))] {
                            p.line_segment([pos + a, pos + b], Stroke::new(2.5, INK));
                        }
                    } else {
                        p.circle(pos, 6.0, if killed { accent() } else { Color32::TRANSPARENT }, Stroke::new(2.0, if killed { PAGE } else { accent() }));
                    }
                    marks.push((pos, format!("{}: {} killed {}", clock(e.t), name(*killer), name(*victim))));
                }
                Kind::Monster { name: what, .. } | Kind::Tower { name: what, .. } if self.layer == Layer::Everything => {
                    let s = 5.0;
                    let diamond = vec![pos - vec2(0.0, s), pos + vec2(s, 0.0), pos + vec2(0.0, s), pos - vec2(s, 0.0)];
                    let fill = if e.involves(self.who) { FOE } else { AXIS };
                    p.add(Shape::convex_polygon(diamond, fill, Stroke::new(1.0, PAGE)));
                    marks.push((pos, format!("{}: {what}", clock(e.t))));
                }
                _ => {}
            }
        }
        if let Some(mouse) = r.hover_pos() {
            let mut near: Vec<(f32, &String)> =
                marks.iter().map(|m| (m.0.distance(mouse), &m.1)).filter(|m| m.0 < 12.0).collect();
            near.sort_by(|a, b| a.0.total_cmp(&b.0));
            if !near.is_empty() {
                r.on_hover_ui_at_pointer(|ui| near.iter().take(4).for_each(|m| drop(ui.label(text(m.1, 13.0)))));
            }
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (shape, label) in [("circle", "Kill"), ("cross", "Death"), ("diamond", "Objective or tower")] {
                let (dot, _) = ui.allocate_exact_size(vec2(12.0, 16.0), Sense::hover());
                let c = dot.center();
                let p = ui.painter();
                match shape {
                    "circle" => {
                        p.circle_filled(c, 5.0, accent());
                    }
                    "cross" => {
                        p.line_segment([c - vec2(4.0, 4.0), c + vec2(4.0, 4.0)], Stroke::new(2.5, INK));
                        p.line_segment([c - vec2(4.0, -4.0), c + vec2(4.0, -4.0)], Stroke::new(2.5, INK));
                    }
                    _ => {
                        let d = vec![c - vec2(0.0, 5.0), c + vec2(5.0, 0.0), c + vec2(0.0, 5.0), c - vec2(5.0, 0.0)];
                        p.add(Shape::convex_polygon(d, FOE, Stroke::NONE));
                    }
                }
                ui.label(muted(label, 12.0));
                ui.add_space(8.0);
            }
        });
    }

    fn chart(&mut self, ui: &mut Ui, dd: &DDragon, d: &Detail, height: f32) {
        title_with(ui, "Everyone over time", |ui| {
            segmented(ui, &mut self.series, &[
                (Series::Gold, "Gold".into()),
                (Series::Cs, "CS".into()),
                (Series::Takedowns, "Kills + assists".into()),
                (Series::Deaths, "Deaths".into()),
            ]);
        });
        let count = |id: usize, t: f32, deaths: bool| {
            let hit = |k: &Kind| match k {
                Kind::Kill { victim, .. } if deaths => *victim == id,
                Kind::Kill { killer, assists, .. } => *killer == id || assists.contains(&id),
                _ => false,
            };
            d.events.iter().filter(|e| e.t <= t && hit(&e.kind)).count() as f32
        };
        let lines: Vec<Vec<f32>> = d
            .players
            .iter()
            .enumerate()
            .map(|(i, p)| {
                d.frames
                    .iter()
                    .map(|f| match self.series {
                        Series::Gold => f.players[i].gold as f32,
                        Series::Cs => f.players[i].cs as f32,
                        Series::Takedowns => count(p.id, f.t, false),
                        Series::Deaths => count(p.id, f.t, true),
                    })
                    .collect()
            })
            .collect();
        let picked = d.players.iter().position(|p| p.id == self.who).unwrap_or(0);
        let series: Vec<Track> = d
            .players
            .iter()
            .zip(&lines)
            .enumerate()
            .map(|(i, (p, values))| Track {
                name: dd.champ_name(p.champ),
                color: self.team(p),
                picked: i == picked,
                values,
            })
            .collect();
        let times: Vec<f32> = d.frames.iter().map(|f| f.t).collect();
        team_chart(ui, "team", &times, &series, height);
    }

    fn moments(&mut self, ui: &mut Ui, dd: &DDragon, d: &Detail, height: f32) {
        let list = d.moments();
        let per = (((height - 36.0) / 30.0) as usize).max(1);
        let area = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), height));
        title_with(ui, "Key moments", |ui| pager(ui, area, &mut self.moment_page, per, list.len()));
        if list.is_empty() {
            ui.label(muted("Nothing recorded for this match.", 13.0));
        }
        {
            ui.spacing_mut().item_spacing.y = 2.0;
            for m in list.iter().skip(self.moment_page * per).take(per) {
                let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                if r.hovered() {
                    ui.painter().rect_filled(rect, 8, RAISED);
                }
                let who = d.player(m.who);
                let y = rect.center().y;
                let p = ui.painter();
                p.text(pos2(rect.left() + 6.0, y), Align2::LEFT_CENTER, clock(m.t), regular(13.0), MUTED);
                if let Some(x) = who {
                    p.circle_filled(pos2(rect.left() + 58.0, y), 4.0, self.team(x));
                    let icon = Rect::from_center_size(pos2(rect.left() + 82.0, y), vec2(24.0, 24.0));
                    if let Some(url) = dd.champ_icon(x.champ) {
                        picture(ui, &url, icon, 6, Color32::WHITE);
                    }
                }
                let big = m.text.ends_with("kill") || m.text == "Pentakill";
                let by = who.map_or("Minions or towers", |x| dd.champ_name(x.champ));
                let font = if big { bold(13.0) } else { regular(13.0) };
                p.text(pos2(rect.left() + 104.0, y), Align2::LEFT_CENTER, format!("{} · {by}", m.text), font, INK);
                if r.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Show the map at this moment").clicked() {
                    self.until = Some(m.t);
                    if who.is_some() {
                        self.who = m.who;
                    }
                }
            }
        }
    }

    fn ratings(&mut self, ui: &mut Ui, dd: &DDragon, d: &Detail) {
        title_with(ui, "How everyone played", |ui| {
            let note = if d.rift { "Compared within this match. Click a player to follow them." } else { "Grades need Summoner's Rift." };
            ui.label(muted(note, 12.0));
        });
        let w = ui.available_width();
        let at = |f: f32| w * f;
        let mut heads = vec![(0.0, "Player", ""), (0.27, "K / D / A", ""), (0.40, "CS", ""), (0.465, "Gold", ""), (0.555, "Damage", "")];
        if d.rift {
            heads.extend([
                (0.655, "Fighting", "Share of team kills and damage to champions"),
                (0.745, "Farming", "Gold and CS against the lane opponent"),
                (0.835, "Macro", "Damage to objectives, plus towers and monsters taken part in"),
                (0.92, "Sense", "Game sense: vision against the lane opponent, minus deaths your team got nothing for"),
            ]);
        } else {
            heads.push((0.655, "Items", ""));
        }
        let (rect, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
        for (x, label, hint) in heads {
            let t = ui.painter().text(rect.left_center() + vec2(at(x), 0.0), Align2::LEFT_CENTER, label, regular(12.0), MUTED);
            if !hint.is_empty() {
                ui.interact(t, ui.scope_id().with(label), Sense::hover()).on_hover_text(hint);
            }
        }
        ui.spacing_mut().item_spacing.y = 2.0;
        let rows: Vec<(&Participant, &Rating)> = d.players.iter().zip(&d.scores).collect();
        for (i, (p, r)) in rows.iter().enumerate() {
            if i > 0 && rows[i - 1].0.blue != p.blue {
                ui.add_space(6.0);
            }
            let (rect, mut hit) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
            let on = p.id == self.who;
            if on || hit.hovered() {
                ui.painter().rect_filled(rect, 8, if on { GRID } else { RAISED });
            }
            let bar = Rect::from_min_size(rect.min + vec2(2.0, 7.0), vec2(3.0, 18.0));
            ui.painter().rect_filled(bar, 1, self.team(p));
            let icon = Rect::from_min_size(rect.min + vec2(11.0, 3.0), vec2(26.0, 26.0));
            if let Some(url) = dd.champ_icon(p.champ) {
                picture(ui, &url, icon, 7, Color32::WHITE);
            }
            let y = rect.center().y;
            let clip = ui.painter().with_clip_rect(rect.with_max_x(rect.left() + at(0.26)));
            clip.text(pos2(icon.right() + 9.0, y), Align2::LEFT_CENTER, &p.name, if on { bold(13.0) } else { regular(13.0) }, INK);
            let q = ui.painter();
            let cell = |f: f32, s: String| {
                q.text(pos2(rect.left() + at(f), y), Align2::LEFT_CENTER, s, regular(13.0), INK);
            };
            cell(0.27, format!("{} / {} / {}", p.kills, p.deaths, p.assists));
            cell(0.40, p.cs.to_string());
            cell(0.465, thousands(p.gold));
            cell(0.555, thousands(p.damage));
            if d.rift {
                for (f, score) in [0.655, 0.745, 0.835, 0.92].into_iter().zip(r.scores()) {
                    let x = rect.left() + at(f);
                    q.text(pos2(x, y), Align2::LEFT_CENTER, grade(score), bold(14.0), INK);
                    let track = Rect::from_min_size(pos2(x + 17.0, y - 2.5), vec2(at(0.045), 5.0));
                    q.rect_filled(track, 2, AXIS);
                    q.rect_filled(track.with_max_x(track.left() + track.width() * score / 100.0), 2, accent());
                }
                hit = hit.on_hover_text(r.summary());
            } else {
                for (n, id) in p.items.iter().enumerate() {
                    let slot = Rect::from_min_size(pos2(rect.left() + at(0.655) + n as f32 * 29.0, y - 13.0), vec2(26.0, 26.0));
                    picture(ui, &dd.item_icon(*id), slot, 6, Color32::WHITE);
                }
            }
            if hit.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.who = p.id;
            }
        }
    }
}
