use crate::ddragon::DDragon;
use crate::insight::Traits;
use crate::model::Role;
use crate::theme::*;
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, Frame, Image, Layout, Mesh, Pos2, Rect, Response, RichText,
    Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2,
};

pub fn cols(ui: &mut Ui, weights: &[f32], gap: f32, add: impl FnOnce(&mut [Ui])) {
    let area = ui.available_rect_before_wrap();
    let usable = area.width() - gap * (weights.len() - 1) as f32;
    let total: f32 = weights.iter().sum();
    let mut x = area.left();
    let mut children: Vec<Ui> = weights
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let width = usable * w / total;
            let rect = Rect::from_min_size(pos2(x, area.top()), vec2(width, area.height().max(10.0)));
            x += width + gap;
            ui.new_child(UiBuilder::new().id_salt(("col", i)).max_rect(rect).layout(Layout::top_down(Align::Min)))
        })
        .collect();
    add(&mut children);
    let bottom = children.iter().map(|c| c.min_rect().bottom()).fold(area.top(), f32::max);
    ui.allocate_rect(Rect::from_min_max(area.min, pos2(area.right(), bottom)), Sense::hover());
}

/// Columns of cards. Takes back the last card's spacing so rows sit as far apart as columns.
pub fn card_cols(ui: &mut Ui, weights: &[f32], add: impl FnOnce(&mut [Ui])) {
    cols(ui, weights, 12.0, add);
    ui.add_space(-ui.spacing().item_spacing.y);
}

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    card_h(ui, 0.0, add)
}

/// A card at least this tall inside, so neighbours line up.
pub fn card_h<R>(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let frame = Frame::new().fill(glass()).stroke(Stroke::new(1.0, GRID)).corner_radius(18).inner_margin(15);
    let out = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(height);
        add(ui)
    });
    ui.add_space(6.0);
    out.inner
}

/// Cards let a hint of the artwork behind them through.
pub fn glass() -> Color32 {
    SURFACE.gamma_multiply(0.93)
}

pub fn tile(ui: &mut Ui, label: &str, value: &str, note: &str) {
    card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.label(muted(label, 13.0));
        ui.label(strong(value, 25.0));
        ui.label(muted(note, 12.0));
    });
}

pub fn heading(ui: &mut Ui, s: &str) {
    ui.vertical_centered(|ui| ui.label(strong(s, 24.0)));
    ui.add_space(4.0);
}

/// Keeps content at a readable width in the middle of a wide window. Returns where the content ends.
pub fn centered(ui: &mut Ui, max: f32, add: impl FnOnce(&mut Ui)) -> f32 {
    let area = ui.available_rect_before_wrap();
    let width = (area.width() - 40.0).min(max);
    let left = area.left() + ((area.width() - width) / 2.0).floor();
    let rect = Rect::from_min_size(pos2(left, area.top()), vec2(width, (area.height() - 14.0).max(10.0)));
    let mut child = ui.new_child(UiBuilder::new().id_salt("centered").max_rect(rect).layout(Layout::top_down(Align::Min)));
    add(&mut child);
    let bottom = child.min_rect().bottom();
    // Claim the used space so an enclosing scroll area knows how tall the page is.
    ui.allocate_rect(Rect::from_min_max(area.min, pos2(area.right(), bottom)), Sense::hover());
    bottom
}

