use crate::ddragon::DDragon;
use crate::engine::{Engine, Shared};
use crate::live::Scene;
use crate::match_view::MatchView;
use crate::model::*;
use crate::settings::{SettingsPage, TimeUnit};
use crate::stats::Queue;
use crate::store::Usage;
use crate::theme::*;
use crate::widgets::*;
use eframe::egui::{
    self, Align2, CentralPanel, Color32, CursorIcon, Frame, Id, Margin, Pos2, Rect, ScrollArea, Sense, Stroke, Ui, pos2,
    vec2,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Live,
    Rift,
    Aram,
    Mayhem,
    Arena,
    Overall,
    Matches,
    Champions,
    Lanes,
    Settings(SettingsPage),
}

type Entry = (Page, &'static str, &'static str);

const MENU: [(&str, &str, &[Entry]); 3] = [
    (
        "Explore",
        icon::EXPLORE,
        &[(Page::Rift, "Normal", icon::RIFT), (Page::Aram, "ARAM", icon::ARAM), (Page::Mayhem, "ARAM Mayhem", icon::ARENA)],
    ),
    (
        "Statistics",
        icon::STATS,
        &[
            (Page::Overall, "Overall", icon::OVERALL),
            (Page::Matches, "Matches", icon::MATCHES),
            (Page::Champions, "Champions", icon::CHAMPIONS),
            (Page::Lanes, "Lanes", icon::LANES),
        ],
    ),
    (
        "Settings",
        icon::SETTINGS,
        &[
            (Page::Settings(SettingsPage::General), "General", icon::GENERAL),
            (Page::Settings(SettingsPage::Sources), "Data sources", icon::SOURCES),
            (Page::Settings(SettingsPage::Storage), "Storage", icon::STORAGE),
        ],
    ),
];

