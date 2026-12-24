use crate::app::{App, ChampSort, Metric, Page};
use crate::ddragon::DDragon;
use crate::engine::Shared;
use crate::focus::{self, Focus, lane_map};
use crate::insight::{Perf, Trait};
use crate::match_view::MatchView;
use crate::model::*;
use crate::review::{Detail, Participant};
use crate::theme::*;
use crate::widgets::*;
use eframe::egui::{self, Align, Align2, Color32, CursorIcon, Layout, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use std::collections::HashMap;

const NORMAL_QUEUES: [i64; 4] = [400, 430, 480, 490];

pub fn day(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0)
        .map(|t| t.with_timezone(&chrono::Local).format("%-d %b").to_string())
        .unwrap_or_default()
}

pub fn queue_name(q: i64) -> &'static str {
    match q {
        420 => "Ranked solo",
        440 => "Ranked flex",
        q if Mode::of_queue(q) == Mode::Aram => "ARAM",
        q if Mode::of_queue(q) == Mode::Arena => "Arena",
        q if NORMAL_QUEUES.contains(&q) => "Normal",
        _ => "Other",
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Queue {
    All,
    Solo,
    Flex,
    Normal,
    Aram,
}

impl Queue {
    fn has(self, q: i64) -> bool {
        match self {
            Queue::All => true,
            Queue::Solo => q == 420,
            Queue::Flex => q == 440,
            Queue::Normal => NORMAL_QUEUES.contains(&q),
            Queue::Aram => queue_name(q) == "ARAM",
        }
    }
}

/// The champion you win with most reliably, or the one you play most while games are few.
pub fn best_champion(matches: &[MatchRow]) -> Option<u32> {
    let rows: Vec<&MatchRow> = matches.iter().filter(|m| m.duration >= 300).collect();
    let by = by_champion(&rows);
    let score = |g: &[&MatchRow]| {
        Sample { play: g.len() as u32, win: g.iter().filter(|m| m.win).count() as u32, pick: 0.0 }.score()
    };
    let solid = by.iter().filter(|c| c.1.len() >= 3).max_by(|a, b| score(&a.1).total_cmp(&score(&b.1)));
    solid.or(by.first()).map(|c| c.0)
}

pub fn plural(n: usize) -> String {
    format!("{n} {}", if n == 1 { "game" } else { "games" })
}

pub struct Sum {
    pub games: usize,
    pub win: f32,
    pub kda: f32,
    pub cs: f32,
    pub damage: f32,
}

impl Sum {
    pub fn of(games: &[&MatchRow]) -> Self {
        let n = games.len().max(1) as f32;
        let deaths: u32 = games.iter().map(|m| m.deaths).sum();
        Sum {
            games: games.len(),
            win: games.iter().filter(|m| m.win).count() as f32 / n,
            kda: games.iter().map(|m| m.kills + m.assists).sum::<u32>() as f32 / deaths.max(1) as f32,
            cs: games.iter().map(|m| m.cs as f32 / m.minutes()).sum::<f32>() / n,
            damage: games.iter().map(|m| m.damage as f32 / m.minutes()).sum::<f32>() / n,
        }
    }

    fn figures(&self) -> [(String, &'static str); 4] {
        [
            (format!("{:.0}%", self.win * 100.0), "Win rate"),
            (format!("{:.2}", self.kda), "KDA"),
            (format!("{:.1}", self.cs), "CS/min"),
            (thousands(self.damage as u32), "Damage/min"),
        ]
    }
}

pub fn by_champion<'a>(games: &[&'a MatchRow]) -> Vec<(u32, Vec<&'a MatchRow>)> {
    let mut by: HashMap<u32, Vec<&MatchRow>> = HashMap::new();
    for m in games {
        by.entry(m.champ).or_default().push(m);
    }
    let mut rows: Vec<_> = by.into_iter().collect();
    rows.sort_by_key(|(id, g)| (std::cmp::Reverse(g.len()), *id));
    rows
}

