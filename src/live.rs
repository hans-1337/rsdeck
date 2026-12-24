use crate::app::{App, Page};
use crate::ddragon::DDragon;
use crate::engine::{Shared, main_role, page_title};
use crate::stats::{Sum, by_champion, plural};
use crate::model::*;
use crate::theme::*;
use crate::tips::{Tone, tips};
use crate::widgets::*;
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, Image, Layout, Rect, Sense, Ui, pos2, vec2,
};

const MIN_ITEM_SAMPLE: u32 = 20;
const HERO: f32 = 92.0;
const ROW: f32 = 54.0;

#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub s: &'a Shared,
    pub dd: &'a DDragon,
    pub game: Option<&'a Game>,
    pub mode: Mode,
    pub champ: u32,
    pub role: Option<Role>,
    pub versus: Option<u32>,
}

impl<'a> Scene<'a> {
    fn of(s: &'a Shared, dd: &'a DDragon, game: &'a Game) -> Self {
        let me = game.me();
        let champ = me.map_or(0, |p| p.champ);
        let base = Scene { s, dd, game: Some(game), mode: Mode::Rift, champ, role: None, versus: None };
        match game.mode {
            Mode::Rift => Scene {
                role: me.and_then(|p| p.role),
                versus: game.lane_opponent(s.opponent_pick).map(|p| p.champ),
                ..base
            },
            Mode::Aram => Scene { mode: Mode::Aram, role: Some(Role::Mid), ..base },
            Mode::Arena => Scene { role: main_role(&s.meta, champ), ..base },
            Mode::Other => base,
        }
    }

    fn game_mode(&self) -> Mode {
        self.game.map_or(self.mode, |g| g.mode)
    }

    /// Arena has no builds of its own, so it borrows the ones from Summoner's Rift.
    fn borrowed(&self) -> bool {
        self.game_mode() == Mode::Arena
    }

    fn overall(&self) -> Option<BuildKey> {
        Some(BuildKey { mode: self.mode, champ: self.champ, role: self.role?, versus: None }).filter(|k| k.champ != 0)
    }

    fn lane(&self) -> Option<BuildKey> {
        self.overall().filter(|_| self.versus.is_some()).map(|k| BuildKey { versus: self.versus, ..k })
    }

    fn owned(&self) -> &[u32] {
        self.game.and_then(|g| g.me()).map_or(&[], |p| &p.items)
    }
}

