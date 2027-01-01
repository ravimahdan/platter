//! Colours, fonts and small painting helpers.

use crate::core::desktop::{self, Palette, mix};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontFamily, FontId, Painter, Pos2, Rect, Stroke, pos2, vec2};

/// The colours in use.
#[derive(Clone)]
pub struct Theme {
    pub dark: bool,
    /// Behind cards.
    pub page: Color32,
    /// Behind lists of files.
    pub bg: Color32,
    pub card: Color32,
    pub side: Color32,
    pub line: Color32,
    pub text: Color32,
    /// Less important words. At least 4.5 : 1 on every background, as WCAG
    /// asks for.
    pub dim: Color32,
    /// Marks, and never words that say something: at least 3 : 1.
    pub faint: Color32,
    pub hover: Color32,
    pub stripe: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    /// The empty part of a bar: a lighter step of the same hue as the fill.
    pub track: Color32,
    pub warn: Color32,
    pub warn_track: Color32,
    pub crit: Color32,
    pub crit_track: Color32,
    /// One colour per entry of `kinds::GROUPS`, always in this order. Checked
    /// for colour-blind separation on both surfaces.
    pub groups: [Color32; 6],
    /// Treemap: folder heading, folders inside it, files inside it.
    pub tiles: [Color32; 3],
}

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Our own, light.
pub static LIGHT: Theme = Theme {
    dark: false,
    page: rgb(0xf6f7f9),
    bg: rgb(0xffffff),
    card: rgb(0xffffff),
    side: rgb(0xeff1f4),
    line: rgb(0xe2e4e8),
    text: rgb(0x191919),
    dim: rgb(0x5f646c),
    faint: rgb(0x858a93),
    hover: Color32::from_rgba_premultiplied(0, 0, 0, 13),
    stripe: Color32::from_rgba_premultiplied(0, 0, 0, 5),
    accent: rgb(0x257de0),
    accent_soft: rgb(0xd9e9fc),
    track: rgb(0xcce3fd),
    warn: rgb(0xfbb315),
    warn_track: rgb(0xfdebc4),
    crit: rgb(0xdc3c3d),
    crit_track: rgb(0xf8d5d5),
    groups: [rgb(0x257de0), rgb(0xf47230), rgb(0x00b894), rgb(0xf2a600), rgb(0xee7fac), rgb(0xa9aeb6)],
    tiles: [rgb(0xcce3fd), rgb(0x84b9f3), rgb(0xb6d5f8)],
};

/// Our own, dark.
pub static DARK: Theme = Theme {
    dark: true,
    page: rgb(0x151618),
    bg: rgb(0x1b1c1e),
    card: rgb(0x1f2123),
    side: rgb(0x222427),
    line: rgb(0x33363b),
    text: rgb(0xefefef),
    dim: rgb(0xa8adb5),
    faint: rgb(0x7d828a),
    hover: Color32::from_rgba_premultiplied(15, 15, 15, 15),
    stripe: Color32::from_rgba_premultiplied(5, 5, 5, 5),
    accent: rgb(0x338ced),
    accent_soft: rgb(0x1d3857),
    track: rgb(0x17365d),
    warn: rgb(0xfbb315),
    warn_track: rgb(0x4a3a14),
    crit: rgb(0xe5585a),
    crit_track: rgb(0x4d2526),
    groups: [rgb(0x338ced), rgb(0xe76624), rgb(0x00a888), rgb(0xd28e05), rgb(0xe24d8b), rgb(0x6b7078)],
    tiles: [rgb(0x142c4c), rgb(0x1b64be), rgb(0x0f4a96)],
};

/// How full is too full.
#[derive(Clone, Copy, PartialEq)]
pub enum Level {
    Fine,
    Low,
    Critical,
}

/// How worrying it is that so much is used.
pub fn level(used: f32) -> Level {
    match used {
        u if u >= 0.95 => Level::Critical,
        u if u >= 0.85 => Level::Low,
        _ => Level::Fine,
    }
}