/// Page buttons for lists that don't fit. The mouse wheel works anywhere over `area`. Returns true after a change.
pub fn pager(ui: &mut Ui, area: Rect, page: &mut usize, per: usize, total: usize) -> bool {
    let last = total.div_ceil(per.max(1)).max(1) - 1;
    let before = *page;
    *page = before.min(last);
    if last == 0 {
        return before != *page;
    }
    let (rect, group) = ui.allocate_exact_size(vec2(170.0, 28.0), Sense::hover());
    let first = *page * per + 1;
    let label = format!("{first}–{} of {total}", (first + per - 1).min(total));
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, regular(13.0), MUTED);
    let wheel = if ui.rect_contains_pointer(area) {
        ui.input(|i| {
            let turn = |e: &egui::Event| if let egui::Event::MouseWheel { delta, .. } = e { delta.y } else { 0.0 };
            i.events.iter().map(turn).sum::<f32>()
        })
    } else {
        0.0
    };
    for (x, glyph, can, forward) in
        [(rect.left() + 14.0, icon::LEFT, *page > 0, false), (rect.right() - 14.0, icon::RIGHT, *page < last, true)]
    {
        let button = Rect::from_center_size(pos2(x, rect.center().y), vec2(28.0, 28.0));
        let r = ui.interact(button, group.id.with(forward), if can { Sense::click() } else { Sense::hover() });
        ui.painter().rect_filled(button, 9, if can && r.hovered() { AXIS } else { RAISED });
        ui.painter().text(button.center(), Align2::CENTER_CENTER, glyph, icons(11.0), if can { INK } else { AXIS });
        let turned = if forward { wheel < 0.0 } else { wheel > 0.0 };
        if can && (r.clicked() || turned) {
            *page = if forward { *page + 1 } else { *page - 1 };
            break;
        }
    }
    before != *page
}

/// "T1" to "T5". Tier 1 stands out, the rest stay quiet.
pub fn tier_badge(p: &egui::Painter, at: Pos2, tier: u32) -> Rect {
    let rect = Rect::from_min_size(at, vec2(26.0, 18.0));
    let (fill, ink) = if tier == 1 { (accent(), on_accent()) } else { (AXIS, INK) };
    p.rect_filled(rect, 6, fill);
    p.text(rect.center(), Align2::CENTER_CENTER, format!("T{tier}"), bold(12.0), ink);
    rect
}

/// Simple line drawings of the five positions.
pub fn lane_icon(p: &egui::Painter, rect: Rect, role: Role, color: Color32) {
    let at = |x: f32, y: f32| rect.min + vec2(x * rect.width(), y * rect.height());
    let bold = Stroke::new(rect.width() * 0.16, color);
    let thin = Stroke::new(rect.width() * 0.09, color.gamma_multiply(0.45));
    let dot = |x: f32, y: f32| {
        p.rect_filled(Rect::from_center_size(at(x, y), rect.size() * 0.26), 2, color.gamma_multiply(0.45));
    };
    match role {
        Role::Top => {
            p.line(vec![at(0.1, 0.85), at(0.1, 0.1), at(0.85, 0.1)], bold);
            p.line(vec![at(0.92, 0.35), at(0.92, 0.92), at(0.35, 0.92)], thin);
            dot(0.5, 0.5);
        }
        Role::Adc => {
            p.line(vec![at(0.9, 0.15), at(0.9, 0.9), at(0.15, 0.9)], bold);
            p.line(vec![at(0.08, 0.65), at(0.08, 0.08), at(0.65, 0.08)], thin);
            dot(0.5, 0.5);
        }
        Role::Mid => {
            p.line_segment([at(0.1, 0.9), at(0.9, 0.1)], Stroke::new(rect.width() * 0.22, color));
            p.line(vec![at(0.08, 0.6), at(0.08, 0.08), at(0.6, 0.08)], thin);
            p.line(vec![at(0.92, 0.4), at(0.92, 0.92), at(0.4, 0.92)], thin);
        }
        Role::Jungle => {
            p.line(vec![at(0.5, 0.98), at(0.48, 0.55), at(0.62, 0.02)], bold);
            p.line(vec![at(0.44, 0.85), at(0.30, 0.5), at(0.08, 0.28)], bold);
            p.line(vec![at(0.58, 0.85), at(0.70, 0.55), at(0.94, 0.36)], bold);
        }
        Role::Support => {
            let shield = vec![at(0.5, 0.04), at(0.9, 0.2), at(0.84, 0.64), at(0.5, 0.97), at(0.16, 0.64), at(0.1, 0.2)];
            p.add(Shape::closed_line(shield, Stroke::new(rect.width() * 0.12, color)));
            p.line_segment([at(0.5, 0.3), at(0.5, 0.7)], bold);
            p.line_segment([at(0.3, 0.5), at(0.7, 0.5)], bold);
        }
    }
}