impl App {
    pub(crate) fn live(&mut self, ui: &mut Ui, s: &Shared, dd: &DDragon) {
        if s.game.is_none() && !self.editing {
            return self.waiting(ui, s);
        }
        let scene = s.game.as_ref().map(|g| Scene::of(s, dd, g));
        if let (Some(scene), Some(game)) = (scene, &s.game) {
            self.hero(ui, scene, game);
        }
        let mode = s.game.as_ref().map_or(self.arrange, |g| g.mode);
        let mut settings = s.settings.clone();
        let layout = settings.layout(mode);
        if self.editing {
            card(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(strong("Arrange panels", 16.0));
                    if s.game.is_none() {
                        let modes = [Mode::Rift, Mode::Aram, Mode::Arena].map(|m| (m, m.label().to_owned()));
                        segmented(ui, &mut self.arrange, &modes);
                    } else {
                        ui.label(muted(format!("{} layout", mode.label()), 13.0));
                    }
                    for panel in layout.hidden(mode) {
                        if ui.button(format!("Show {}", panel.label(mode).to_lowercase())).clicked() {
                            layout.show(panel);
                        }
                    }
                    if ui.button("Reset layout").clicked() {
                        *layout = LiveLayout::standard(mode);
                    }
                    if primary_button(ui, "Done").clicked() {
                        self.editing = false;
                    }
                });
            });
        }
        // Picks only matter while you can still choose.
        let playing = s.game.as_ref().is_some_and(|g| g.stage == Stage::Live) && !self.editing;
        let shown = |p: &&Panel| Panel::offered(mode).contains(p) && !(playing && **p == Panel::Picks);
        let columns: Vec<(f32, Vec<Panel>)> = [1.0, 1.3, 1.0]
            .into_iter()
            .zip(&layout.0)
            .map(|(w, c)| (w, c.iter().filter(shown).copied().collect::<Vec<_>>()))
            .filter(|c| !c.1.is_empty() || self.editing)
            .collect();
        if columns.is_empty() {
            card(ui, |ui| {
                ui.label(muted("Every panel is hidden. Use the pencil above to bring some back.", 14.0));
            });
        }
        let mut moved = None;
        let weights: Vec<f32> = columns.iter().map(|c| c.0).collect();
        if !columns.is_empty() {
            cols(ui, &weights, 12.0, |uis| {
                for (ui, (_, panels)) in uis.iter_mut().zip(&columns) {
                    for panel in panels {
                        let top = ui.cursor().min;
                        card(ui, |ui| match scene {
                            Some(scene) => self.panel(ui, *panel, scene),
                            None => ui.set_min_height(110.0),
                        });
                        if self.editing {
                            let below = 6.0 + ui.spacing().item_spacing.y;
                            let rect = Rect::from_min_max(top, pos2(ui.max_rect().right(), ui.cursor().top() - below));
                            if let Some(shift) = arrange_cover(ui, *panel, mode, rect) {
                                moved = Some((*panel, shift));
                            }
                        }
                    }
                }
            });
        }
        if let Some((panel, shift)) = moved {
            layout.shift(panel, shift);
        }
        if settings != s.settings {
            self.engine.update_settings(settings);
        }
    }

    pub(crate) fn panel(&mut self, ui: &mut Ui, panel: Panel, scene: Scene) {
        for key in [scene.overall(), scene.lane()].into_iter().flatten() {
            self.engine.ensure_build(key);
        }
        let needs_lane = !matches!(panel, Panel::Tips | Panel::Enemies | Panel::Allies | Panel::Picks | Panel::Record);
        let mode = scene.game_mode();
        let disabled = match panel {
            Panel::Build | Panel::Skills => !scene.s.settings.builds,
            Panel::Runes => !scene.s.settings.runes,
            Panel::Lane | Panel::Matchups => !scene.s.settings.matchups,
            _ => false,
        };
        if disabled {
            title(ui, panel.label(mode));
            ui.label(muted("Turned off in Settings, under Data sources.", 13.0));
            return;
        }
        if needs_lane && scene.overall().is_none() {
            title(ui, panel.label(mode));
            let why = if mode == Mode::Other { "There is no data for this game mode." } else { "Pick a champion to see this." };
            ui.label(muted(why, 13.0));
            return;
        }
        match panel {
            Panel::Tips => self.tips_panel(ui, scene),
            Panel::Enemies => self.team(ui, scene, false),
            Panel::Allies => self.team(ui, scene, true),
            Panel::Build => self.build_panel(ui, scene),
            Panel::Skills => self.skills_panel(ui, scene),
            Panel::Runes => self.runes_panel(ui, scene),
            Panel::Lane => lane_panel(ui, scene),
            Panel::Matchups => matchups_panel(ui, scene),
            Panel::Picks => picks_panel(ui, scene),
            Panel::Record => record_panel(ui, scene),
        }
    }

    fn shown_key(&self, scene: Scene) -> Option<BuildKey> {
        scene.lane().filter(|_| self.against_lane).or(scene.overall())
    }

    fn waiting(&mut self, ui: &mut Ui, s: &Shared) {
        ui.add_space(ui.ctx().content_rect().height() * 0.28);
        ui.vertical_centered(|ui| {
            let (head, body) = if s.lcu.is_some() {
                ("Ready for your next game", "Champion select and live games show up here on their own.")
            } else {
                ("League isn't running", "Start the client and this screen connects on its own.")
            };
            ui.label(strong(head, 34.0));
            ui.label(muted(body, 16.0));
            ui.add_space(14.0);
            let (rect, _) = ui.allocate_exact_size(vec2(270.0, 34.0), Sense::hover());
            let mut row = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
            if primary_button(&mut row, "Explore builds").clicked() {
                self.page = Page::Rift;
            }
            if row.button("Arrange panels").on_hover_text("Choose what you see during a game").clicked() {
                self.editing = true;
            }
        });
    }

    fn hero(&mut self, ui: &mut Ui, scene: Scene, game: &Game) {
        if game.mode == Mode::Rift
            && let (Some(me), Some(enemy)) = (
                game.me().filter(|p| p.champ != 0),
                scene.versus.and_then(|v| game.players.iter().find(|p| !p.ally && p.champ == v)),
            )
        {
            return self.hero_versus(ui, scene, game, me, enemy);
        }
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HERO), Sense::hover());
        ui.painter().rect_filled(rect, 18, SURFACE);
        let button = Rect::from_min_size(rect.right_top() + vec2(-46.0, 12.0), vec2(34.0, 34.0));
        let edit = |ui: &mut Ui, editing: &mut bool| {
            let r = ui.interact(button, ui.scope_id().with("customize"), Sense::click());
            ui.painter().rect_filled(button, 10, if r.hovered() || *editing { GRID } else { RAISED });
            ui.painter().text(button.center(), Align2::CENTER_CENTER, icon::EDIT, icons(15.0), INK);
            if r.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Customize this tab").clicked() {
                *editing = !*editing;
            }
        };
        let Some(me) = game.me().filter(|p| p.champ != 0) else {
            ui.painter().text(rect.left_center() + vec2(22.0, 0.0), Align2::LEFT_CENTER, "Champion select", bold(26.0), INK);
            edit(ui, &mut self.editing);
            ui.add_space(6.0);
            return;
        };
        let dd = scene.dd;
        splash(ui, dd, me.champ, rect);
        let p = ui.painter().clone();
        let x = rect.left() + 20.0;
        let name = p.text(pos2(x, rect.top() + 14.0), Align2::LEFT_TOP, dd.champ_name(me.champ), bold(30.0), INK);
        let role = if game.mode == Mode::Rift { me.role.map_or("Normal", |r| r.label()) } else { game.mode.label() };
        let line = match game.stage {
            Stage::Select if game.locked_in && game.mode != Mode::Aram => format!("{role} · Locked in"),
            Stage::Select => format!("{role} · Champion select"),
            Stage::Live => format!("{role} · {}", clock(game.time)),
        };
        let sub = p.text(pos2(x, rect.top() + 56.0), Align2::LEFT_TOP, line, regular(14.0), MUTED);
        let mut sx = name.right().max(sub.right()) + 36.0;
        if game.stage == Stage::Live {
            let mins = (game.time / 60.0).max(1.0);
            for (value, label) in [
                (format!("{} / {} / {}", me.kills, me.deaths, me.assists), "KDA"),
                (format!("{:.1}", me.cs as f32 / mins), "CS per min"),
                (thousands(game.gold as u32), "Gold to spend"),
            ] {
                let a = p.text(pos2(sx, rect.top() + 24.0), Align2::LEFT_TOP, value, bold(20.0), INK);
                let b = p.text(pos2(sx, rect.top() + 52.0), Align2::LEFT_TOP, label, regular(12.0), MUTED);
                sx = a.right().max(b.right()) + 28.0;
            }
        }
        if let (Some(enemy), Some(key)) = (scene.versus, scene.overall()) {
            let at = pos2(sx + 16.0, rect.top() + 21.0);
            let icon = Rect::from_min_size(at, vec2(50.0, 50.0));
            if let Some(url) = dd.champ_icon(enemy) {
                picture(ui, &url, icon, 12, Color32::WHITE);
            }
            let tx = icon.right() + 12.0;
            let title = p.text(pos2(tx, at.y + 2.0), Align2::LEFT_TOP, format!("vs {}", dd.champ_name(enemy)), bold(18.0), INK);
            if let Some(c) = scene.s.build(key).and_then(|b| b.against(enemy)) {
                let v = Verdict::of(c.win_rate);
                p.circle_filled(pos2(tx + 4.0, at.y + 37.0), 4.5, v.color());
                let line = format!("{} · {} win rate, {} games", v.label(), percent(c.win_rate), thousands(c.play));
                p.text(pos2(tx + 15.0, at.y + 28.0), Align2::LEFT_TOP, line, regular(13.0), INK);
            } else {
                p.text(pos2(tx, title.bottom() + 2.0), Align2::LEFT_TOP, "No matchup data", regular(13.0), MUTED);
            }
        }
        if let Some(b) = scene.s.build(BuildKey::aram(me.champ)).filter(|b| game.mode == Mode::Aram && b.tier > 0) {
            let at = pos2(sx + 16.0, rect.top() + 24.0);
            let badge = tier_badge(&p, at + vec2(0.0, 3.0), b.tier);
            p.text(pos2(badge.right() + 10.0, at.y), Align2::LEFT_TOP, format!("{} win rate", percent(b.win_rate)), bold(18.0), INK);
            let line = format!("Number {} of all champions in ARAM, {} games", b.rank, thousands(b.play));
            p.text(pos2(at.x, rect.top() + 52.0), Align2::LEFT_TOP, line, regular(12.0), MUTED);
        }
        edit(ui, &mut self.editing);
        ui.add_space(6.0);
    }

    /// The lane-matchup hero drawn from the user's sketch: both champions with their stats and the matchup.
    fn hero_versus(&mut self, ui: &mut Ui, scene: Scene, game: &Game, me: &Player, enemy: &Player) {
        const H: f32 = 104.0;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), H), Sense::hover());
        ui.painter().rect_filled(rect, 18, SURFACE);
        let dd = scene.dd;
        let midy = rect.center().y;
        let live = game.stage == Stage::Live;
        let mins = (game.time / 60.0).max(1.0);
        let face = |ui: &mut Ui, cx: f32, p: &Player| {
            let c = pos2(cx, midy - 6.0);
            if let Some(url) = dd.champ_icon(p.champ) {
                picture(ui, &url, Rect::from_center_size(c, vec2(58.0, 58.0)), 29, Color32::WHITE);
            }
            ui.painter().circle_stroke(c, 31.0, egui::Stroke::new(2.5, accent()));
            if p.level > 0 {
                let b = pos2(c.x + 22.0, c.y + 22.0);
                ui.painter().circle_filled(b, 11.0, accent());
                ui.painter().text(b, Align2::CENTER_CENTER, p.level.to_string(), bold(11.0), on_accent());
            }
            ui.painter().text(pos2(cx, rect.bottom() - 11.0), Align2::CENTER_CENTER, dd.champ_name(p.champ), bold(13.0), INK);
        };
        face(ui, rect.left() + 50.0, me);
        face(ui, rect.right() - 50.0, enemy);
        let p = ui.painter().clone();
        let col = |cx: f32, value: String, label: &str| {
            p.text(pos2(cx, midy - 15.0), Align2::CENTER_CENTER, value, bold(19.0), INK);
            p.text(pos2(cx, midy + 8.0), Align2::CENTER_CENTER, label, regular(12.0), MUTED);
        };
        if live {
            col(rect.left() + 150.0, format!("{}/{}/{}", me.kills, me.deaths, me.assists), "KDA");
            col(rect.left() + 248.0, format!("{:.1}", me.cs as f32 / mins), "CS/min");
            col(rect.right() - 248.0, format!("{:.1}", enemy.cs as f32 / mins), "CS/min");
            col(rect.right() - 150.0, format!("{}/{}/{}", enemy.kills, enemy.deaths, enemy.assists), "KDA");
        }
        let cx = rect.center().x;
        match scene.overall().and_then(|k| scene.s.build(k)).and_then(|b| b.against(enemy.champ)) {
            Some(c) => {
                let v = Verdict::of(c.win_rate);
                p.text(pos2(cx, midy - 16.0), Align2::CENTER_CENTER, percent(c.win_rate), bold(26.0), INK);
                p.text(pos2(cx, midy + 11.0), Align2::CENTER_CENTER, format!("{} \u{00b7} lane matchup", v.label()), regular(12.0), v.color());
            }
            None => {
                p.text(pos2(cx, midy - 10.0), Align2::CENTER_CENTER, "Lane matchup", bold(16.0), INK);
                let note = if live { "No matchup data" } else { "Champion select" };
                p.text(pos2(cx, midy + 12.0), Align2::CENTER_CENTER, note, regular(12.0), MUTED);
            }
        }
        let button = Rect::from_min_size(rect.right_top() + vec2(-44.0, 10.0), vec2(30.0, 30.0));
        let r = ui.interact(button, ui.scope_id().with("customize"), Sense::click());
        ui.painter().rect_filled(button, 9, if r.hovered() || self.editing { GRID } else { RAISED });
        ui.painter().text(button.center(), Align2::CENTER_CENTER, icon::EDIT, icons(14.0), INK);
        if r.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Customize this tab").clicked() {
            self.editing = !self.editing;
        }
        ui.add_space(6.0);
    }

    fn tips_panel(&mut self, ui: &mut Ui, scene: Scene) {
        title(ui, "What matters now");
        let Some(game) = scene.game else { return };
        let opponent = game.lane_opponent(scene.s.opponent_pick);
        let path = self.shown_key(scene).and_then(|k| scene.s.build(k)).map(|b| b.full_path()).unwrap_or_default();
        let owned = scene.owned();
        let owns_boots = owned.iter().any(|i| scene.dd.is_boots(*i));
        let next = path.into_iter().find(|id| !(owned.contains(id) || (scene.dd.is_boots(*id) && owns_boots)));
        let list = tips(game, scene.dd, &scene.s.baseline, opponent, next);
        if list.is_empty() {
            let text = if game.stage == Stage::Select { "Tips start once the game begins." } else { "An even game so far." };
            ui.label(muted(text, 13.0));
        }
        for tip in list.iter().take(3) {
            let color = match tip.tone {
                Tone::Good => GOOD,
                Tone::Watch => WARNING,
                Tone::Bad => CRITICAL,
            };
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(vec2(10.0, 34.0), Sense::hover());
                let words = ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.add(egui::Label::new(strong(&tip.title, 14.0)).truncate());
                    ui.add(egui::Label::new(muted(tip.options, 13.0)).wrap());
                });
                let mark = Rect::from_min_max(pos2(dot.center().x - 2.0, dot.top()), pos2(dot.center().x + 2.0, words.response.rect.bottom()));
                ui.painter().rect_filled(mark, 2, color);
            });
        }
    }

    fn team(&mut self, ui: &mut Ui, scene: Scene, ally: bool) {
        let Some(game) = scene.game else { return };
        if game.mode == Mode::Arena {
            return lobby(ui, scene, game);
        }
        title_with(ui, if ally { "Your team" } else { "Enemy team" }, |ui| {
            if !ally {
                damage_mix(ui, scene.dd, game);
            }
        });
        let mut team: Vec<&Player> = game.players.iter().filter(|p| p.ally == ally && p.champ != 0).collect();
        team.sort_by_key(|p| p.role.map_or(9, |r| r as u8));
        if team.is_empty() {
            ui.label(muted("No picks revealed yet.", 13.0));
        }
        ui.spacing_mut().item_spacing.y = 4.0;
        for p in team {
            let lane = !ally && Some(p.champ) == scene.versus;
            if player_row(ui, scene, game, p, lane) && game.mode == Mode::Rift {
                self.engine.lock().opponent_pick = Some(p.champ);
            }
        }
    }

    fn build_panel(&mut self, ui: &mut Ui, scene: Scene) {
        let (dd, owned) = (scene.dd, scene.owned());
        // The mid-lane quest and other upgrades swap your boots for a different item id; any boots count as the boots slot.
        let owns_boots = owned.iter().any(|i| dd.is_boots(*i));
        let has = |id: u32| owned.contains(&id) || (dd.is_boots(id) && owns_boots);
        title_with(ui, "Build", |ui| {
            if scene.borrowed() {
                ui.label(muted("From Summoner's Rift", 12.0)).on_hover_text("OP.GG has no Arena builds");
            }
            if let Some(v) = scene.versus {
                let options = [(true, format!("Vs {}", dd.champ_name(v))), (false, "Overall".to_owned())];
                segmented(ui, &mut self.against_lane, &options);
            }
        });
        let Some(key) = self.shown_key(scene) else { return };
        let b = match scene.s.builds.get(&key) {
            Some(Load::Ready(b)) => b,
            Some(Load::Failed(e)) => {
                ui.label(text("This build didn't load.", 14.0)).on_hover_text(e);
                if ui.button("Try again").clicked() {
                    self.engine.retry_build(key);
                }
                return;
            }
            _ => return busy(ui, "Loading build"),
        };
        let path = b.full_path();
        ui.horizontal(|ui| {
            for (i, id) in path.iter().enumerate() {
                if i > 0 {
                    let (r, _) = ui.allocate_exact_size(vec2(2.0, 44.0), Sense::hover());
                    ui.painter().hline(r.x_range().expand(4.0), r.center().y, egui::Stroke::new(2.0, AXIS));
                }
                item_icon(ui, dd, *id, 44.0, has(*id));
            }
        });
        if let Some(next) = path.iter().find(|id| !has(**id)).and_then(|id| dd.item(*id)) {
            let label = if owned.is_empty() { "First item" } else { "Next" };
            ui.label(text(format!("{label}: {}, {} gold", next.name, thousands(next.gold)), 13.0));
        }
        let icons = |ui: &mut Ui, label: &str, ids: &[u32]| {
            ui.label(muted(label, 12.0));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ids.iter().for_each(|id| drop(item_icon(ui, dd, *id, 30.0, has(*id))));
            });
        };
        cols(ui, &[1.0, 1.0, 1.0], 12.0, |c| {
            icons(&mut c[0], "Start", b.starters.first().map_or(&[][..], |x| &x.ids));
            c[1].label(muted("Spells", 12.0));
            c[1].horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                b.spells.iter().take(1).flat_map(|x| &x.ids).for_each(|id| spell_icon(ui, dd, *id, 30.0));
            });
            let boots: Vec<u32> = b.boots.iter().take(3).flat_map(|x| x.ids.clone()).collect();
            icons(&mut c[2], "Boots", &boots);
        });
        ui.label(muted("Core items", 12.0));
        for set in b.cores.iter().take(3) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                set.ids.iter().for_each(|id| drop(item_icon(ui, dd, *id, 28.0, has(*id))));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(muted(format!("{} games", thousands(set.sample.play)), 12.0));
                    ui.label(strong(percent(set.sample.win_rate()), 14.0));
                });
            });
        }
        cols(ui, &[1.0, 1.0, 1.0], 12.0, |c| {
            for (ui, (label, options)) in c.iter_mut().zip([("4th item", &b.fourth), ("5th item", &b.fifth), ("6th item", &b.sixth)]) {
                ui.label(muted(label, 12.0));
                let solid: Vec<&ItemSet> = options.iter().filter(|s| s.sample.play >= MIN_ITEM_SAMPLE).take(2).collect();
                if solid.is_empty() {
                    ui.label(muted("Too few games", 12.0));
                }
                for set in solid {
                    ui.horizontal(|ui| {
                        set.ids.iter().for_each(|id| drop(item_icon(ui, dd, *id, 28.0, has(*id))));
                        ui.label(strong(percent(set.sample.win_rate()), 13.0))
                            .on_hover_text(format!("{} games", thousands(set.sample.play)));
                    });
                }
            }
        });
    }
    fn skills_panel(&mut self, ui: &mut Ui, scene: Scene) {
        let build = self.shown_key(scene).and_then(|k| scene.s.build(k));
        title_with(ui, "Skill order", |ui| {
            if scene.borrowed() {
                ui.label(muted("From Summoner's Rift", 12.0));
            }
            if let Some(b) = build.filter(|b| !b.skill_max.is_empty()) {
                ui.label(muted(format!("Max {}", b.skill_max.join(", then ")), 13.0));
            }
        });
        let Some(b) = build else { return busy(ui, "Loading skills") };
        if b.skill_order.is_empty() {
            ui.label(muted("No skill data for this matchup. Switch to Overall.", 13.0));
            return;
        }
        const H: f32 = 22.0;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0 * H), Sense::hover());
        let step = (rect.width() - 22.0) / b.skill_order.len() as f32;
        for (row, key) in ["Q", "W", "E", "R"].iter().enumerate() {
            let y = rect.top() + row as f32 * H;
            ui.painter().text(pos2(rect.left(), y + 9.5), Align2::LEFT_CENTER, *key, bold(13.0), INK);
            for (i, skill) in b.skill_order.iter().enumerate() {
                let cell = Rect::from_min_size(pos2(rect.left() + 22.0 + i as f32 * step, y), vec2(step - 3.0, H - 3.0));
                let on = skill == key;
                ui.painter().rect_filled(cell, 5, if on { accent() } else { RAISED });
                if on {
                    ui.painter().text(cell.center(), Align2::CENTER_CENTER, i + 1, bold(12.0), on_accent());
                }
            }
        }
    }

    fn runes_panel(&mut self, ui: &mut Ui, scene: Scene) {
        let dd = scene.dd;
        let Some(key) = self.shown_key(scene) else { return };
        let Some(build) = scene.s.build(key) else {
            title(ui, "Runes");
            if !matches!(scene.s.builds.get(&key), Some(Load::Failed(_))) {
                busy(ui, "Loading runes");
            }
            return;
        };
        if self.rune_choice.0 != Some(key) {
            self.rune_choice = (Some(key), 0);
        }
        let Some(page) = build.runes.get(self.rune_choice.1).or(build.runes.first()) else {
            title(ui, "Runes");
            ui.label(muted("No rune data for this matchup. Switch to Overall.", 13.0));
            return;
        };
        title_with(ui, "Runes", |ui| {
            if primary_button(ui, "Import runes").clicked() {
                self.engine.import(page.clone(), page_title(dd, key));
            }
        });
        if build.runes.len() > 1 {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (i, option) in build.runes.iter().take(4).enumerate() {
                    let (rect, r) = ui.allocate_exact_size(vec2(76.0, 34.0), Sense::click());
                    let on = self.rune_choice.1 == i;
                    ui.painter().rect_filled(rect, 9, if on { GRID } else { PAGE });
                    if on {
                        outline(ui, rect, 9, accent());
                    }
                    if let Some(k) = option.primary.first().and_then(|id| dd.rune(*id)) {
                        let icon = Rect::from_min_size(rect.min + vec2(5.0, 4.0), vec2(26.0, 26.0));
                        picture(ui, &k.icon, icon, 13, Color32::WHITE);
                    }
                    let wr = percent(option.sample.win_rate());
                    ui.painter().text(rect.left_center() + vec2(36.0, 0.0), Align2::LEFT_CENTER, wr, bold(12.0), INK);
                    if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        self.rune_choice.1 = i;
                    }
                }
            });
        }
        let row = |ui: &mut Ui, ids: &[u32], first: f32, rest: f32| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                ids.iter().enumerate().for_each(|(i, id)| rune_icon(ui, dd, *id, if i == 0 { first } else { rest }));
            });
        };
        let style = |id| dd.rune(id).map_or("", |r| r.name.as_str());
        cols(ui, &[1.5, 0.8], 10.0, |c| {
            c[0].label(muted(style(page.primary_style), 12.0));
            row(&mut c[0], &page.primary, 42.0, 32.0);
            c[1].label(muted(style(page.sub_style), 12.0));
            c[1].add_space(5.0);
            row(&mut c[1], &page.sub, 32.0, 32.0);
        });
        ui.horizontal(|ui| {
            page.shards.iter().for_each(|id| rune_icon(ui, dd, *id, 22.0));
            ui.label(muted(format!("{} win rate, {} games", percent(page.sample.win_rate()), thousands(page.sample.play)), 12.0));
        });
    }
}