impl App {
    pub(crate) fn stats(&mut self, ui: &mut Ui, s: &Shared, dd: &DDragon) {
        if self.page == Page::Matches
            && let Some(view) = &mut self.review
        {
            if let Some(d) = s.details.iter().find(|d| d.id == view.id) {
                if view.show(ui, s, dd, d) {
                    self.review = None;
                }
                return;
            }
            self.review = None;
        }
        if self.page == Page::Arena {
            return self.arena(ui, s, dd);
        }
        if self.page == Page::Overall {
            self.profile_header(ui, s, dd);
        } else {
            heading(ui, match self.page {
                Page::Matches => "Matches",
                Page::Champions => "Champions",
                Page::Lanes => "Lanes",
                _ => "",
            });
        }
        let filters = (self.queue, self.span);
        ui.horizontal(|ui| {
            if self.page == Page::Lanes && !matches!(self.queue, Queue::Solo | Queue::Flex | Queue::Normal) {
                self.queue = Queue::Normal;
            }
            let queues: Vec<(Queue, String)> = if self.page == Page::Lanes {
                vec![(Queue::Solo, "Solo".into()), (Queue::Flex, "Flex".into()), (Queue::Normal, "Normal".into())]
            } else {
                vec![
                    (Queue::All, "All".into()),
                    (Queue::Solo, "Solo".into()),
                    (Queue::Flex, "Flex".into()),
                    (Queue::Normal, "Normal".into()),
                    (Queue::Aram, "ARAM".into()),
                ]
            };
            segmented(ui, &mut self.queue, &queues);
            if s.downloads_left > 0 {
                ui.spinner();
                ui.label(muted(format!("Saving {} matches", s.downloads_left), 13.0));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                segmented(ui, &mut self.span, &[(20, "Last 20".into()), (50, "Last 50".into()), (usize::MAX, "All time".into())]);
            });
        });
        if filters != (self.queue, self.span) {
            self.list_page = 0;
        }
        ui.add_space(4.0);
        // Anything under five minutes is a remake.
        let all: Vec<&MatchRow> = s.matches.iter().filter(|m| m.duration >= 300 && self.queue.has(m.queue)).collect();
        let games = &all[all.len().saturating_sub(self.span)..];
        if games.is_empty() {
            card(ui, |ui| {
                title(ui, "No games here yet");
                ui.label(muted("Open the League client and your recent matches are saved. New games are added after each match.", 14.0));
            });
            return;
        }
        let mine: Vec<(&Detail, &Participant)> = s
            .details
            .iter()
            .filter(|d| games.iter().any(|m| m.id == d.id))
            .filter_map(|d| Some((d, d.by_puuid(&s.my_puuid)?)))
            .collect();
        match self.page {
            Page::Matches => self.match_list(ui, s, dd, games),
            Page::Champions => self.champions(ui, s, dd, games, &mine),
            Page::Lanes => self.lanes(ui, s, dd, &mine),
            _ => self.overall(ui, s, dd, games, &mine),
        }
    }

    /// The profile banner at the top of the Overall page: artwork, icon, level and name.
    fn profile_header(&self, ui: &mut Ui, s: &Shared, dd: &DDragon) {
        let banner = s.mastery.map(|m| m.0).or_else(|| best_champion(&s.matches));
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 150.0), Sense::hover());
        ui.painter().rect_filled(rect, 18, SURFACE);
        if let Some(url) = banner.and_then(|c| dd.splash(c)) {
            const ART: f32 = 1215.0 / 717.0;
            let shape = rect.width() / rect.height();
            let (w, h) = if shape > ART { (1.0, ART / shape) } else { (shape / ART, 1.0) };
            let uv = Rect::from_min_size(pos2((1.0 - w) / 2.0, (1.0 - h) * 0.15), vec2(w, h));
            egui::Image::from_uri(url).show_loading_spinner(false).uv(uv).corner_radius(18).tint(Color32::from_gray(80)).paint_at(ui, rect);
            fade_down(ui, rect, SURFACE.gamma_multiply(0.15), SURFACE.gamma_multiply(0.9));
        }
        let center = pos2(rect.center().x, rect.top() + 56.0);
        let account = s.account.as_ref();
        if let Some(id) = account.map(|a| a.icon).filter(|i| *i > 0) {
            picture(ui, &dd.profile_icon(id), Rect::from_center_size(center, vec2(80.0, 80.0)), 40, Color32::WHITE);
        } else {
            ui.painter().circle_filled(center, 40.0, RAISED);
        }
        ui.painter().circle_stroke(center, 43.0, Stroke::new(3.0, accent()));
        if let Some(level) = account.map(|a| a.level).filter(|l| *l > 0) {
            let b = pos2(center.x, center.y + 44.0);
            ui.painter().circle_filled(b, 15.0, accent());
            ui.painter().text(b, Align2::CENTER_CENTER, level.to_string(), bold(13.0), on_accent());
        }
        let name = account.map_or("Not signed in", |a| a.name.as_str());
        ui.painter().text(pos2(rect.center().x, rect.bottom() - 22.0), Align2::CENTER_CENTER, name, bold(23.0), INK);
        ui.add_space(8.0);
    }

    fn overall(&mut self, ui: &mut Ui, s: &Shared, dd: &DDragon, games: &[&MatchRow], mine: &[(&Detail, &Participant)]) {
        let total = Sum::of(games);
        let flex = self.queue == Queue::Flex;
        let rank_queue = if flex { "RANKED_FLEX_SR" } else { "RANKED_SOLO_5x5" };
        let ranks: Vec<&RankSnapshot> = s.ranks.iter().filter(|r| r.queue == rank_queue).collect();
        let solo = s.ranks.iter().filter(|r| r.queue == "RANKED_SOLO_5x5").next_back();
        let flex_rank = s.ranks.iter().filter(|r| r.queue == "RANKED_FLEX_SR").next_back();
        card_cols(ui, &[1.0, 1.0, 1.0], |c| {
            rank_orb(&mut c[0], "Solo / duo", solo);
            mastery_orb(&mut c[1], dd, s.mastery);
            rank_orb(&mut c[2], "Flex", flex_rank);
        });
        let wr_points = rolling(games, 10, |m| m.win as u32 as f32);
        let kda_points = rolling(games, 5, |m| m.kda());
        card_cols(ui, &[1.0, 1.0], |c| {
            card_h(&mut c[0], 150.0, |ui| {
                title_with(ui, "Win rate", |ui| ui.label(strong(format!("{:.0}%", total.win * 100.0), 22.0)));
                line_chart(ui, Line { id: "wr", points: &wr_points, format: &|v| format!("{:.0}%", v * 100.0), reference: Some(0.5), height: 96.0 });
            });
            card_h(&mut c[1], 150.0, |ui| {
                title_with(ui, "KDA", |ui| ui.label(strong(format!("{:.2}", total.kda), 22.0)));
                line_chart(ui, Line { id: "kda", points: &kda_points, format: &|v| format!("{v:.1}"), reference: None, height: 96.0 });
            });
        });

        let perfs: Vec<&Perf> = mine.iter().map(|m| &m.1.perf).collect();
        let traits = s.baseline.traits(&perfs);
        let empty = if perfs.len() < 3 { "Needs 3 saved games on Summoner's Rift." } else { "Nothing stands out yet." };
        card_cols(ui, &[1.0, 1.0], |c| {
            for (ui, (name, list, good)) in c.iter_mut().zip([("Strong sides", &traits.good, true), ("Weak sides", &traits.bad, false)]) {
                card_h(ui, 196.0, |ui| {
                    title_with(ui, name, |ui| {
                        if !list.is_empty() {
                            ui.label(muted("Line marks your role's average", 12.0));
                        }
                    });
                    if list.is_empty() {
                        ui.label(muted(empty, 13.0));
                    }
                    list.iter().for_each(|t| trait_bar(ui, t, good));
                });
            }
        });

        card_cols(ui, &[1.0, 1.0], |c| {
            card_h(&mut c[0], 350.0, |ui| {
                title(ui, "Most played champions");
                for (champ, g) in by_champion(games).into_iter().take(6) {
                    champion_bar(ui, dd, champ, &Sum::of(&g));
                }
            });
            card_h(&mut c[1], 153.0, |ui| {
                title_with(ui, "Performance", |ui| {
                    let options = [
                        (Metric::WinRate, "Win rate"),
                        (Metric::Kda, "KDA"),
                        (Metric::Gold, "Gold per minute"),
                        (Metric::Damage, "Damage per minute"),
                        (Metric::Vision, "Vision per minute"),
                        (Metric::Rank, "Rank"),
                    ];
                    let now = options.iter().find(|o| o.0 == self.metric).map_or("", |o| o.1);
                    egui::ComboBox::from_id_salt("metric").selected_text(now).show_ui(ui, |ui| {
                        for (m, label) in options {
                            ui.selectable_value(&mut self.metric, m, label);
                        }
                    });
                });
                if self.metric == Metric::Rank {
                    let points: Vec<(String, f32)> =
                        ranks.iter().filter(|r| r.ts >= games[0].ts).map(|r| (day(r.ts), r.ladder())).collect();
                    if points.len() < 2 {
                        ui.label(muted("Your rank is saved each time it changes, so this fills in as you play ranked.", 13.0));
                        return;
                    }
                    line_chart(ui, Line { id: "perf", points: &points, format: &ladder_label, reference: None, height: 114.0 });
                    return;
                }
                let metric = self.metric;
                let value = |m: &MatchRow| match metric {
                    Metric::WinRate => m.win as u32 as f32,
                    Metric::Kda => m.kda(),
                    Metric::Gold => m.gold as f32 / m.minutes(),
                    Metric::Damage => m.damage as f32 / m.minutes(),
                    _ => m.vision as f32 / m.minutes(),
                };
                let format = |v: f32| match metric {
                    Metric::WinRate => format!("{:.0}%", v * 100.0),
                    Metric::Gold | Metric::Damage => thousands(v.max(0.0) as u32),
                    _ => format!("{v:.1}"),
                };
                let points = rolling(games, if metric == Metric::WinRate { 10 } else { 5 }, value);
                let reference = (metric == Metric::WinRate).then_some(0.5);
                line_chart(ui, Line { id: "perf", points: &points, format: &format, reference, height: 114.0 });
            });
            card_h(&mut c[1], 153.0, |ui| {
                title_with(ui, "CS per minute", |ui| ui.label(strong(format!("{:.1}", total.cs), 16.0)));
                let points = rolling(games, 5, |m| m.cs as f32 / m.minutes());
                let format = |v: f32| format!("{v:.1}");
                line_chart(ui, Line { id: "cs", points: &points, format: &format, reference: None, height: 114.0 });
            });
        });
    }

    fn champions(&mut self, ui: &mut Ui, s: &Shared, dd: &DDragon, games: &[&MatchRow], mine: &[(&Detail, &Participant)]) {
        let focus = |(champ, games)| {
            let of_champ = mine.iter().filter(|m| m.1.champ == champ).copied().collect();
            (champ, Focus::new(s, games, of_champ))
        };
        let mut rows: Vec<(u32, Focus)> = by_champion(games).into_iter().map(focus).collect();
        let sorted_by = self.champ_sort;
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 34.0), Layout::left_to_right(Align::Center), |ui| {
            ui.label(muted("Sort by", 13.0));
            segmented(ui, &mut self.champ_sort, &[
                (ChampSort::Games, "Most played".into()),
                (ChampSort::WinRate, "Win rate".into()),
                (ChampSort::Kda, "KDA".into()),
                (ChampSort::Cs, "CS".into()),
                (ChampSort::Damage, "Damage".into()),
            ]);
            if self.champ_sort != ChampSort::Games {
                ui.label(muted("Fewer than 3 games are listed last", 12.0));
            }
        });
        let sort = self.champ_sort;
        if sort != sorted_by {
            self.list_page = 0;
        }
        let key = |r: &Sum| match sort {
            ChampSort::Games => r.games as f32,
            ChampSort::WinRate => r.win,
            ChampSort::Kda => r.kda,
            ChampSort::Cs => r.cs,
            ChampSort::Damage => r.damage,
        };
        let solid = |r: &Sum| sort == ChampSort::Games || r.games >= 3;
        rows.sort_by(|(ia, a), (ib, b)| {
            let (a, b) = (&a.sum, &b.sum);
            solid(b).cmp(&solid(a)).then(key(b).total_cmp(&key(a))).then(b.games.cmp(&a.games)).then(ia.cmp(ib))
        });
        self.champion_rows(ui, dd, &rows);
    }

    /// One row per champion. A click opens the row and shows everything known about it.
    fn champion_rows(&mut self, ui: &mut Ui, dd: &DDragon, rows: &[(u32, Focus)]) {
        const GAP: f32 = 8.0;
        ui.spacing_mut().item_spacing.y = GAP;
        let area = ui.available_rect_before_wrap();
        let room = area.height() - 28.0 - GAP;
        let fit = |h: f32| (((h + GAP) / (ROW + GAP)) as usize).max(1);
        let per = fit(room);
        self.list_page = self.list_page.min(rows.len().saturating_sub(1) / per);
        let open = self.open_champ.and_then(|c| rows.iter().position(|r| r.0 == c));
        let first = self.list_page * per;
        let (start, count) = match open {
            Some(e) => {
                let count = fit(room - OPEN);
                (if e < first { e } else { first.max((e + 1).saturating_sub(count)) }, count)
            }
            None => (first, per),
        };
        for (i, (champ, focus)) in rows.iter().enumerate().skip(start).take(count) {
            if stat_row(ui, dd.champ_icon(*champ), dd.champ_name(*champ), focus, open == Some(i)).clicked() {
                self.open_champ = Some(*champ).filter(|_| open != Some(i));
            }
        }
        ui.vertical_centered(|ui| {
            if open.is_some() {
                if rows.len() > count {
                    ui.label(muted(format!("Close this champion to see all {}.", rows.len()), 13.0));
                }
            } else {
                pager(ui, area, &mut self.list_page, per, rows.len());
            }
        });
    }

    fn arena(&mut self, ui: &mut Ui, s: &Shared, dd: &DDragon) {
        heading(ui, "Arena");
        ui.vertical_centered(|ui| {
            let why = "Your own Arena record. OP.GG's data service has no Arena builds, so there are none to show.";
            ui.label(muted(why, 13.0));
        });
        ui.add_space(6.0);
        let games: Vec<&MatchRow> = s.matches.iter().filter(|m| Mode::of_queue(m.queue) == Mode::Arena).collect();
        if games.is_empty() {
            card(ui, |ui| {
                title(ui, "No Arena games saved yet");
                ui.label(muted("Play Arena with RSDeck open and your champions show up here.", 14.0));
            });
            return;
        }
        let rows: Vec<(u32, Focus)> =
            by_champion(&games).into_iter().map(|(c, g)| (c, Focus::new(s, g, Vec::new()))).collect();
        self.champion_rows(ui, dd, &rows);
    }

    fn lanes(&mut self, ui: &mut Ui, s: &Shared, dd: &DDragon, mine: &[(&Detail, &Participant)]) {
        let lanes: Vec<(Role, Focus)> = Role::ALL
            .into_iter()
            .filter_map(|role| {
                let of_role: Vec<_> = mine.iter().filter(|m| m.1.role == Some(role)).copied().collect();
                let rows = s.matches.iter().filter(|m| of_role.iter().any(|d| d.0.id == m.id)).collect();
                (!of_role.is_empty()).then(|| (role, Focus::new(s, rows, of_role)))
            })
            .collect();
        let hint = if lanes.is_empty() {
            "Lanes fill in as your Summoner's Rift matches are saved."
        } else {
            "Click a lane for grades, charts and champions."
        };
        ui.vertical_centered(|ui| ui.label(muted(hint, 13.0)));
        let size = ui.available_height().min(ui.available_width()).min(560.0);
        if let Some(role) = lane_map(ui, dd, size, &lanes) {
            self.open_lane = Some(role);
        }
        let Some((role, focus)) = lanes.iter().find(|l| Some(l.0) == self.open_lane) else { return };
        let frame = egui::Frame::new().fill(SURFACE).stroke(Stroke::new(1.0, AXIS)).corner_radius(22).inner_margin(24);
        let modal = egui::Modal::new(egui::Id::unique("lane"))
            .backdrop_color(Color32::from_black_alpha(170))
            .frame(frame)
            .show(ui.ctx(), |ui| {
                ui.set_width(1080.0);
                let mut close = false;
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                    lane_icon(ui.painter(), rect.shrink(3.0), *role, accent());
                    ui.label(strong(role.label(), 24.0));
                    let sum = &focus.sum;
                    ui.label(muted(format!("{} · {:.0}% won · {:.2} KDA", plural(sum.games), sum.win * 100.0, sum.kda), 14.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (rect, r) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
                        ui.painter().rect_filled(rect, 10, if r.hovered() { AXIS } else { RAISED });
                        ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon::HIDE, icons(13.0), INK);
                        close = r.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Close").clicked();
                    });
                });
                ui.add_space(8.0);
                focus.show(ui);
                focus.show_lane(ui, dd);
                close
            });
        if modal.inner || modal.should_close() {
            self.open_lane = None;
        }
    }

    fn match_list(&mut self, ui: &mut Ui, s: &Shared, dd: &DDragon, games: &[&MatchRow]) {
        ui.spacing_mut().item_spacing.y = 8.0;
        let area = ui.available_rect_before_wrap();
        let per = (((area.height() - 28.0) / 70.0) as usize).max(1);
        self.list_page = self.list_page.min(games.len().saturating_sub(1) / per);
        for m in games.iter().rev().skip(self.list_page * per).take(per) {
            let ready = s.details.iter().any(|d| d.id == m.id);
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::click());
            row_back(ui, rect, r.hovered() && ready);
            let bar = Rect::from_min_size(rect.min + vec2(12.0, 16.0), vec2(4.0, 30.0));
            ui.painter().rect_filled(bar, 2, if m.win { accent() } else { AXIS });
            let icon = Rect::from_min_size(rect.min + vec2(28.0, 10.0), vec2(42.0, 42.0));
            if let Some(url) = dd.champ_icon(m.champ) {
                picture(ui, &url, icon, 11, Color32::WHITE);
            }
            let w = rect.width();
            let p = ui.painter();
            let pair = |x: f32, a: String, b: String, color: Color32| {
                p.text(pos2(rect.left() + x, rect.top() + 12.0), Align2::LEFT_TOP, a, bold(14.0), INK);
                p.text(pos2(rect.left() + x, rect.top() + 33.0), Align2::LEFT_TOP, b, regular(12.0), color);
            };
            let (result, color) = if m.win { ("Win", accent()) } else { ("Loss", MUTED) };
            pair(84.0, dd.champ_name(m.champ).to_owned(), result.to_owned(), color);
            pair(w * 0.22, queue_name(m.queue).to_owned(), format!("{} · {}", day(m.ts), clock(m.duration as f32)), MUTED);
            pair(w * 0.36, format!("{} / {} / {}", m.kills, m.deaths, m.assists), format!("{:.1} KDA", m.kda()), MUTED);
            pair(w * 0.48, format!("{:.1}", m.cs as f32 / m.minutes()), "CS/min".into(), MUTED);
            pair(w * 0.56, thousands(m.damage), "Damage".into(), MUTED);
            for (i, id) in m.items.iter().enumerate() {
                let at = Rect::from_min_size(pos2(rect.left() + w * 0.66 + i as f32 * 31.0, rect.top() + 17.0), vec2(28.0, 28.0));
                picture(ui, &dd.item_icon(*id), at, 7, Color32::WHITE);
            }
            if ready {
                p.text(rect.right_center() - vec2(18.0, 0.0), Align2::RIGHT_CENTER, icon::RIGHT, icons(12.0), MUTED);
                if r.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Open the match review").clicked() {
                    let me = s.details.iter().find(|d| d.id == m.id).and_then(|d| d.by_puuid(&s.my_puuid)).map_or(1, |p| p.id);
                    self.review = Some(MatchView::new(m.id, me));
                }
            } else {
                r.on_hover_text("No saved details, so this match can't be reviewed");
            }
        }
        ui.vertical_centered(|ui| pager(ui, area, &mut self.list_page, per, games.len()));
    }
}