fn solid_of(v: desktop::Rgb) -> Color32 {
    Color32::from_rgb(v[0], v[1], v[2])
}

fn contrast(a: desktop::Rgb, b: desktop::Rgb) -> f32 {
    let (a, b) = (desktop::light(a), desktop::light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

impl Theme {
    /// The colours of the desktop's own theme. What it says nothing about, such
    /// as the colours for kinds of files, is taken from the built-in ones.
    pub fn from_palette(p: &Palette) -> Self {
        let (base, ink, window) = (p.base, p.text, p.window);
        let dark = desktop::light(base) < desktop::light(ink);
        let own = if dark { &DARK } else { &LIGHT };
        let c = solid_of;
        let raw = |v: Color32| [v.r(), v.g(), v.b()];
        let toward = |k: f32| c(mix(base, ink, k));
        let same = contrast(base, window) < 1.03;
        let tint = |v: desktop::Rgb, k: f32| c(mix(base, v, k));
        // A theme with one colour for everything still needs some depth.
        let card = if same { toward(if dark { 0.045 } else { 0.0 }) } else { c(base) };
        let side = if same { toward(if dark { 0.03 } else { 0.05 }) } else { c(window) };
        // As pale as asked for, but readable on all of them.
        let ink_for = |pale: f32, least: f32| {
            let reads =
                |v: Color32| [c(base), c(window), card, side].iter().all(|b| contrast(raw(v), raw(*b)) >= least);
            (0..)
                .map(|i| pale + 0.02 * i as f32)
                .take_while(|k| *k < 1.0)
                .map(toward)
                .find(|v| reads(*v))
                .unwrap_or(c(ink))
        };
        Self {
            dark,
            page: c(window),
            bg: c(base),
            card,
            side,
            line: match p.border {
                Some(b) if contrast(b, base) > 1.08 => c(mix(base, b, 0.75)),
                _ => toward(0.13),
            },
            text: c(ink),
            dim: ink_for(0.66, 4.5),
            faint: ink_for(0.46, 3.0),
            hover: c(ink).gamma_multiply(0.07),
            stripe: c(ink).gamma_multiply(0.022),
            accent: own.accent,
            accent_soft: own.accent_soft,
            track: own.track,
            warn: own.warn,
            warn_track: tint(raw(own.warn), 0.24),
            crit: own.crit,
            crit_track: tint(raw(own.crit), 0.24),
            groups: own.groups,
            tiles: own.tiles,
        }
        .with_accent(p.accent)
    }

    /// The same with another accent colour, made strong enough to be seen as a
    /// bar on the background.
    pub fn with_accent(mut self, mut accent: desktop::Rgb) -> Self {
        let raw = |v: Color32| [v.r(), v.g(), v.b()];
        let (base, ink, dark) = (raw(self.bg), raw(self.text), self.dark);
        for _ in 0..12 {
            if contrast(accent, base) >= 2.6 {
                break;
            }
            accent = mix(accent, ink, 0.12);
        }
        let tint = |k: f32| solid_of(mix(base, accent, k));
        self.accent = solid_of(accent);
        // Behind the text of whatever is selected, so not too close to it.
        let soft = if dark { 0.3 } else { 0.18 };
        self.accent_soft =
            (0..6).map(|i| tint(soft - 0.03 * i as f32)).find(|c| contrast(raw(*c), ink) >= 4.8).unwrap_or(tint(0.1));
        self.track = tint(if dark { 0.26 } else { 0.22 });
        self.tiles = if dark { [tint(0.24), tint(0.68), tint(0.46)] } else { [tint(0.22), tint(0.58), tint(0.36)] };
        self
    }

    /// The colours of a bar: from, to.
    pub fn meter(&self, l: Level) -> (Color32, Color32) {
        match l {
            Level::Fine => (self.accent, self.track),
            Level::Low => (self.warn, self.warn_track),
            Level::Critical => (self.crit, self.crit_track),
        }
    }

    /// The line between two parts of the window that may have the same colour,
    /// as the sidebar and the overview do in most themes.
    pub fn seam(&self) -> Color32 {
        let raw = |v: Color32| [v.r(), v.g(), v.b()];
        let far = |c: Color32| {
            [self.side, self.page, self.bg].into_iter().map(|b| contrast(raw(c), raw(b))).fold(f32::MAX, f32::min)
        };
        (0..8)
            .map(|k| self.line.lerp_to_gamma(self.text, k as f32 * 0.05))
            .find(|c| far(*c) >= 1.25)
            .unwrap_or(self.faint)
    }

    /// The empty part of a bar, and small text, on the line that is selected.
    /// The usual ones are made for the background and get lost there.
    pub fn on_selected(&self) -> (Color32, Color32) {
        let raw = |v: Color32| [v.r(), v.g(), v.b()];
        let note = (6..10)
            .map(|k| self.dim.lerp_to_gamma(self.text, k as f32 * 0.1))
            .find(|c| contrast(raw(*c), raw(self.accent_soft)) >= 4.5)
            .unwrap_or(self.text);
        (self.accent_soft.lerp_to_gamma(self.text, 0.24), note)
    }

    /// What a button in this colour is filled with, and its words. White needs
    /// a slightly darker colour than a bar does to be readable.
    pub fn button(&self, mut fill: Color32) -> (Color32, Color32) {
        let raw = |v: Color32| [v.r(), v.g(), v.b()];
        let ink = self.ink_on(fill);
        for _ in 0..20 {
            if contrast(raw(ink), raw(fill)) >= 4.5 {
                break;
            }
            let away = if ink == Color32::WHITE { Color32::BLACK } else { Color32::WHITE };
            fill = fill.lerp_to_gamma(away, 0.04);
        }
        (fill, ink)
    }

    /// Black or white, whichever reads better on a filled mark.
    pub fn ink_on(&self, fill: Color32) -> Color32 {
        let l = |c: u8| (c as f32 / 255.0).powf(2.2);
        let y = 0.2126 * l(fill.r()) + 0.7152 * l(fill.g()) + 0.0722 * l(fill.b());
        if y > 0.24 { rgb(0x191919) } else { Color32::WHITE }
    }
}

/// The usual letters.
pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}
/// Heavier letters, for names and headings.
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
/// Digits that are all equally wide, for numbers below each other.
pub fn figures(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("figures".into()))
}
/// Filled icons.
pub fn solid(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("solid".into()))
}