/// Covers a panel with its name and controls, so arranging never changes the page height.
fn arrange_cover(ui: &mut Ui, panel: Panel, mode: Mode, rect: Rect) -> Option<Shift> {
    let mut out = None;
    ui.interact(rect, ui.scope_id().with(("cover", panel.label(mode))), Sense::click());
    ui.painter().rect_filled(rect, 18, PAGE.gamma_multiply(0.9));
    outline(ui, rect, 18, accent().gamma_multiply(0.5));
    let tall = rect.height() > 96.0;
    let top = rect.center().y - if tall { 44.0 } else { 27.0 };
    ui.painter().text(pos2(rect.center().x, top), Align2::CENTER_TOP, panel.label(mode), bold(15.0), INK);
    if tall {
        ui.painter().text(pos2(rect.center().x, top + 23.0), Align2::CENTER_TOP, panel.about(mode), regular(12.0), MUTED);
    }
    let bar = Rect::from_center_size(pos2(rect.center().x, top + if tall { 62.0 } else { 39.0 }), vec2(164.0, 28.0));
    let mut ui = ui.new_child(egui::UiBuilder::new().id_salt(("bar", panel.label(mode))).max_rect(bar));
    ui.spacing_mut().item_spacing.x = 6.0;
    ui.horizontal(|ui| {
        for (glyph, hint, shift) in [
            (icon::LEFT, "Move left", Shift::Left),
            (icon::RIGHT, "Move right", Shift::Right),
            (icon::UP, "Move up", Shift::Up),
            (icon::DOWN, "Move down", Shift::Down),
            (icon::HIDE, "Hide", Shift::Hide),
        ] {
            let (rect, r) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
            ui.painter().rect_filled(rect, 8, if r.hovered() { AXIS } else { RAISED });
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, icons(12.0), INK);
            if r.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(format!("{hint}: {}", panel.label(mode))).clicked() {
                out = Some(shift);
            }
        }
    });
    out
}