fn rolling(games: &[&MatchRow], size: usize, value: impl Fn(&MatchRow) -> f32) -> Vec<(String, f32)> {
    let mean = |w: &[&MatchRow]| w.iter().map(|m| value(m)).sum::<f32>() / size as f32;
    games.windows(size).map(|w| (day(w[size - 1].ts), mean(w))).collect()
}

const ROW: f32 = 68.0;
const OPEN: f32 = focus::HEIGHT + 26.0;

fn row_back(ui: &Ui, rect: Rect, lit: bool) {
    ui.painter().rect_filled(rect, 16, if lit { RAISED } else { glass() });
    outline(ui, rect, 16, if lit { AXIS } else { GRID });
}

/// One champion: name, what stands out, and four numbers. Open rows continue with the full picture.
fn stat_row(ui: &mut Ui, icon: Option<String>, name: &str, focus: &Focus, open: bool) -> egui::Response {
    let height = if open { ROW + OPEN } else { ROW };
    let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let rect = whole.with_max_y(whole.top() + ROW);
    let r = ui.interact(rect, ui.scope_id().with(("row", name)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    row_back(ui, whole, r.hovered() && !open);
    if open {
        outline(ui, whole, 16, accent());
        let inside = Rect::from_min_max(pos2(whole.left() + 24.0, rect.bottom() + 8.0), whole.max - vec2(24.0, 12.0));
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("open", name)).max_rect(inside));
        focus.show(&mut child);
    }
    let mut x = rect.left() + 20.0;
    if let Some(url) = icon {
        picture(ui, &url, Rect::from_min_size(rect.min + vec2(12.0, 11.0), vec2(46.0, 46.0)), 12, Color32::WHITE);
        x = rect.left() + 72.0;
    }
    let arrow = if open { icon::UP } else { icon::DOWN };
    ui.painter().text(rect.right_center() - vec2(20.0, 0.0), Align2::RIGHT_CENTER, arrow, icons(12.0), MUTED);
    let figures = focus.sum.figures();
    let left = rect.right() - 36.0 - 92.0 * figures.len() as f32;
    for (i, (value, label)) in figures.into_iter().enumerate() {
        let at = pos2(left + 92.0 * i as f32, rect.top() + 14.0);
        ui.painter().text(at, Align2::LEFT_TOP, value, bold(16.0), INK);
        ui.painter().text(at + vec2(0.0, 23.0), Align2::LEFT_TOP, label, regular(12.0), MUTED);
    }
    let clip = ui.painter().with_clip_rect(rect.with_max_x(left - 10.0));
    let named = clip.text(pos2(x, rect.top() + 13.0), Align2::LEFT_TOP, name, bold(16.0), INK);
    clip.text(pos2(named.right() + 10.0, rect.top() + 17.0), Align2::LEFT_TOP, plural(focus.sum.games), regular(12.0), MUTED);
    let (t, at) = (&focus.traits, pos2(x, rect.top() + 38.0));
    if t.good.is_empty() && t.bad.is_empty() {
        let few = focus.graded() < 3;
        let why = if few { "Strong sides need 3 saved games on Summoner's Rift" } else { "Close to average in everything" };
        clip.text(at, Align2::LEFT_TOP, why, regular(13.0), MUTED);
    } else {
        traits_line(&clip, at, t, 3, 13.0);
    }
    r
}