/// Load the letters and pictures that come with the app.
pub fn install_fonts(ctx: &egui::Context) {
    use std::sync::Arc;
    let mut f = egui::FontDefinitions::default();
    f.font_data.insert(
        "inter".into(),
        Arc::new(egui::FontData::from_static(include_bytes!("../../assets/Inter-Regular.otf"))),
    );
    f.font_data.insert(
        "inter-bold".into(),
        Arc::new(egui::FontData::from_static(include_bytes!("../../assets/Inter-SemiBold.otf"))),
    );
    f.families.entry(FontFamily::Proportional).or_default().insert(0, "inter".into());
    egui_phosphor::add_to_fonts(&mut f, egui_phosphor::Variant::Regular);
    egui_phosphor::add_font_bytes_as_family(&mut f, "solid", egui_phosphor::Variant::Fill.font_bytes());
    let mut b = f.families[&FontFamily::Proportional].clone();
    b[0] = "inter-bold".into();
    f.families.insert(FontFamily::Name("bold".into()), b);
    f.font_data.insert(
        "inter-figures".into(),
        Arc::new(egui::FontData::from_static(include_bytes!("../../assets/Inter-Figures.otf"))),
    );
    let mut n = f.families[&FontFamily::Proportional].clone();
    n.insert(0, "inter-figures".into());
    f.families.insert(FontFamily::Name("figures".into()), n);
    ctx.set_fonts(f);
}