/// "+ farming, vision   - damage": the signs carry the meaning, color only helps.
pub fn traits_line(p: &egui::Painter, at: Pos2, traits: &Traits, max: usize, size: f32) {
    let mut x = at.x;
    for (sign, list, color, ink) in [("+", &traits.good, accent(), INK), ("\u{2212}", &traits.bad, FOE, MUTED)] {
        if list.is_empty() {
            continue;
        }
        // Whole names only: one that would be cut off is left to the hover text.
        let mut fits = None;
        for n in 1..=list.len().min(max) {
            let names = list[..n].iter().map(|t| t.skill.name()).collect::<Vec<_>>().join(", ");
            let laid = p.layout_no_wrap(names, regular(size), ink);
            if x + 14.0 + laid.size().x <= p.clip_rect().right() {
                fits = Some(laid);
            }
        }
        let Some(names) = fits else { continue };
        p.text(pos2(x, at.y), Align2::LEFT_TOP, sign, bold(size), color);
        let width = names.size().x;
        p.galley(pos2(x + 14.0, at.y), names, ink);
        x += width + 28.0;
    }
}

pub fn text(s: impl Into<String>, size: f32) -> RichText {
    RichText::new(s).font(regular(size)).color(INK)
}

pub fn strong(s: impl Into<String>, size: f32) -> RichText {
    RichText::new(s).font(bold(size)).color(INK)
}

pub fn muted(s: impl Into<String>, size: f32) -> RichText {
    RichText::new(s).font(regular(size)).color(MUTED)
}

pub fn title(ui: &mut Ui, s: &str) {
    ui.label(strong(s, 16.0));
}

pub fn title_with<R>(ui: &mut Ui, s: &str, right: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        title(ui, s);
        ui.with_layout(Layout::right_to_left(Align::Center), right).inner
    })
    .inner
}

pub fn picture(ui: &Ui, url: &str, rect: Rect, radius: u8, tint: Color32) {
    Image::from_uri(url.to_owned()).show_loading_spinner(false).corner_radius(radius).tint(tint).paint_at(ui, rect);
}

fn icon_slot(ui: &mut Ui, url: Option<String>, size: f32, radius: u8, dim: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    ui.painter().rect_filled(rect, radius, RAISED);
    if let Some(url) = url {
        picture(ui, &url, rect, radius, if dim { Color32::from_gray(90) } else { Color32::WHITE });
    }
    response
}

pub fn champ_icon(ui: &mut Ui, dd: &DDragon, champ: u32, size: f32) -> Response {
    let r = icon_slot(ui, dd.champ_icon(champ), size, (size / 4.0) as u8, false);
    if champ == 0 { r } else { r.on_hover_text(dd.champ_name(champ)) }
}

pub fn item_icon(ui: &mut Ui, dd: &DDragon, id: u32, size: f32, owned: bool) -> Response {
    let r = icon_slot(ui, Some(dd.item_icon(id)), size, 8, owned);
    if owned {
        ui.painter().text(r.rect.center(), Align2::CENTER_CENTER, icon::CHECK, icons(size * 0.45), accent());
    }
    r.on_hover_ui(|ui| {
        if let Some(item) = dd.item(id) {
            ui.label(strong(&item.name, 14.0));
            ui.label(muted(format!("{} gold", thousands(item.gold)), 12.0));
            if !item.summary.is_empty() {
                ui.label(text(&item.summary, 13.0));
            }
        }
    })
}

pub fn spell_icon(ui: &mut Ui, dd: &DDragon, id: u32, size: f32) {
    icon_slot(ui, dd.spell_icon(id), size, 8, false).on_hover_text(dd.spell_name(id));
}

pub fn rune_icon(ui: &mut Ui, dd: &DDragon, id: u32, size: f32) {
    let rune = dd.rune(id);
    let r = icon_slot(ui, rune.map(|r| r.icon.clone()), size, (size / 2.0) as u8, false);
    if let Some(rune) = rune {
        r.on_hover_text(&rune.name);
    }
}

pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, String)]) {
    let galleys: Vec<_> = options
        .iter()
        .map(|(option, label)| {
            let color = if *value == *option { INK } else { MUTED };
            ui.painter().layout_no_wrap(label.clone(), bold(13.0), color)
        })
        .collect();
    let width: f32 = galleys.iter().map(|g| g.size().x + 22.0).sum();
    let (rect, group) = ui.allocate_exact_size(vec2(width + 6.0, 34.0), Sense::hover());
    ui.painter().rect_filled(rect, 10, PAGE);
    let mut x = rect.left() + 3.0;
    let mut chosen = None;
    for (i, (galley, (option, _))) in galleys.into_iter().zip(options).enumerate() {
        let cell = Rect::from_min_size(pos2(x, rect.top() + 3.0), vec2(galley.size().x + 22.0, 28.0));
        x = cell.right();
        let r = ui.interact(cell, group.id.with(i), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let on = *value == *option;
        if on || r.hovered() {
            ui.painter().rect_filled(cell, 8, if on { GRID } else { RAISED });
        }
        ui.painter().galley(cell.center() - galley.size() / 2.0, galley, INK);
        if r.clicked() {
            chosen = Some(*option);
        }
    }
    if let Some(option) = chosen {
        *value = option;
    }
}

pub fn primary_button(ui: &mut Ui, label: &str) -> Response {
    let button = egui::Button::new(RichText::new(label).font(bold(14.0)).color(on_accent())).fill(accent()).corner_radius(10);
    ui.add(button).on_hover_cursor(CursorIcon::PointingHand)
}

pub fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut r) = ui.allocate_exact_size(vec2(44.0, 24.0), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(r.id, *on);
    let fill = if *on { accent() } else { AXIS };
    ui.painter().rect_filled(rect, 12, fill);
    let x = egui::lerp(rect.left() + 12.0..=rect.right() - 12.0, t);
    ui.painter().circle_filled(pos2(x, rect.center().y), 8.5, if *on { on_accent() } else { INK });
    r.on_hover_cursor(CursorIcon::PointingHand)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Verdict {
    Easy,
    Even,
    Hard,
}

impl Verdict {
    pub fn of(win_rate: f32) -> Self {
        match win_rate {
            w if w >= 0.515 => Verdict::Easy,
            w if w <= 0.485 => Verdict::Hard,
            _ => Verdict::Even,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Verdict::Easy => "Easy lane",
            Verdict::Even => "Even lane",
            Verdict::Hard => "Hard lane",
        }
    }

    pub fn color(self) -> Color32 {
        match self {
            Verdict::Easy => GOOD,
            Verdict::Even => WARNING,
            Verdict::Hard => CRITICAL,
        }
    }
}

/// A bar that grows left or right from the 50% line, so losing matchups read at a glance.
pub fn diverging_bar(ui: &mut Ui, win_rate: f32, width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 18.0), Sense::hover());
    let mid = rect.center();
    let len = ((win_rate - 0.5) / 0.08).clamp(-1.0, 1.0) * (width / 2.0 - 2.0);
    let p = ui.painter();
    let bar = Rect::from_two_pos(pos2(mid.x, mid.y - 4.0), pos2(mid.x + len, mid.y + 4.0));
    let (color, radius) = if len >= 0.0 {
        (accent(), CornerRadius { ne: 4, se: 4, ..CornerRadius::ZERO })
    } else {
        (FOE, CornerRadius { nw: 4, sw: 4, ..CornerRadius::ZERO })
    };
    p.rect_filled(bar, radius, color);
    p.vline(mid.x, rect.y_range(), Stroke::new(1.0, AXIS));
}

pub fn fade(ui: &Ui, rect: Rect, from: Color32, to: Color32) {
    let mut mesh = Mesh::default();
    for (pos, color) in [
        (rect.left_top(), from),
        (rect.right_top(), to),
        (rect.right_bottom(), to),
        (rect.left_bottom(), from),
    ] {
        mesh.colored_vertex(pos, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(Shape::mesh(mesh));
}

pub fn fade_down(ui: &Ui, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = Mesh::default();
    for (pos, color) in
        [(rect.left_top(), top), (rect.right_top(), top), (rect.right_bottom(), bottom), (rect.left_bottom(), bottom)]
    {
        mesh.colored_vertex(pos, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(Shape::mesh(mesh));
}

pub fn busy(ui: &mut Ui, label: &str) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(muted(label, 13.0));
    });
}

pub fn clock(seconds: f32) -> String {
    format!("{}:{:02}", seconds as u32 / 60, seconds as u32 % 60)
}

pub struct Track<'a> {
    pub name: &'a str,
    pub color: Color32,
    pub picked: bool,
    pub values: &'a [f32],
}