/// Lays out an orb: a big emblem or icon drawn by `inside`, then three centered lines below it.
fn orb(ui: &mut Ui, inside: impl FnOnce(&mut Ui, Pos2), title: &str, line: &str, note: &str) {
    card_h(ui, 150.0, |ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 124.0), Sense::hover());
        let c = pos2(rect.center().x, rect.top() + 48.0);
        inside(ui, c);
        let p = ui.painter();
        p.text(pos2(rect.center().x, c.y + 50.0), Align2::CENTER_CENTER, title, regular(12.0), MUTED);
        p.text(pos2(rect.center().x, c.y + 68.0), Align2::CENTER_CENTER, line, bold(15.0), INK);
        p.text(pos2(rect.center().x, c.y + 86.0), Align2::CENTER_CENTER, note, regular(12.0), MUTED);
    });
}

fn empty_orb(p: &egui::Painter, c: Pos2) {
    p.circle(c, 42.0, PAGE, Stroke::new(3.0, AXIS));
    p.text(c, Align2::CENTER_CENTER, "\u{2014}", bold(26.0), MUTED);
}

/// Riot''s ranked emblems, hosted by Community Dragon.
fn rank_emblem(tier: &str) -> String {
    format!(
        "https://raw.communitydragon.org/latest/plugins/rcp-fe-lol-static-assets/global/default/images/ranked-emblem/emblem-{}.png",
        tier.to_lowercase()
    )
}