fn splash(ui: &Ui, dd: &DDragon, champ: u32, rect: Rect) {
    let Some(url) = dd.splash(champ) else { return };
    let art = rect.with_min_x(rect.left() + rect.width() * 0.66);
    let tall = (art.height() / art.width()) * (1215.0 / 717.0);
    let top = 0.12_f32.min(1.0 - tall).max(0.0);
    Image::from_uri(url)
        .show_loading_spinner(false)
        .uv(Rect::from_min_max(pos2(0.0, top), pos2(1.0, (top + tall).min(1.0))))
        .corner_radius(CornerRadius { ne: 18, se: 18, nw: 0, sw: 0 })
        .paint_at(ui, art);
    fade(ui, art.with_max_x(art.left() + art.width() * 0.6), SURFACE, Color32::TRANSPARENT);
}

fn damage_mix(ui: &mut Ui, dd: &DDragon, game: &Game) {
    let enemies = game.players.iter().filter(|p| !p.ally).filter_map(|p| dd.champ(p.champ));
    let (ad, ap) = enemies.fold((0, 0), |(ad, ap), c| if c.magic > c.attack { (ad, ap + 1) } else { (ad + 1, ap) });
    if ad + ap > 0 {
        ui.label(muted(format!("{ad} physical, {ap} magic"), 12.0)).on_hover_text("Main damage type of each champion");
    }
}