impl Page {
    /// Pages stay narrower than a wide monitor so lines are short and nothing drifts apart.
    fn width(self) -> f32 {
        match self {
            Page::Live => 1440.0,
            Page::Rift | Page::Aram | Page::Mayhem => 1120.0,
            Page::Settings(_) => 720.0,
            _ => 1000.0,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum ChampSort {
    Games,
    WinRate,
    Kda,
    Cs,
    Damage,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Metric {
    WinRate,
    Kda,
    Gold,
    Damage,
    Vision,
    Rank,
}

pub struct App {
    pub(crate) engine: Arc<Engine>,
    pub(crate) page: Page,
    pub(crate) editing: bool,
    /// Which mode's panels are being arranged while no game runs.
    pub(crate) arrange: Mode,
    pub(crate) list_page: usize,
    pub(crate) open_champ: Option<u32>,
    pub(crate) open_lane: Option<Role>,
    pub(crate) against_lane: bool,
    pub(crate) rune_choice: (Option<BuildKey>, usize),
    explore: (u32, Role, Option<u32>),
    search: String,
    picking_enemy: bool,
    pub(crate) champ_sort: ChampSort,
    pub(crate) queue: Queue,
    pub(crate) span: usize,
    pub(crate) metric: Metric,
    pub(crate) review: Option<MatchView>,
    pub(crate) usage: Option<(Instant, Usage)>,
    pub(crate) clear_n: u32,
    pub(crate) clear_unit: TimeUnit,
    /// Draft value for the display-scale slider, applied only when the user confirms.
    pub(crate) dpi_draft: Option<f32>,
    shot: Option<Shot>,
}

/// Renders one page to a file and quits. Used to check the interface without showing a window.
#[derive(Clone)]
pub struct Shot {
    pub path: String,
    pub page: String,
    pub started: Instant,
    /// Scripted pointer: one step per second from second 5 on, so hovering and clicking can be tested unseen.
    pub pointer: Vec<(Pos2, Step)>,
    pub pressed: usize,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Step {
    Hover,
    Click,
    WheelDown,
}

/// "300,200,click;400,100,hover"
pub fn parse_pointer(s: &str) -> Vec<(Pos2, Step)> {
    let step = |s: &str| {
        let mut parts = s.split(',');
        let at = pos2(parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
        let step = match parts.next()? {
            "click" => Step::Click,
            "wheel" => Step::WheelDown,
            _ => Step::Hover,
        };
        Some((at, step))
    };
    s.split(';').filter_map(step).collect()
}

impl App {
    pub fn new(engine: Arc<Engine>, shot: Option<Shot>) -> Self {
        let wanted = shot.as_ref().map_or("live", |s| s.page.as_str());
        let page = match wanted {
            "normal" => Page::Rift,
            "aram" => Page::Aram,
            "mayhem" => Page::Mayhem,
            "arena" => Page::Arena,
            "overall" => Page::Overall,
            "matches" | "review" => Page::Matches,
            "champions" | "champion" => Page::Champions,
            "lanes" | "lane" => Page::Lanes,
            "general" => Page::Settings(SettingsPage::General),
            "sources" => Page::Settings(SettingsPage::Sources),
            "storage" => Page::Settings(SettingsPage::Storage),
            _ => Page::Live,
        };
        Self {
            engine,
            page,
            editing: wanted == "customize",
            arrange: Mode::Rift,
            list_page: 0,
            open_champ: None,
            open_lane: None,
            against_lane: true,
            rune_choice: (None, 0),
            explore: (103, Role::Mid, Some(238)),
            search: String::new(),
            picking_enemy: false,
            champ_sort: ChampSort::Games,
            queue: Queue::All,
            span: 50,
            metric: Metric::WinRate,
            review: None,
            usage: None,
            clear_n: 3,
            clear_unit: TimeUnit::Months,
            dpi_draft: None,
            shot,
        }
    }

    fn take_shot(&mut self, ui: &Ui, s: &Shared) {
        let Some(shot) = self.shot.clone() else { return };
        ui.ctx().request_repaint();
        if shot.page == "review"
            && self.review.is_none()
            && let Some(d) = s.details.iter().rev().filter(|d| d.rift).max_by_key(|d| d.duration)
        {
            self.review = Some(MatchView::new(d.id, d.by_puuid(&s.my_puuid).map_or(1, |p| p.id)));
        }
        if shot.page == "champion" {
            self.open_champ = crate::stats::best_champion(&s.matches);
        }
        if shot.page == "lane" {
            let mine = s.details.iter().filter_map(|d| d.by_puuid(&s.my_puuid)?.role);
            self.open_lane = mine.max_by_key(|r| s.details.iter().filter(|d| d.by_puuid(&s.my_puuid).and_then(|p| p.role) == Some(*r)).count());
        }
        if shot.started.elapsed() > Duration::from_secs(12) {
            self.shot = None;
            let ctx = ui.ctx().clone();
            ui.ctx().request_screenshot(move |img| {
                let [w, h] = img.resolution();
                let bytes = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                if let Some(img) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                    let _ = image::DynamicImage::ImageRgba8(img).to_rgb8().save(&shot.path);
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            });
        }
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        let Some(shot) = &mut self.shot else { return };
        let time = shot.started.elapsed().as_secs_f32() - 5.0;
        if time < 0.0 || shot.pointer.is_empty() {
            return;
        }
        let now = (time as usize).min(shot.pointer.len() - 1);
        let (pos, step) = shot.pointer[now];
        input.events.push(egui::Event::PointerMoved(pos));
        if time - now as f32 > 0.4 && shot.pressed == now {
            shot.pressed += 1;
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            match step {
                Step::Hover => {}
                Step::Click => input.events.extend([button(true), button(false)]),
                Step::WheelDown => input.events.push(egui::Event::MouseWheel {
                    source: egui::MouseWheelSource::Unknown,
                    unit: egui::MouseWheelUnit::Line,
                    delta: vec2(0.0, -1.0),
                    phase: egui::TouchPhase::Move,
                    modifiers: Default::default(),
                }),
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let s = self.engine.lock().clone();
        self.fit_window(ui.ctx(), &s);
        self.take_shot(ui, &s);
        egui::Panel::top("bar")
            .exact_size(48.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(BAR))
            .show(ui, |ui| self.top_bar(ui, &s));
        egui::Panel::left("menu")
            .exact_size(216.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(BAR))
            .show(ui, |ui| self.menu(ui, &s));
        CentralPanel::default().frame(Frame::new().fill(PAGE)).show(ui, |ui| {
            self.backdrop(ui, &s);
            let width = if self.review.is_some() && self.page == Page::Matches { 1480.0 } else { self.page.width() };
            ScrollArea::vertical().id_salt(self.page_name()).auto_shrink(false).show(ui, |ui| {
                ui.add_space(14.0);
                centered(ui, width, |ui| self.content(ui, &s));
                ui.add_space(12.0);
            });
        });
        notice(ui, &s);
    }
}

impl App {
    /// The pages are built for 1500x940. A smaller window scales them down to fit so nothing scrolls;
    /// a larger one is left at 100% (plus the display scale) so it never blows up. Physical pixels are used,
    /// which do not change with the zoom, so this settles in one step instead of oscillating.
    /// One fixed zoom from the settings. No automatic fitting, so pages never resize on their own.
    fn fit_window(&self, ctx: &egui::Context, s: &Shared) {
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let wanted = s.settings.dpi.clamp(0.4, 2.0);
        if (ctx.zoom_factor() - wanted).abs() > 0.005 {
            ctx.set_zoom_factor(wanted);
        }
    }

    /// Whose artwork fits the page: the champion on it, else the one you do best with.
    fn featured(&self, s: &Shared) -> Option<u32> {
        let best = || crate::stats::best_champion(&s.matches);
        match self.page {
            Page::Live => s.game.as_ref().and_then(|g| g.me()).map(|p| p.champ).filter(|c| *c != 0).or_else(best),
            Page::Rift | Page::Aram | Page::Mayhem => Some(self.explore.0),
            Page::Matches => {
                let shown = self.review.as_ref().and_then(|r| s.matches.iter().find(|m| m.id == r.id));
                shown.or(s.matches.last()).map(|m| m.champ)
            }
            Page::Champions => self.open_champ.or_else(best),
            _ => best(),
        }
    }

    fn backdrop(&self, ui: &Ui, s: &Shared) {
        if !s.settings.backdrop || !s.settings.performance.backdrop() {
            return;
        }
        let Some(url) = s.dd.as_ref().and_then(|dd| dd.splash(self.featured(s)?)) else { return };
        const ART: f32 = 1215.0 / 717.0;
        let area = ui.max_rect();
        let shape = area.width() / area.height();
        let (w, h) = if shape > ART { (1.0, ART / shape) } else { (shape / ART, 1.0) };
        let uv = Rect::from_min_size(pos2((1.0 - w) / 2.0, (1.0 - h) * 0.2), vec2(w, h));
        egui::Image::from_uri(url).show_loading_spinner(false).uv(uv).tint(Color32::from_gray(105)).paint_at(ui, area);
        fade_down(ui, area, PAGE.gamma_multiply(0.35), PAGE.gamma_multiply(0.88));
    }

    fn page_name(&self) -> &'static str {
        MENU.iter().flat_map(|m| m.2).find(|p| p.0 == self.page).map_or("Live game", |p| p.1)
    }

    fn content(&mut self, ui: &mut Ui, s: &Shared) {
        if let Page::Settings(page) = self.page {
            return self.settings(ui, s, page);
        }
        let Some(dd) = &s.dd else { return loading(ui, s) };
        match self.page {
            Page::Live => self.live(ui, s, dd),
            Page::Rift => self.explore_rift(ui, s, dd),
            Page::Aram => self.explore_aram(ui, s, dd),
            Page::Mayhem => self.explore_mayhem(ui, s, dd),
            _ => self.stats(ui, s, dd),
        }
    }

    fn top_bar(&mut self, ui: &mut Ui, _s: &Shared) {
        let bar = ui.max_rect();
        let p = ui.painter().clone();
        p.hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, GRID));
        let rs = p.text(bar.left_center() + vec2(22.0, 0.0), Align2::LEFT_CENTER, "RS", bold(17.0), accent());
        p.text(pos2(rs.right() + 5.0, bar.center().y), Align2::LEFT_CENTER, "DECK", bold(17.0), INK);
    }

    fn menu(&mut self, ui: &mut Ui, s: &Shared) {
        let area = ui.max_rect();
        ui.painter().vline(area.right() - 0.5, area.y_range(), Stroke::new(1.0, GRID));
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.add_space(16.0);

        let (rect, r) = ui.allocate_exact_size(vec2(area.width(), 42.0), Sense::click());
        let rect = rect.shrink2(vec2(12.0, 0.0));
        let on = self.page == Page::Live;
        let playing = s.game.is_some();
        ui.painter().rect_filled(rect, 12, if on { accent() } else if r.hovered() { RAISED } else { SURFACE });
        let ink = if on { on_accent() } else { INK };
        ui.painter().text(rect.left_center() + vec2(14.0, 0.0), Align2::LEFT_CENTER, icon::LIVE, icons(17.0), ink);
        ui.painter().text(rect.left_center() + vec2(42.0, 0.0), Align2::LEFT_CENTER, "Live game", bold(15.0), ink);
        if playing {
            ui.painter().circle_filled(rect.right_center() - vec2(18.0, 0.0), 4.0, if on { on_accent() } else { accent() });
        }
        if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.page = Page::Live;
        }

        for (heading, glyph, pages) in MENU {
            ui.add_space(20.0);
            let (rect, _) = ui.allocate_exact_size(vec2(area.width(), 26.0), Sense::hover());
            ui.painter().text(rect.left_center() + vec2(22.0, 0.0), Align2::LEFT_CENTER, glyph, icons(15.0), MUTED);
            ui.painter().text(rect.left_center() + vec2(46.0, 0.0), Align2::LEFT_CENTER, heading, bold(15.0), INK);
            for (page, label, glyph) in pages {
                let (rect, r) = ui.allocate_exact_size(vec2(area.width(), 32.0), Sense::click());
                let rect = rect.shrink2(vec2(12.0, 0.0));
                let on = self.page == *page;
                if on || r.hovered() {
                    ui.painter().rect_filled(rect, 10, if on { accent().gamma_multiply(0.14) } else { SURFACE });
                }
                let (font, ink) = if on { (bold(14.0), accent()) } else { (regular(14.0), MUTED) };
                ui.painter().text(rect.left_center() + vec2(24.0, 0.0), Align2::LEFT_CENTER, *glyph, icons(15.0), ink);
                ui.painter().text(rect.left_center() + vec2(50.0, 0.0), Align2::LEFT_CENTER, *label, font, ink);
                if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.page = *page;
                    self.review = None;
                    self.list_page = 0;
                    self.open_champ = None;
                    self.open_lane = None;
                }
            }
        }

        let demo_rect = Rect::from_min_size(area.left_bottom() + vec2(14.0, -58.0), vec2(area.width() - 24.0, 26.0));
        let dr = ui.interact(demo_rect, ui.scope_id().with("demo"), Sense::click());
        if dr.hovered() {
            ui.painter().rect_filled(demo_rect, 8, SURFACE);
        }
        let box_rect = Rect::from_min_size(demo_rect.min + vec2(4.0, 5.0), vec2(16.0, 16.0));
        ui.painter().rect_filled(box_rect, 4, if s.demo { accent() } else { RAISED });
        if s.demo {
            ui.painter().text(box_rect.center(), Align2::CENTER_CENTER, icon::CHECK, icons(11.0), on_accent());
        }
        let ink = if s.demo { INK } else { MUTED };
        ui.painter().text(box_rect.right_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, "Demo mode", regular(13.0), ink);
        if dr.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.engine.set_demo(!s.demo);
        }

        let (color, label) = match (s.demo, s.lcu.is_some()) {
            (true, _) => (WARNING, "Demo data"),
            (_, true) => (GOOD, "League client connected"),
            _ => (AXIS, "League client closed"),
        };
        let at = area.left_bottom() + vec2(26.0, -24.0);
        ui.painter().circle_filled(at, 4.0, color);
        ui.painter().text(at + vec2(12.0, 0.0), Align2::LEFT_CENTER, label, regular(12.0), MUTED);
    }

    fn champion_tile(&mut self, ui: &mut Ui, dd: &DDragon, enemy: bool, id: Option<u32>) {
        let active = self.picking_enemy == enemy;
        let (rect, r) = ui.allocate_exact_size(vec2(190.0, 54.0), Sense::click());
        ui.painter().rect_filled(rect, 14, if active { GRID } else { PAGE });
        if active {
            outline(ui, rect, 14, accent());
        }
        let icon = Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(38.0, 38.0));
        if let Some(url) = id.and_then(|i| dd.champ_icon(i)) {
            picture(ui, &url, icon, 10, Color32::WHITE);
        } else {
            ui.painter().rect_filled(icon, 10, RAISED);
        }
        let label = if enemy { "Lane opponent" } else { "Your champion" };
        ui.painter().text(icon.right_top() + vec2(12.0, 0.0), Align2::LEFT_TOP, label, regular(12.0), MUTED);
        let name = id.map_or("Any", |i| dd.champ_name(i));
        ui.painter().text(icon.right_top() + vec2(12.0, 16.0), Align2::LEFT_TOP, name, bold(16.0), INK);
        if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.picking_enemy = enemy;
        }
    }