/// Give egui's own widgets our colours.
pub fn apply(ctx: &egui::Context, t: &Theme) {
    ctx.set_theme(if t.dark { egui::Theme::Dark } else { egui::Theme::Light });
    // Ctrl with plus and minus changes the size of the icons, not of everything.
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        v.override_text_color = Some(t.text);
        v.weak_text_color = Some(t.dim);
        v.panel_fill = t.bg;
        v.window_fill = t.card;
        v.window_stroke = Stroke::new(1.0, t.line);
        v.window_corner_radius = CornerRadius::same(12);
        v.menu_corner_radius = CornerRadius::same(9);
        v.extreme_bg_color = t.bg;
        v.faint_bg_color = t.stripe;
        v.hyperlink_color = t.accent;
        v.selection.bg_fill = t.accent.gamma_multiply(if t.dark { 0.55 } else { 0.35 });
        v.selection.stroke = Stroke::new(1.0, t.text);
        let shadow = egui::Shadow {
            offset: [0, 6],
            blur: 22,
            spread: 0,
            color: Color32::from_black_alpha(if t.dark { 120 } else { 36 }),
        };
        v.popup_shadow = shadow;
        v.window_shadow = shadow;
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = CornerRadius::same(6);
            w.bg_stroke = Stroke::NONE;
            w.expansion = 0.0;
            w.fg_stroke = Stroke::new(1.0, t.text);
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.line);
        v.widgets.inactive.weak_bg_fill = t.hover;
        v.widgets.inactive.bg_fill = t.hover;
        v.widgets.hovered.weak_bg_fill = t.accent_soft;
        v.widgets.hovered.bg_fill = t.accent_soft;
        v.widgets.active.weak_bg_fill = t.accent_soft;
        v.widgets.active.bg_fill = t.accent_soft;
        v.widgets.open.weak_bg_fill = t.accent_soft;
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(10.0, 5.0);
        s.spacing.menu_margin = egui::Margin::same(6);
        s.spacing.scroll = egui::style::ScrollStyle::floating();
        s.spacing.scroll.bar_width = 9.0;
        s.interaction.selectable_labels = false;
        s.interaction.tooltip_delay = 0.5;
        use egui::TextStyle::*;
        s.text_styles = [
            (Small, font(11.5)),
            (Body, font(13.0)),
            (Button, font(13.0)),
            (Heading, bold(18.0)),
            (Monospace, FontId::monospace(12.0)),
        ]
        .into();
    });
}

// ----------------------------------------------------------------- painting

/// Write one line. Gives back where it went.
pub fn text(p: &Painter, pos: Pos2, align: Align2, s: impl ToString, f: FontId, c: Color32) -> Rect {
    p.text(pos, align, s, f, c)
}

/// One line, ending in "…" if it does not fit. `pos` is the left edge, centred
/// vertically.
pub fn elided(p: &Painter, pos: Pos2, width: f32, s: &str, f: FontId, c: Color32) -> Rect {
    let g = layout(p, width, 1, s, f, c, egui::Align::LEFT);
    let r = Align2::LEFT_CENTER.anchor_size(pos, g.size());
    p.galley(r.min, g, c);
    r
}

/// Prepare one line that is cut with an ellipsis if need be.
pub fn layout(
    p: &Painter,
    width: f32,
    rows: usize,
    s: &str,
    f: FontId,
    c: Color32,
    align: egui::Align,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(s.to_string(), f, c);
    job.wrap = egui::text::TextWrapping {
        max_width: width.max(0.0),
        max_rows: rows,
        break_anywhere: rows == 1,
        ..Default::default()
    };
    job.halign = align;
    p.layout_job(job)
}

/// How wide a text would be.
pub fn width(p: &Painter, s: &str, f: FontId) -> f32 {
    p.layout_no_wrap(s.to_string(), f, Color32::WHITE).size().x
}