fn player_row(ui: &mut Ui, scene: Scene, game: &Game, p: &Player, lane: bool) -> bool {
    let sense = if p.ally || game.mode != Mode::Rift { Sense::hover() } else { Sense::click() };
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), sense);
    ui.painter().rect_filled(rect, 10, if lane { GRID } else if r.hovered() { RAISED } else { PAGE });
    if lane {
        outline(ui, rect, 10, accent());
    }
    let icon = Rect::from_min_size(rect.min + vec2(7.0, 7.0), vec2(40.0, 40.0));
    if let Some(url) = scene.dd.champ_icon(p.champ) {
        picture(ui, &url, icon, 9, if p.dead { Color32::from_gray(80) } else { Color32::WHITE });
    }
    let live = game.stage == Stage::Live;
    let clip = ui.painter().with_clip_rect(rect.with_max_x(rect.right() - if live { 78.0 } else { 8.0 }));
    let x = icon.right() + 10.0;
    let aram = game.mode == Mode::Aram;
    // ARAM rows have one line less, so both lines move towards the middle.
    let (name_y, line_y) = if aram { (8.0, 29.0) } else { (4.0, 20.0) };
    clip.text(pos2(x, rect.top() + name_y), Align2::LEFT_TOP, scene.dd.champ_name(p.champ), bold(14.0), INK);
    let role = p.role.map_or("", |r| r.label());
    let joined = |extra: &str| if role.is_empty() || extra.is_empty() { format!("{role}{extra}") } else { format!("{role} · {extra}") };
    let mut line = joined(if p.me { "You" } else { "" });

    let profile = p.riot_id().and_then(|id| scene.s.profiles.get(&id)).filter(|_| live && !p.me);
    let mut hover: Vec<String> = Vec::new();
    match profile {
        Some(Load::Ready(f)) => {
            let rank = match &f.tier {
                Some(t) if ["MASTER", "GRANDMASTER", "CHALLENGER"].contains(&t.as_str()) => format!("{} {} LP", title_case(t), f.lp),
                Some(t) => format!("{} {}", title_case(t), f.division),
                None => "Unranked".to_owned(),
            };
            line = joined(&rank);
            let second = match f.champs.iter().find(|c| c.champ == p.champ) {
                Some(c) => {
                    let recent: u32 = f.champs.iter().map(|c| c.play).sum();
                    let won = c.win * 100 / c.play.max(1);
                    if f.season {
                        format!("{} games on this champion this season, {won}% won", c.play)
                    } else {
                        format!("{} of last {recent} games on this champion, {won}% won", c.play)
                    }
                }
                None if f.season => "Champion isn't among their most played".to_owned(),
                None => "Hasn't played this champion recently".to_owned(),
            };
            let traits = scene.s.baseline.traits(&f.games.iter().collect::<Vec<_>>());
            if !aram {
                traits_line(&clip, pos2(x, rect.top() + 35.0), &traits, 2, 12.0);
            }
            for (list, word) in [(&traits.good, "Strong"), (&traits.bad, "Weak")] {
                hover.extend(list.iter().map(|t| format!("{word} {}: {}", t.skill.name(), t.explain())));
            }
            if hover.is_empty() && !aram {
                clip.text(pos2(x, rect.top() + 35.0), Align2::LEFT_TOP, &second, regular(12.0), MUTED);
            }
            hover.insert(0, second);
            if f.wins > 0 {
                hover.push(format!("{} ranked wins this season", f.wins));
            }
        }
        Some(Load::Pending) => line = joined("Looking up"),
        Some(Load::Failed(_)) => line = joined("Profile unavailable"),
        None => {}
    }
    let mut line_x = x;
    if let Some(b) = scene.s.build(BuildKey::aram(p.champ)).filter(|b| aram && b.tier > 0) {
        line_x = tier_badge(&clip, pos2(x, rect.top() + 28.0), b.tier).right() + 7.0;
        let rate = format!("{} win rate", percent(b.win_rate));
        line = if line.is_empty() { rate } else { format!("{rate} · {line}") };
    }
    clip.text(pos2(line_x, rect.top() + line_y), Align2::LEFT_TOP, line, regular(12.0), MUTED);
    if live {
        let edge = rect.right() - 10.0;
        let kda = format!("{}/{}/{}", p.kills, p.deaths, p.assists);
        ui.painter().text(pos2(edge, rect.top() + 9.0), Align2::RIGHT_TOP, kda, bold(14.0), INK);
        ui.painter().text(pos2(edge, rect.top() + 29.0), Align2::RIGHT_TOP, format!("{} CS", p.cs), regular(12.0), MUTED);
    }
    let clicked = r.clicked();
    let pickable = !p.ally && game.mode == Mode::Rift;
    let r = if pickable { r.on_hover_cursor(CursorIcon::PointingHand) } else { r };
    if pickable && !lane {
        hover.push("Click to set as your lane opponent".into());
    }
    if !hover.is_empty() {
        r.on_hover_ui(|ui| hover.iter().for_each(|h| drop(ui.label(text(h, 13.0)))));
    }
    clicked
}