/// Ten lines stay readable because color means team and only the picked player is drawn at full strength.
pub fn team_chart(ui: &mut Ui, id: &str, times: &[f32], tracks: &[Track], height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let (Some(end), true) = (times.last().filter(|t| **t > 0.0), times.len() > 1) else { return };
    let top = tracks.iter().flat_map(|t| t.values).fold(1.0_f32, |a, b| a.max(*b));
    let step = nice_step(top / 4.0);
    let top = (top / step).ceil() * step;
    let plot = Rect::from_min_max(rect.min + vec2(48.0, 6.0), rect.max - vec2(12.0, 22.0));
    let at = |t: f32, v: f32| {
        pos2(egui::remap(t, 0.0..=*end, plot.left()..=plot.right()), egui::remap(v, 0.0..=top, plot.bottom()..=plot.top()))
    };
    let p = ui.painter().clone();
    for i in 0..=(top / step).round() as usize {
        let v = step * i as f32;
        let y = at(0.0, v).y;
        p.hline(plot.x_range(), y, Stroke::new(1.0, GRID));
        p.text(pos2(plot.left() - 8.0, y), Align2::RIGHT_CENTER, thousands(v as u32), regular(12.0), MUTED);
    }
    let every = if *end > 1500.0 { 600 } else { 300 };
    for t in (0..=*end as u32).step_by(every) {
        p.text(pos2(at(t as f32, 0.0).x, plot.bottom() + 6.0), Align2::CENTER_TOP, clock(t as f32), regular(12.0), MUTED);
    }
    for picked in [false, true] {
        for t in tracks.iter().filter(|t| t.picked == picked) {
            let line: Vec<Pos2> = times.iter().zip(t.values).map(|(x, v)| at(*x, *v)).collect();
            let stroke = if picked { Stroke::new(3.0, t.color) } else { Stroke::new(1.5, t.color.gamma_multiply(0.38)) };
            if let (true, Some(last)) = (picked, line.last().copied()) {
                p.circle(last, 4.5, t.color, Stroke::new(2.0, SURFACE));
            }
            p.add(Shape::line(line, stroke));
        }
    }
    ui.horizontal(|ui| {
        let name = tracks.iter().find(|t| t.picked).map_or("", |t| t.name);
        for (color, label) in [(accent(), "Your team"), (FOE, "Enemy team")] {
            let (dot, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
            ui.painter().circle_filled(dot.center(), 4.0, color);
            ui.label(muted(label, 12.0));
        }
        ui.label(muted(format!("Thick line: {name}"), 12.0));
    });
    let hover = ui.interact(plot.expand(6.0), ui.scope_id().with(("team", id)), Sense::hover());
    if let Some(mouse) = hover.hover_pos() {
        let gap = |t: f32| (at(t, 0.0).x - mouse.x).abs();
        let i = (0..times.len()).min_by(|a, b| gap(times[*a]).total_cmp(&gap(times[*b]))).unwrap_or(0);
        p.vline(at(times[i], 0.0).x, plot.y_range(), Stroke::new(1.0, AXIS));
        let mut rows: Vec<&Track> = tracks.iter().collect();
        rows.sort_by(|a, b| b.values[i].total_cmp(&a.values[i]));
        hover.on_hover_ui_at_pointer(|ui| {
            ui.label(muted(clock(times[i]), 12.0));
            ui.spacing_mut().item_spacing.y = 1.0;
            for t in rows {
                ui.horizontal(|ui| {
                    ui.spacing_mut().interact_size.y = 16.0;
                    let (dot, _) = ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 3.5, t.color);
                    let line = format!("{}  {}", thousands(t.values[i] as u32), t.name);
                    ui.label(if t.picked { strong(line, 13.0) } else { text(line, 13.0) });
                });
            }
        });
    }
}

pub fn percent(v: f32) -> String {
    format!("{:.1}%", v * 100.0)
}

pub fn thousands(v: u32) -> String {
    let digits = v.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub struct Line<'a> {
    pub id: &'a str,
    pub points: &'a [(String, f32)],
    pub format: &'a dyn Fn(f32) -> String,
    pub reference: Option<f32>,
    pub height: f32,
}