    fn search_box(&mut self, ui: &mut Ui) {
        let search = egui::TextEdit::singleline(&mut self.search)
            .hint_text("Find a champion")
            .desired_width(150.0)
            .margin(Margin::symmetric(12, 8));
        ui.add(search);
    }

    /// Returns the champion that was clicked.
    fn champion_grid(&mut self, ui: &mut Ui, dd: &DDragon, meta: &[MetaEntry], chosen: [Option<u32>; 2], rows: usize) -> Option<u32> {
        let needle = self.search.to_lowercase();
        let shown: Vec<(u32, Option<&MetaEntry>)> = if needle.is_empty() && !meta.is_empty() {
            meta.iter().map(|m| (m.champ, Some(m))).collect()
        } else {
            let hits = dd.champs_sorted().into_iter().filter(|c| c.name.to_lowercase().contains(&needle));
            hits.map(|c| (c.key, None)).collect()
        };
        let mut picked = None;
        const SIZE: f32 = 51.0;
        const GAP: f32 = 6.0;
        let per_row = ((ui.available_width() + GAP) / (SIZE + GAP)) as usize;
        let full = rows as f32 * (SIZE + GAP);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), full), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_min_height(full);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(GAP, GAP);
                for (id, entry) in shown.into_iter().take(per_row * rows) {
                    let r = champ_icon(ui, dd, id, SIZE).interact(Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    if chosen.contains(&Some(id)) {
                        outline(ui, r.rect, 10, accent());
                    }
                    if r.clicked() {
                        picked = Some(id);
                    }
                    if let Some(m) = entry {
                        r.on_hover_text(format!("Tier {} · {} win rate · {} games", m.tier, percent(m.win_rate), thousands(m.play)));
                    }
                }
            });
        });
        if picked.is_some() {
            self.search.clear();
        }
        picked
    }

    fn explore_rift(&mut self, ui: &mut Ui, s: &Shared, dd: &DDragon) {
        let (champ, _role, versus) = self.explore;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                self.champion_tile(ui, dd, false, Some(champ));
                self.champion_tile(ui, dd, true, versus);
                ui.vertical(|ui| {
                    ui.add_space(2.0);
                    self.search_box(ui);
                    if versus.is_some() && ui.button("Clear enemy").on_hover_text("Remove the lane opponent").clicked() {
                        self.explore.2 = None;
                    }
                });
            });
            ui.add_space(6.0);
            role_chips(ui, &mut self.explore.1);
            ui.add_space(6.0);
            let meta = s.meta.get(&self.explore.1).map_or(&[][..], |m| m);
            if let Some(id) = self.champion_grid(ui, dd, meta, [Some(champ), versus], 3) {
                if self.picking_enemy {
                    self.explore.2 = Some(id);
                } else {
                    self.explore.0 = id;
                    self.picking_enemy = true;
                }
            }
        });
        let (champ, role, versus) = self.explore;
        let versus = versus.filter(|v| *v != champ);
        let scene = Scene { s, dd, game: None, mode: Mode::Rift, champ, role: Some(role), versus };
        self.panels(ui, scene, &[Panel::Build, Panel::Skills], &[Panel::Runes, Panel::Lane, Panel::Matchups]);
    }

    fn explore_aram(&mut self, ui: &mut Ui, s: &Shared, dd: &DDragon) {
        self.picking_enemy = false;
        let champ = self.explore.0;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                self.champion_tile(ui, dd, false, Some(champ));
                self.search_box(ui);
                if let Some(b) = s.build(BuildKey::aram(champ)).filter(|b| b.tier > 0) {
                    let (rect, _) = ui.allocate_exact_size(vec2(26.0, 18.0), Sense::hover());
                    tier_badge(ui.painter(), rect.min, b.tier);
                    ui.label(strong(format!("{} win rate", percent(b.win_rate)), 15.0));
                    ui.label(muted(format!("{} games, number {} of all champions", thousands(b.play), b.rank), 13.0));
                }
            });
            ui.add_space(4.0);
            if let Some(id) = self.champion_grid(ui, dd, &[], [Some(champ), None], 7) {
                self.explore.0 = id;
            }
        });
        let scene = Scene { s, dd, game: None, mode: Mode::Aram, champ: self.explore.0, role: Some(Role::Mid), versus: None };
        self.panels(ui, scene, &[Panel::Build], &[Panel::Runes, Panel::Skills]);
    }

    fn explore_mayhem(&mut self, ui: &mut Ui, s: &Shared, dd: &DDragon) {
        self.picking_enemy = false;
        let champ = self.explore.0;
        self.engine.ensure_augments(champ);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                self.champion_tile(ui, dd, false, Some(champ));
                self.search_box(ui);
                if let Some(b) = s.build(BuildKey::aram(champ)).filter(|b| b.tier > 0) {
                    let (rect, _) = ui.allocate_exact_size(vec2(26.0, 18.0), Sense::hover());
                    tier_badge(ui.painter(), rect.min, b.tier);
                    ui.label(strong(format!("{} win rate", percent(b.win_rate)), 15.0));
                    ui.label(muted("ARAM Mayhem: champion build plus the best augments.", 13.0));
                }
            });
            ui.add_space(6.0);
            if let Some(id) = self.champion_grid(ui, dd, &[], [Some(champ), None], 5) {
                self.explore.0 = id;
            }
        });
        let scene = Scene { s, dd, game: None, mode: Mode::Aram, champ, role: Some(Role::Mid), versus: None };
        cols(ui, &[1.15, 1.0], 12.0, |c| {
            card(&mut c[0], |ui| self.panel(ui, Panel::Build, scene));
            card(&mut c[0], |ui| self.panel(ui, Panel::Skills, scene));
            card(&mut c[1], |ui| augments_card(ui, s, champ));
        });
    }

    fn panels(&mut self, ui: &mut Ui, scene: Scene, left: &[Panel], right: &[Panel]) {
        cols(ui, &[1.2, 1.0], 12.0, |c| {
            for (ui, panels) in c.iter_mut().zip([left, right]) {
                for panel in panels {
                    card(ui, |ui| self.panel(ui, *panel, scene));
                }
            }
        });
    }
}