/// Arena has up to 18 players in small teams that the game doesn't report, so they share one list.
fn lobby(ui: &mut Ui, scene: Scene, game: &Game) {
    title(ui, Panel::Enemies.label(Mode::Arena));
    let mut all: Vec<&Player> = game.players.iter().filter(|p| p.champ != 0).collect();
    all.sort_by_key(|p| (!p.me, std::cmp::Reverse(p.kills + p.assists), p.deaths));
    if all.is_empty() {
        ui.label(muted("No picks revealed yet.", 13.0));
    }
    ui.spacing_mut().item_spacing.y = 4.0;
    for pair in all.chunks(2) {
        cols(ui, &[1.0, 1.0], 6.0, |c| {
            for (ui, p) in c.iter_mut().zip(pair) {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
                ui.painter().rect_filled(rect, 10, if p.me { GRID } else { PAGE });
                if p.me {
                    outline(ui, rect, 10, accent());
                }
                let icon = Rect::from_min_size(rect.min + vec2(6.0, 6.0), vec2(34.0, 34.0));
                if let Some(url) = scene.dd.champ_icon(p.champ) {
                    picture(ui, &url, icon, 9, if p.dead { Color32::from_gray(80) } else { Color32::WHITE });
                }
                let clip = ui.painter().with_clip_rect(rect.shrink(4.0));
                clip.text(icon.right_top() + vec2(8.0, 0.0), Align2::LEFT_TOP, scene.dd.champ_name(p.champ), bold(13.0), INK);
                let line = match game.stage {
                    Stage::Live => format!("{} / {} / {}", p.kills, p.deaths, p.assists),
                    Stage::Select => if p.me { "You".into() } else { "Teammate".into() },
                };
                clip.text(icon.right_top() + vec2(8.0, 18.0), Align2::LEFT_TOP, line, regular(12.0), MUTED);
            }
        });
    }
}