fn rank_orb(ui: &mut Ui, title: &str, snap: Option<&RankSnapshot>) {
    let (line, note) = match snap {
        Some(r) => (r.label(), format!("{}W {}L", r.wins, r.losses)),
        None => ("Unranked".to_owned(), String::new()),
    };
    orb(ui, |ui, c| match snap {
        Some(r) => picture(ui, &rank_emblem(&r.tier), Rect::from_center_size(c, vec2(96.0, 96.0)), 0, Color32::WHITE),
        None => empty_orb(ui.painter(), c),
    }, title, &line, &note);
}

fn mastery_orb(ui: &mut Ui, dd: &DDragon, mastery: Option<(u32, u32)>) {
    let (line, note) = match mastery {
        Some((champ, score)) => (thousands(score), format!("on {}", dd.champ_name(champ))),
        None => ("Not available".to_owned(), String::new()),
    };
    orb(ui, |ui, c| match mastery.and_then(|m| dd.champ_icon(m.0)) {
        Some(url) => {
            picture(ui, &url, Rect::from_center_size(c, vec2(80.0, 80.0)), 40, Color32::WHITE);
            ui.painter().circle_stroke(c, 43.0, Stroke::new(3.0, accent()));
        }
        None => empty_orb(ui.painter(), c),
    }, "Mastery", &line, &note);
}
fn trait_bar(ui: &mut Ui, t: &Trait, good: bool) {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
    let p = ui.painter();
    p.text(rect.left_top() + vec2(0.0, 4.0), Align2::LEFT_TOP, t.skill.title(), bold(14.0), INK);
    p.text(rect.right_top() + vec2(0.0, 5.0), Align2::RIGHT_TOP, t.reading(), regular(13.0), MUTED);
    let track = Rect::from_min_size(rect.left_top() + vec2(0.0, 30.0), vec2(rect.width(), 6.0));
    p.rect_filled(track, 3, GRID);
    p.rect_filled(track.with_max_x(track.left() + track.width() * t.level()), 3, if good { accent() } else { FOE });
    p.vline(track.center().x, track.y_range().expand(3.0), Stroke::new(2.0, INK));
    r.on_hover_text(t.explain());
}