/// The five lanes as checkbox-style chips, so you can set up any (even off-meta) role for your champion.
/// The augment tier list for a champion in ARAM Mayhem, ranked best first.
fn augments_card(ui: &mut Ui, s: &Shared, champ: u32) {
    title(ui, "Augments");
    match s.augments.get(&champ) {
        Some(Load::Ready(list)) if !list.is_empty() => {
            ui.label(muted("Ranked best first \u{00b7} silver / gold / prismatic by rarity.", 12.0));
            ui.add_space(3.0);
            ui.spacing_mut().item_spacing.y = 4.0;
            let n = list.len();
            for (i, a) in list.iter().enumerate().take(16) {
                augment_row(ui, a, augment_grade(i, n));
            }
        }
        Some(Load::Ready(_)) => {
            ui.label(muted("No augment data for this champion.", 13.0));
        }
        Some(Load::Failed(e)) => {
            ui.label(text("Augments didn't load.", 13.0)).on_hover_text(e);
        }
        _ => busy(ui, "Loading augments"),
    }
}

fn augment_grade(i: usize, n: usize) -> &'static str {
    let p = (i as f32 + 0.5) / n.max(1) as f32;
    if p < 0.12 { "S" } else if p < 0.30 { "A" } else if p < 0.55 { "B" } else if p < 0.80 { "C" } else { "D" }
}