/// Something to tick, with an edge that can be seen on any background.
pub fn tick_box(ui: &mut egui::Ui, t: &Theme, on: &mut bool, label: &str) -> egui::Response {
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        for v in [&mut w.inactive, &mut w.hovered, &mut w.active] {
            v.bg_stroke = Stroke::new(1.0, t.dim);
        }
        ui.checkbox(on, label)
    })
    .inner
}

/// A bar that shows how full something is.
pub fn meter(p: &Painter, r: Rect, used: f32, (fill, track): (Color32, Color32)) {
    let radius = CornerRadius::same((r.height() / 2.0) as u8);
    p.rect_filled(r, radius, track);
    if used > 0.0 {
        // Never thinner than a dot, so that "a little" does not look like "none".
        let w = (r.width() * used.min(1.0)).max(r.height());
        p.rect_filled(Rect::from_min_size(r.min, vec2(w, r.height())), radius, fill);
    }
}

/// A thin line across.
pub fn hline(p: &Painter, x: std::ops::RangeInclusive<f32>, y: f32, c: Color32) {
    p.hline(x, p.round_to_pixel_center(y), Stroke::new(1.0, c));
}

/// The middle and the width of a line just inside an edge: `at` is the edge,
/// and `into` says whether the area lies after it (1.0) or before it (-1.0).
///
/// What is painted gets cut off at the edges of its area, and those are rounded
/// to whole pixels. The line starts from the same rounded edge, or at some
/// widths of the window it would lie just outside and vanish.
fn inside(at: f32, into: f32, ppp: f32) -> (f32, f32) {
    let thick = ppp.round().max(1.0);
    (((at * ppp).round() + into * thick / 2.0) / ppp, thick / ppp)
}

/// A thin line along an edge.
pub fn top_line(p: &Painter, r: Rect, c: Color32) {
    let (y, w) = inside(r.min.y, 1.0, p.pixels_per_point());
    p.hline(r.x_range(), y, Stroke::new(w, c));
}
/// A thin line along an edge.
pub fn bottom_line(p: &Painter, r: Rect, c: Color32) {
    let (y, w) = inside(r.max.y, -1.0, p.pixels_per_point());
    p.hline(r.x_range(), y, Stroke::new(w, c));
}
/// A thin line along an edge.
pub fn left_line(p: &Painter, r: Rect, c: Color32) {
    let (x, w) = inside(r.min.x, 1.0, p.pixels_per_point());
    p.vline(x, r.y_range(), Stroke::new(w, c));
}
/// A thin line along an edge.
pub fn right_line(p: &Painter, r: Rect, c: Color32) {
    let (x, w) = inside(r.max.x, -1.0, p.pixels_per_point());
    p.vline(x, r.y_range(), Stroke::new(w, c));
}

/// For what reacts to the mouse but is no button. The Tab key passes it by.
pub const BACK: egui::Sense = egui::Sense::CLICK.union(egui::Sense::DRAG);

/// Give something painted by hand a name that a screen reader can say.
pub fn named(r: &egui::Response, name: &str) {
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
}

/// An entry of a menu that opens another menu. Screen readers get its name
/// without the picture. `stay`: it stays open when something in it is clicked.
pub fn more_menu<R>(
    ui: &mut egui::Ui,
    glyph: &str,
    label: &str,
    stay: bool,
    inside: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::Response {
    use egui::containers::menu::{MenuConfig, SubMenuButton};
    let mut b = SubMenuButton::new(format!("{glyph}  {label}"));
    if stay {
        b = b.config(MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside));
    }
    let r = b.ui(ui, inside).0;
    named(&r, label);
    r
}

/// The same for a list to choose from, with what is chosen now.
pub fn named_list(r: &egui::Response, name: &str, now: &str) {
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, format!("{name}: {now}")));
}

/// Words that are only painted, for screen readers. They are read out when they
/// change, without anybody going there.
pub fn spoken(r: &egui::Response, words: &str) {
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, words));
    r.ctx.accesskit_node_builder(r.id, |n| n.set_live(egui::accesskit::Live::Polite));
}