/// Your saved games in one mode, or in all modes when that one has none yet.
fn own_games(s: &Shared, mode: Mode) -> (Vec<&MatchRow>, bool) {
    let solid = || s.matches.iter().filter(|m| m.duration >= 300);
    let here: Vec<&MatchRow> = solid().filter(|m| Mode::of_queue(m.queue) == mode).collect();
    if here.is_empty() { (solid().collect(), false) } else { (here, true) }
}

fn picks_panel(ui: &mut Ui, scene: Scene) {
    let mode = scene.game_mode();
    let Some(game) = scene.game.filter(|g| g.stage == Stage::Select) else {
        title(ui, Panel::Picks.label(mode));
        ui.label(muted("Shows up during champion select.", 13.0));
        return;
    };
    let (games, same_mode) = own_games(scene.s, mode);
    let record = by_champion(&games);
    let mine = |champ: u32| record.iter().find(|r| r.0 == champ).map(|r| Sum::of(&r.1));
    let yours = |champ: u32| mine(champ).map(|r| format!("You: {:.0}% won in {}", r.win * 100.0, plural(r.games)));
    if mode == Mode::Arena {
        title_with(ui, "Your best champions", |ui| {
            ui.label(muted(if same_mode { "In Arena" } else { "In all modes, no Arena games yet" }, 12.0));
        });
        let mut best: Vec<(u32, f32)> = record
            .iter()
            .map(|(c, g)| (*c, Sample { play: g.len() as u32, win: g.iter().filter(|m| m.win).count() as u32, pick: 0.0 }.score()))
            .collect();
        best.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (champ, _) in best.into_iter().take(6) {
            pick_row(ui, scene.dd, champ, None, yours(champ).unwrap_or_default(), "", false);
        }
        return;
    }
    title_with(ui, "Best picks", |ui| ui.label(muted("Best ARAM tier first", 12.0)));
    let team = game.players.iter().filter(|p| p.ally && p.champ != 0);
    let mut options: Vec<(u32, &str)> = team.map(|p| (p.champ, if p.me { "You have this" } else { "Teammate has this" })).collect();
    options.extend(game.pool.iter().map(|c| (*c, "Available")));
    if options.is_empty() {
        ui.label(muted("Waiting for your champions.", 13.0));
    }
    let build = |champ| scene.s.build(BuildKey::aram(champ)).filter(|b| b.tier > 0);
    options.sort_by_key(|o| build(o.0).map_or(u32::MAX, |b| b.rank));
    ui.spacing_mut().item_spacing.y = 4.0;
    for (champ, tag) in options.into_iter().take(10) {
        let held = game.me().is_some_and(|p| p.champ == champ);
        pick_row(ui, scene.dd, champ, build(champ), yours(champ).unwrap_or_default(), tag, held);
    }
}