fn augment_row(ui: &mut Ui, a: &Augment, grade: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
    ui.painter().rect_filled(rect, 9, PAGE);
    let p = ui.painter();
    let badge = Rect::from_min_size(rect.min + vec2(9.0, 9.0), vec2(26.0, 20.0));
    let (fill, ink) = match grade {
        "S" => (accent(), on_accent()),
        "A" => (GOOD, INK),
        "B" => (WARNING, INK),
        _ => (AXIS, INK),
    };
    p.rect_filled(badge, 6, fill);
    p.text(badge.center(), Align2::CENTER_CENTER, grade, bold(13.0), ink);
    let rarity = match a.rarity {
        4 => accent(),
        5 => Color32::from_rgb(0x9a, 0x6f, 0xff),
        _ => MUTED,
    };
    p.circle_filled(pos2(badge.right() + 13.0, rect.center().y), 4.0, rarity);
    p.text(pos2(badge.right() + 26.0, rect.center().y), Align2::LEFT_CENTER, &a.name, bold(14.0), INK);
    let rarity_name = match a.rarity {
        3 => "Silver",
        4 => "Gold",
        5 => "Prismatic",
        _ => "",
    };
    p.text(pos2(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, rarity_name, regular(12.0), MUTED);
}

fn role_chips(ui: &mut Ui, role: &mut Role) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for r in Role::ALL {
            let (rect, resp) = ui.allocate_exact_size(vec2(100.0, 40.0), Sense::click());
            let on = *role == r;
            ui.painter().rect_filled(rect, 10, if on { accent().gamma_multiply(0.18) } else if resp.hovered() { RAISED } else { PAGE });
            if on {
                outline(ui, rect, 10, accent());
            }
            let icon = Rect::from_min_size(rect.min + vec2(12.0, 10.0), vec2(20.0, 20.0));
            lane_icon(ui.painter(), icon, r, if on { accent() } else { MUTED });
            let (font, ink) = if on { (bold(13.0), INK) } else { (regular(13.0), MUTED) };
            ui.painter().text(icon.right_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, r.label(), font, ink);
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                *role = r;
            }
        }
    });
}

fn loading(ui: &mut Ui, s: &Shared) {
    ui.add_space(ui.ctx().content_rect().height() * 0.35);
    ui.vertical_centered(|ui| match &s.data_error {
        Some(e) => {
            ui.label(strong("Can't reach the game data server", 26.0));
            ui.label(muted("Check your connection. RSDeck tries again every 15 seconds.", 15.0));
            ui.label(muted(e, 12.0));
        }
        None => {
            ui.spinner();
            ui.label(muted("Loading champions and items", 15.0));
        }
    });
}

fn notice(ui: &Ui, s: &Shared) {
    let Some(n) = s.notice.as_ref().filter(|n| n.at.elapsed() < Duration::from_secs(6)) else { return };
    ui.ctx().request_repaint_after(Duration::from_millis(500));
    egui::Area::new(Id::unique("notice")).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -26.0)).show(ui.ctx(), |ui| {
        Frame::new().fill(RAISED).stroke(Stroke::new(1.0, AXIS)).corner_radius(14).inner_margin(Margin::symmetric(18, 12)).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 5.0, if n.ok { GOOD } else { CRITICAL });
                ui.label(strong(&n.text, 14.0));
            });
        });
    });
}