fn nice_step(raw: f32) -> f32 {
    let base = 10_f32.powf(raw.log10().floor());
    base * [1.0, 2.0, 5.0, 10.0].into_iter().find(|m| m * base >= raw * 0.999).unwrap_or(10.0)
}

pub fn line_chart(ui: &mut Ui, line: Line) {
    let Line { id, points, format, reference, height } = line;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    if points.len() < 2 {
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, "Not enough games yet", regular(14.0), MUTED);
        return;
    }
    let values = || points.iter().map(|p| p.1).chain(reference);
    let (lo, hi) = (values().fold(f32::MAX, f32::min), values().fold(f32::MIN, f32::max));
    let step = nice_step((hi - lo).max(hi.abs() * 0.02).max(0.001) / if height < 150.0 { 2.0 } else { 3.0 });
    let first = (lo / step + 0.001).floor();
    let (lo, hi) = (first * step, (hi / step - 0.001).ceil().max(first + 1.0) * step);
    let ticks = ((hi - lo) / step).round() as usize;
    let p = ui.painter().clone();
    let labels: Vec<_> =
        (0..=ticks).map(|i| lo + step * i as f32).map(|v| (v, p.layout_no_wrap(format(v), regular(12.0), MUTED))).collect();
    let gutter = labels.iter().map(|l| l.1.size().x).fold(0.0, f32::max) + 12.0;
    let plot = Rect::from_min_max(rect.min + vec2(gutter, 6.0), rect.max - vec2(8.0, 24.0));
    let y = |v: f32| egui::remap(v, lo..=hi, plot.bottom()..=plot.top());
    let x = |i: usize| egui::remap(i as f32, 0.0..=(points.len() - 1) as f32, plot.left()..=plot.right());
    for (v, galley) in labels {
        p.hline(plot.x_range(), y(v), Stroke::new(1.0, GRID));
        p.galley(pos2(plot.left() - 10.0 - galley.size().x, y(v) - galley.size().y / 2.0), galley, MUTED);
    }
    let line: Vec<Pos2> = points.iter().enumerate().map(|(i, pt)| pos2(x(i), y(pt.1))).collect();

    let mut area = Mesh::default();
    for pt in &line {
        let strength = 0.10 + 0.18 * (plot.bottom() - pt.y) / plot.height();
        area.colored_vertex(*pt, accent().gamma_multiply(strength));
        area.colored_vertex(pos2(pt.x, plot.bottom()), Color32::TRANSPARENT);
    }
    for i in 0..(line.len() as u32 - 1) * 2 {
        area.add_triangle(i, i + 1, i + 2);
    }
    p.add(Shape::mesh(area));
    if let Some(v) = reference {
        p.extend(Shape::dashed_line(&[pos2(plot.left(), y(v)), pos2(plot.right(), y(v))], Stroke::new(1.0, MUTED), 5.0, 5.0));
    }
    p.add(Shape::line(line.clone(), Stroke::new(2.0, accent())));
    let end = line[line.len() - 1];
    p.circle(end, 4.5, accent(), Stroke::new(2.0, SURFACE));

    let axis = plot.bottom() + 7.0;
    p.text(pos2(plot.left(), axis), Align2::LEFT_TOP, &points[0].0, regular(12.0), MUTED);
    p.text(pos2(plot.right(), axis), Align2::RIGHT_TOP, &points[points.len() - 1].0, regular(12.0), MUTED);

    let hover = ui.interact(plot.expand(6.0), ui.scope_id().with(("chart", id)), Sense::hover());
    if let Some(at) = hover.hover_pos() {
        let t = ((at.x - plot.left()) / plot.width()).clamp(0.0, 1.0);
        let i = (t * (points.len() - 1) as f32).round() as usize;
        p.vline(line[i].x, plot.y_range(), Stroke::new(1.0, AXIS));
        p.circle(line[i], 5.0, accent(), Stroke::new(2.0, SURFACE));
        hover.on_hover_ui_at_pointer(|ui| {
            ui.label(strong(format(points[i].1), 15.0));
            ui.label(muted(&points[i].0, 12.0));
        });
    }
}

pub fn outline(ui: &Ui, rect: Rect, radius: u8, color: Color32) {
    ui.painter().rect_stroke(rect, radius, Stroke::new(1.5, color), StrokeKind::Inside);
}