/// Pressed just now, and not only still held down: a key that repeats must not
/// answer a question that has only just come up.
pub fn struck(i: &egui::InputState, k: egui::Key) -> bool {
    i.events.iter().any(|e| matches!(e, egui::Event::Key { key, pressed: true, repeat: false, .. } if *key == k))
}

/// Whether Tab has led to a button. Enter and Space are only for that one then.
pub fn on_button(ctx: &egui::Context) -> bool {
    let something = ctx.memory(|m| m.focused().is_some());
    something && !ctx.text_edit_focused()
}

/// Enter, for the usual answer of a dialog. Not on "Cancel", which must never
/// delete anything.
pub fn usual_answer(ctx: &egui::Context) -> bool {
    let pressed = ctx.input(|i| struck(i, egui::Key::Enter));
    pressed && !on_button(ctx)
}

/// A square button with an icon.
pub fn icon_button_at(
    ui: &egui::Ui,
    t: &Theme,
    r: Rect,
    glyph: &str,
    tip: &str,
    enabled: bool,
    on: bool,
) -> egui::Response {
    let resp = ui
        .interact(r, ui.scope_id().with(tip), if enabled { egui::Sense::click() } else { egui::Sense::hover() })
        .on_hover_text(tip);
    paint_icon_button(ui, t, r, glyph, &resp, enabled, on);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tip));
    resp
}

/// The arrow that folds something away or opens it.
pub fn arrow(p: &Painter, at: Pos2, open: bool, c: Color32) {
    use egui_phosphor::regular as ph;
    text(p, at, Align2::CENTER_CENTER, if open { ph::CARET_DOWN } else { ph::CARET_RIGHT }, bold(15.0), c);
}

/// Draw such a button that has been placed by the caller.
pub fn paint_icon_button(
    ui: &egui::Ui,
    t: &Theme,
    r: Rect,
    glyph: &str,
    resp: &egui::Response,
    enabled: bool,
    on: bool,
) {
    if on {
        ui.painter().rect_filled(r, 7, t.accent_soft);
    } else if enabled && (resp.hovered() || resp.has_focus()) {
        ui.painter().rect_filled(r, 7, t.hover);
    }
    let c = if !enabled {
        t.faint.gamma_multiply(0.6)
    } else if on {
        t.accent
    } else {
        t.dim
    };
    text(ui.painter(), r.center(), Align2::CENTER_CENTER, glyph, font(17.0), c);
}

/// The main button of a dialog or a page.
pub fn primary(ui: &mut egui::Ui, t: &Theme, label: &str, danger: bool) -> egui::Response {
    let (fill, ink) = t.button(if danger { t.crit } else { t.accent });
    ui.add(
        egui::Button::new(egui::RichText::new(label).font(bold(13.0)).color(ink)).fill(fill).min_size(vec2(84.0, 30.0)),
    )
}

/// A button beside the main one.
pub fn secondary(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(egui::Button::new(label).min_size(vec2(84.0, 30.0)))
}

/// A point at the left edge, this far in.
pub fn left_of(r: Rect, dx: f32) -> Pos2 {
    pos2(r.min.x + dx, r.center().y)
}