fn pick_row(ui: &mut Ui, dd: &DDragon, champ: u32, build: Option<&std::sync::Arc<Build>>, yours: String, tag: &str, held: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
    ui.painter().rect_filled(rect, 10, if held { GRID } else { PAGE });
    if held {
        outline(ui, rect, 10, accent());
    }
    let icon = Rect::from_min_size(rect.min + vec2(6.0, 5.0), vec2(34.0, 34.0));
    if let Some(url) = dd.champ_icon(champ) {
        picture(ui, &url, icon, 9, Color32::WHITE);
    }
    let p = ui.painter();
    let x = icon.right() + 10.0;
    p.text(pos2(x, rect.top() + 5.0), Align2::LEFT_TOP, dd.champ_name(champ), bold(14.0), INK);
    let line = [tag, &yours].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
    p.text(pos2(x, rect.top() + 24.0), Align2::LEFT_TOP, line, regular(12.0), MUTED);
    if let Some(b) = build {
        p.text(rect.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, percent(b.win_rate), bold(14.0), INK);
        tier_badge(p, pos2(rect.right() - 96.0, rect.center().y - 9.0), b.tier);
    }
}

fn record_panel(ui: &mut Ui, scene: Scene) {
    let mode = scene.game_mode();
    title(ui, Panel::Record.label(mode));
    let all: Vec<&MatchRow> =
        scene.s.matches.iter().filter(|m| m.duration >= 300 && Mode::of_queue(m.queue) == mode).collect();
    let champ: Vec<&MatchRow> = all.iter().filter(|m| m.champ == scene.champ).copied().collect();
    let name = scene.dd.champ_name(scene.champ).to_owned();
    cols(ui, &[1.0, 1.0], 12.0, |c| {
        for (ui, (label, games)) in c.iter_mut().zip([(name, champ), (format!("All {}", mode.label()), all)]) {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(muted(label, 12.0));
            if games.is_empty() {
                ui.label(strong("No games yet", 14.0));
                continue;
            }
            let sum = Sum::of(&games);
            ui.label(strong(format!("{:.0}% won", sum.win * 100.0), 17.0));
            ui.label(muted(format!("{} · {:.2} KDA", plural(sum.games), sum.kda), 12.0));
            ui.label(muted(format!("{} damage per min", thousands(sum.damage as u32)), 12.0));
        }
    });
}

fn lane_panel(ui: &mut Ui, scene: Scene) {
    let Some(enemy) = scene.versus else {
        title(ui, "Lane advice");
        ui.label(muted("Shows up when your lane opponent is known.", 13.0));
        return;
    };
    title(ui, &format!("Playing against {}", scene.dd.champ_name(enemy)));
    let Some(b) = scene.lane().and_then(|k| scene.s.build(k)) else { return busy(ui, "Loading matchup") };
    match &b.tip {
        Some(tip) => ui.label(text(tip, 13.0)),
        None => ui.label(muted("No written tip for this matchup.", 13.0)),
    };
    let facts = [("Play style", &b.play_style), ("Stronger in lane", &b.lane_winner), ("Wins the 1v1", &b.solo_kill_winner)];
    cols(ui, &[1.0, 1.0, 1.0], 8.0, |c| {
        for (ui, (label, value)) in c.iter_mut().zip(facts) {
            if let Some(v) = value {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(muted(label, 12.0));
                let mut chars = v.chars();
                let shown = chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default();
                ui.label(strong(shown, 14.0));
            }
        }
    });
}

fn matchups_panel(ui: &mut Ui, scene: Scene) {
    let build = scene.overall().and_then(|k| scene.s.build(k));
    title_with(ui, "Lane matchups", |ui| {
        if let Some(b) = build.filter(|b| b.win_rate > 0.0) {
            ui.label(muted(format!("{:.0}% win rate overall", b.win_rate * 100.0), 12.0));
        }
    });
    let Some(b) = build else { return busy(ui, "Loading matchups") };
    let solid: Vec<&Counter> = b.counters.iter().filter(|c| c.play >= 100).collect();
    if solid.is_empty() {
        ui.label(muted("Not enough games to rank matchups.", 13.0));
        return;
    }
    let half = (solid.len() / 2).min(5);
    let hard: Vec<&Counter> = solid.iter().rev().take(half).copied().collect();
    let easy: Vec<&Counter> = solid.iter().take(half).copied().collect();
    cols(ui, &[1.0, 1.0], 16.0, |c| {
        for (ui, (label, list)) in c.iter_mut().zip([("Hardest", hard), ("Easiest", easy)]) {
            ui.label(muted(label, 12.0));
            ui.spacing_mut().interact_size.y = 26.0;
            for m in list {
                ui.horizontal(|ui| {
                    champ_icon(ui, scene.dd, m.champ, 26.0);
                    ui.label(strong(percent(m.win_rate), 13.0)).on_hover_text(format!("{} games", thousands(m.play)));
                    let room = ui.available_width();
                    if room > 40.0 {
                        diverging_bar(ui, m.win_rate, room);
                    }
                });
            }
        }
    });
}