pub fn champion_bar(ui: &mut Ui, dd: &DDragon, champ: u32, sum: &Sum) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
    let icon = Rect::from_min_size(rect.min + vec2(0.0, 4.0), vec2(38.0, 38.0));
    if let Some(url) = dd.champ_icon(champ) {
        picture(ui, &url, icon, 10, Color32::WHITE);
    }
    let p = ui.painter();
    let x = icon.right() + 12.0;
    p.text(pos2(x, rect.top() + 5.0), Align2::LEFT_TOP, dd.champ_name(champ), bold(14.0), INK);
    let note = format!("{} · {:.1} KDA", plural(sum.games), sum.kda);
    p.text(pos2(rect.right(), rect.top() + 6.0), Align2::RIGHT_TOP, format!("{:.0}% won", sum.win * 100.0), bold(13.0), INK);
    p.text(pos2(rect.right() - 82.0, rect.top() + 6.0), Align2::RIGHT_TOP, note, regular(12.0), MUTED);
    let track = Rect::from_min_max(pos2(x, rect.top() + 30.0), pos2(rect.right(), rect.top() + 36.0));
    p.rect_filled(track, 3, GRID);
    if sum.win > 0.0 {
        p.rect_filled(track.with_max_x(track.left() + track.width() * sum.win), 3, accent());
    }
}