/// Put a widget at an exact place without moving where the next one goes.
pub fn place(ui: &mut egui::Ui, r: Rect, w: impl egui::Widget) -> egui::Response {
    ui.new_child(egui::UiBuilder::new().max_rect(r)).put(r, w)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever the app size and wherever the edge falls, the whole line is
    /// inside the area as it is cut off on the screen.
    #[test]
    fn lines_at_an_edge_are_never_cut_off() {
        for ppp in [0.7, 0.8, 0.9, 1.0, 1.1, 1.2, 1.25, 1.3, 1.5, 1.75, 2.0, 2.2, 3.0] {
            for k in 0..4000 {
                let at = 100.0 + k as f32 * 0.0317;
                let cut = (at * ppp).round();
                for into in [1.0, -1.0] {
                    let (mut on, thick) = inside(at, into, ppp);
                    // egui puts lines on whole pixels by itself.
                    Stroke::new(thick, Color32::BLACK).round_center_to_pixel(ppp, &mut on);
                    let (a, b) = ((on - thick / 2.0) * ppp, (on + thick / 2.0) * ppp);
                    let edge = if into > 0.0 { a } else { b };
                    assert!((edge - cut).abs() < 0.02 && b - a > 0.99, "{at} at {ppp}: {a}..{b}, cut at {cut}");
                }
            }
        }
    }

    #[test]
    fn any_palette_stays_readable() {
        let lum = |c: Color32| desktop::light([c.r(), c.g(), c.b()]);
        let contrast = |a, b| (lum(a).max(lum(b)) + 0.05) / (lum(a).min(lum(b)) + 0.05);
        for (base, window, text, accent) in [
            ([0x0d, 0x11, 0x17], [0x0d, 0x11, 0x17], [0xf0, 0xf6, 0xfc], [0x1f, 0x6f, 0xeb]),
            ([255; 3], [240; 3], [30; 3], [0xff, 0xf0, 0x20]),
            ([0x2b, 0x2b, 0x2b], [0x35, 0x35, 0x35], [0xdd; 3], [0x20, 0x20, 0x28]),
            ([255; 3], [255; 3], [0; 3], [255; 3]),
        ] {
            let t = Theme::from_palette(&Palette { base, window, text, accent, border: None });
            assert_eq!(t.dark, base[0] < 128);
            assert!(
                contrast(t.text, t.bg) > 7.0 && contrast(t.text, t.side) > 6.0 && contrast(t.text, t.accent_soft) > 4.0
            );
            for b in [t.bg, t.page, t.side, t.card] {
                assert!(contrast(t.dim, b) >= 4.5 && contrast(t.faint, b) >= 3.0, "{:?} on {b:?}", t.dim);
            }
            assert!(contrast(t.accent, t.bg) > 2.0 && contrast(t.accent, t.track) > 1.6);
        }
    }

    #[test]
    fn the_themes_that_come_with_it_are_readable() {
        let raw = |c: Color32| [c.r(), c.g(), c.b()];
        let c = |a: Color32, b: Color32| contrast(raw(a), raw(b));
        let mut all: Vec<(String, Theme)> =
            crate::core::themes::ALL.iter().map(|n| (n.name.into(), Theme::from_palette(&n.palette))).collect();
        for (_, a) in crate::core::themes::ACCENTS {
            all.extend([&LIGHT, &DARK].map(|t| (format!("{a:?}"), t.clone().with_accent(a))));
        }
        for (name, t) in all {
            assert!(
                c(t.text, t.bg) > 6.5 && c(t.text, t.side) > 6.0 && c(t.text, t.accent_soft) > 4.5,
                "text in {name}"
            );
            for b in [t.bg, t.page, t.side, t.card] {
                assert!(
                    c(t.dim, b) >= 4.5 && c(t.faint, b) >= 3.0,
                    "pale text in {name}: {} {}",
                    c(t.dim, b),
                    c(t.faint, b)
                );
            }
            for f in [t.accent, t.crit] {
                let (fill, ink) = t.button(f);
                assert!(c(fill, ink) >= 4.5, "button in {name}: {}", c(fill, ink));
            }
            assert!(c(t.accent, t.bg) > 2.4 && c(t.accent, t.track) > 1.6, "accent in {name}");
            assert!([t.side, t.page, t.bg].into_iter().all(|b| c(t.seam(), b) >= 1.25), "separator in {name}");
            let (track, note) = t.on_selected();
            assert!(
                c(track, t.accent_soft) > 1.3 && c(note, t.accent_soft) >= 4.5,
                "selected line in {name}: {} {}",
                c(track, t.accent_soft),
                c(note, t.accent_soft)
            );
        }
    }
}
