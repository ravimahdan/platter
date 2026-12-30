//! The opening page: every drive, how large it is and how full.
//!
//! One column in the middle, sorted into internal, external and network drives.
//! Each drive is a card, each volume a row, and the bars and numbers of all of
//! them stand exactly below each other, so they can be compared at a glance.

use std::path::Path;

use eframe::egui::{self, Align2, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use egui_phosphor::regular as ph;

use super::theme::{Level, bold, elided, font, hline, level, meter, named, paint_icon_button, text};
use super::{Action, App, Loc, icons};
use crate::core::drives::{Bus, Disk, Role, Volume};
use crate::core::fmt;

const TOP: f32 = 132.0;
const TITLE: f32 = 36.0;
const HEAD: f32 = 60.0;
const GAP: f32 = 12.0;
/// Wider than this, the eye loses the line on its way from name to number.
const WIDEST: f32 = 1080.0;

/// Where things go in a card, the same for every card on the page.
#[derive(Clone, Copy)]
struct Grid {
    /// Enough room for one line per volume.
    wide: bool,
    x0: f32,
    name: f32,
    bar: (f32, f32),
    /// Right ends of the columns.
    free: f32,
    size: f32,
    x1: f32,
}

impl Grid {
    fn new(r: Rect) -> Self {
        let w = r.width();
        let wide = w >= 600.0;
        let (x0, x1) = (r.min.x + 18.0, r.max.x - 12.0);
        let size = x1 - 72.0;
        let free = size - 92.0;
        let start = x0 + (w * 0.32).clamp(170.0, 330.0);
        if wide {
            Self { wide, x0, name: start - 20.0, bar: (start, free - 96.0), free, size, x1 }
        } else {
            Self { wide, x0, name: x1, bar: (x0, x1 - 6.0), free: size, size: x1, x1 }
        }
    }

    fn row(&self) -> f32 {
        if self.wide { 56.0 } else { 80.0 }
    }

    fn height(&self, d: &Disk) -> f32 {
        HEAD + d.data_volumes().count().max(1) as f32 * self.row() + 4.0
    }
}

/// Boot, swap and the like: mentioned, but not in the way.
fn system_parts(d: &Disk) -> Option<String> {
    let system: Vec<&Volume> = d.volumes.iter().filter(|v| matches!(v.role, Role::System(_))).collect();
    if system.is_empty() {
        return None;
    }
    let mut names: Vec<&str> = Vec::new();
    for v in &system {
        if let Role::System(n) = v.role
            && !names.contains(&n)
        {
            names.push(n);
        }
    }
    let sum = system.iter().map(|v| v.size).sum();
    Some(format!("{} for the system ({})", fmt::bytes(sum), names.join(", ")))
}

/// Not the running system, and not network folders that somebody else has
/// mounted, which udisks cannot handle.
pub(super) fn can_unmount(d: &Disk, v: &Volume) -> bool {
    if d.bus == Bus::Network {
        return crate::core::servers::is_one(Path::new(&v.dev));
    }
    v.mount.as_deref().is_some_and(|m| !of_the_system(m, &crate::core::places::home()))
}

fn of_the_system(mount: &Path, home: &Path) -> bool {
    mount == Path::new("/home")
        || home.starts_with(mount)
        || ["/boot", "/etc", "/nix", "/opt", "/root", "/snap", "/srv", "/tmp", "/usr", "/var"]
            .iter()
            .any(|d| mount.starts_with(d))
}

fn holds_system(d: &Disk) -> bool {
    d.volumes.iter().any(|v| v.mount.as_deref() == Some(Path::new("/")))
}

/// What it takes to open one that is not mounted.
pub(super) fn to_open(v: &Volume) -> Action {
    let dev = v.dev.clone();
    if v.role == Role::Locked {
        Action::Unlock { dev, name: v.name.clone() }
    } else {
        Action::Mount { dev, open: true }
    }
}

impl App {
    pub(super) fn overview(&mut self, ui: &mut Ui) {
        let disks = self.snapshot();
        let mut parts: [(&str, Vec<&Disk>); 3] =
            [("Internal", Vec::new()), ("External", Vec::new()), ("Network", Vec::new())];
        for d in disks.iter() {
            let k = if d.bus == Bus::Network { 2 } else { usize::from(d.external() || d.bus == Bus::Optical) };
            parts[k].1.push(d);
        }
        // The drive one works from comes first.
        parts[0].1.sort_by_key(|d| !holds_system(d));
        egui::ScrollArea::vertical().id_salt("drives").auto_shrink(false).show(ui, |ui| {
            let room = ui.available_width();
            let pad = if room < 520.0 { 14.0 } else { 28.0 };
            let full = (room - pad * 2.0).clamp(200.0, WIDEST);
            let x = ui.cursor().min.x + ((room - full) / 2.0).floor();
            let mut y = ui.cursor().min.y;
            let top = y;
            self.drives_summary(ui, Rect::from_min_size(pos2(x, y), vec2(full, TOP)), &disks);
            y += TOP;
            for (name, list) in parts.iter().filter(|p| !p.1.is_empty()) {
                let head = Rect::from_min_size(pos2(x, y), vec2(full, TITLE));
                self.part_title(ui, head, name, list);
                y += TITLE;
                for d in list {
                    let g = Grid::new(Rect::from_min_size(pos2(x, y), vec2(full, 1.0)));
                    let r = Rect::from_min_size(pos2(x, y), vec2(full, g.height(d)));
                    self.disk_card(ui, r, g, d);
                    y += r.height() + GAP;
                }
                y += 10.0;
            }
            if disks.is_empty() {
                text(
                    ui.painter(),
                    pos2(x, y + 20.0),
                    Align2::LEFT_CENTER,
                    "Looking for drives…",
                    font(13.0),
                    self.t.dim,
                );
            }
            ui.allocate_space(vec2(full, y - top + 12.0));
        });
    }

    fn drives_summary(&self, ui: &Ui, r: Rect, disks: &[Disk]) {
        let (p, t) = (ui.painter(), self.t);
        let (mut free, mut used, mut mounted) = (0u64, 0u64, 0u64);
        for u in disks.iter().flat_map(|d| d.data_volumes()).filter_map(|v| v.usage) {
            free += u.free;
            used += u.used;
            mounted += 1;
        }
        let big = text(p, r.min + vec2(0.0, 20.0), Align2::LEFT_TOP, fmt::bytes(free), bold(36.0), t.text);
        text(p, pos2(big.max.x + 10.0, big.max.y - 7.0), Align2::LEFT_BOTTOM, "free", font(18.0), t.dim);
        let fixed = disks.iter().filter(|d| d.bus != Bus::Network).count() as u64;
        let line = format!(
            "{} used, on {} across {}",
            fmt::bytes(used),
            fmt::plural(mounted, "mounted volume", "mounted volumes"),
            fmt::plural(fixed, "drive", "drives")
        );
        let y = big.max.y + 12.0;
        let f = if used + free == 0 { 0.0 } else { (used as f64 / (used + free) as f64) as f32 };
        let n = text(p, pos2(r.max.x, y), Align2::RIGHT_CENTER, format!("{:.0} % used", f * 100.0), font(13.0), t.dim);
        elided(p, pos2(r.min.x, y), n.min.x - r.min.x - 12.0, &line, font(13.0), t.dim);
        meter(p, Rect::from_min_size(pos2(r.min.x, y + 16.0), vec2(r.width(), 8.0)), f, (t.accent, t.track));
    }

    /// "Internal", and above the columns what is in them.
    fn part_title(&self, ui: &Ui, r: Rect, name: &str, list: &[&Disk]) {
        let (p, t) = (ui.painter(), self.t);
        let y = r.max.y - 13.0;
        let g = Grid::new(r);
        let n = text(p, pos2(r.min.x + 2.0, y), Align2::LEFT_CENTER, name, bold(14.0), t.text);
        if list.len() > 1 {
            text(p, pos2(n.max.x + 8.0, y), Align2::LEFT_CENTER, list.len(), font(13.0), t.dim);
        }
        if g.wide {
            text(p, pos2(g.bar.0, y), Align2::LEFT_CENTER, "Used", font(12.0), t.dim);
            text(p, pos2(g.free, y), Align2::RIGHT_CENTER, "Free", font(12.0), t.dim);
            text(p, pos2(g.size, y), Align2::RIGHT_CENTER, "Size", font(12.0), t.dim);
        }
    }

    fn disk_card(&mut self, ui: &mut Ui, r: Rect, g: Grid, d: &Disk) {
        if !ui.is_rect_visible(r) {
            return;
        }
        let t = self.t;
        let p = ui.painter().clone();
        p.rect(r, CornerRadius::same(12), t.card, Stroke::new(1.0, t.line), StrokeKind::Inside);

        let mid = r.min.y + HEAD / 2.0;
        let icon = Rect::from_center_size(pos2(g.x0 + 17.0, mid), vec2(34.0, 34.0));
        icons::drive(&p, icon, t, d.form());
        let removable = d.external();
        // In a narrow card the size makes room for the button.
        let edge = if g.wide { g.size } else { r.max.x - if removable { 48.0 } else { 18.0 } };
        let size = text(&p, pos2(edge, mid), Align2::RIGHT_CENTER, fmt::bytes(d.size), bold(14.0), t.text);
        let x = icon.max.x + 14.0;
        let room = size.min.x - x - 14.0;
        elided(&p, pos2(x, mid - 9.0), room, &d.model, bold(14.0), t.text);
        let line = match system_parts(d) {
            Some(s) => format!("{}  ·  {s}", d.kind()),
            None => d.kind().into(),
        };
        elided(&p, pos2(x, mid + 10.0), room, &line, font(12.0), t.dim);
        if removable {
            let b = Rect::from_center_size(pos2(g.x1 - 15.0, mid), vec2(30.0, 30.0));
            let busy = self.busy.contains(&d.id);
            let resp = ui
                .interact(b, ui.scope_id().with(("eject", &d.id)), Sense::click())
                .on_hover_text("Eject so it can be unplugged");
            named(&resp, &format!("Eject {}", d.model));
            paint_icon_button(ui, t, b, ph::EJECT, &resp, !busy, false);
            if resp.clicked() && !busy {
                self.actions.push(Action::Eject(d.clone()));
            }
        }

        let mut y = r.min.y + HEAD;
        let mut any = false;
        for v in d.data_volumes() {
            hline(&p, g.x0..=r.max.x - 18.0, y, t.line);
            self.volume_row(ui, Rect::from_min_size(pos2(r.min.x, y), vec2(r.width(), g.row())), g, d, v);
            y += g.row();
            any = true;
        }
        if !any {
            hline(&p, g.x0..=r.max.x - 18.0, y, t.line);
            text(
                &p,
                pos2(g.x0, y + g.row() / 2.0),
                Align2::LEFT_CENTER,
                "Nothing on this drive can be opened.",
                font(13.0),
                t.dim,
            );
        }
    }

    fn volume_row(&mut self, ui: &mut Ui, r: Rect, g: Grid, d: &Disk, v: &Volume) {
        let t = self.t;
        let busy = self.busy.contains(&v.dev) || self.busy.contains(&d.id);
        let closed = v.role == Role::Unknown;
        let over = r.shrink2(vec2(6.0, 3.0));
        let resp = ui.interact(
            over,
            ui.scope_id().with(("volume", &v.dev)),
            if closed { Sense::hover() } else { Sense::click_and_drag() },
        );
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, !busy, format!("Open {}", v.name)));
        let p = ui.painter().clone();
        if resp.dnd_hover_payload::<super::Dragged>().is_some() && v.mount.is_some() {
            p.rect(over, 8, t.accent_soft, Stroke::new(1.5, t.accent), StrokeKind::Inside);
        } else if (resp.contains_pointer() && !ui.ctx().egui_is_using_pointer() || resp.has_focus()) && !closed {
            p.rect_filled(over, 8, t.hover);
        }

        // One line if there is room for it, or two.
        let (line, small) = if g.wide { (r.min.y + 19.0, r.min.y + 38.0) } else { (r.min.y + 20.0, r.min.y + 62.0) };
        let mut bx = g.x1 - 15.0;
        let by = if g.wide { r.center().y } else { line };
        let mut button = |ui: &mut Ui, glyph: &str, tip: &str, key: &str| -> bool {
            let b = Rect::from_center_size(pos2(bx, by), vec2(28.0, 28.0));
            bx -= 30.0;
            let q = ui.interact(b, ui.scope_id().with((key, &v.dev)), Sense::click()).on_hover_text(tip);
            named(&q, &format!("{tip}: {}", v.name));
            paint_icon_button(ui, t, b, glyph, &q, true, false);
            q.clicked()
        };
        let mut used_button = false;
        if v.mount.is_some() {
            // Each button keeps its place, also where there is only one.
            if can_unmount(d, v) {
                if button(ui, ph::EJECT_SIMPLE, "Unmount this volume", "unmount") {
                    self.actions.push(Action::Unmount(v.dev.clone()));
                    used_button = true;
                }
            } else if g.wide {
                bx -= 30.0;
            }
            let b = Rect::from_center_size(pos2(bx, by), vec2(28.0, 28.0));
            let q = ui
                .interact(b, ui.scope_id().with(("space", &v.dev)), Sense::click())
                .on_hover_text("See what is using the space");
            named(&q, &format!("See what is using the space on {}", v.name));
            paint_icon_button(ui, t, b, ph::CHART_PIE_SLICE, &q, true, false);
            if let (true, Some(root)) = (q.clicked(), v.mount.clone()) {
                self.actions.push(Action::Go(Loc::Space { root, rel: Vec::new() }));
                used_button = true;
            }
            bx -= 30.0;
        }

        let live = v.usage.filter(|_| v.mount.is_some());
        let ink = if live.is_some() { t.text } else { t.dim };
        let bar = if g.wide {
            Rect::from_min_max(pos2(g.bar.0, line - 4.0), pos2(g.bar.1, line + 4.0))
        } else {
            Rect::from_min_max(pos2(g.bar.0, r.min.y + 38.0), pos2(g.bar.1, r.min.y + 47.0))
        };
        let state = match v.role {
            _ if busy && v.mount.is_some() => "Unmounting…",
            _ if busy => "Opening…",
            Role::Locked => "Encrypted. Click to unlock it.",
            Role::Unknown => "Not in a format Linux can read",
            _ if v.mount.is_some() => "Not answering",
            _ => "Not mounted. Click to open.",
        };

        // The numbers, from the right.
        let mut name_end = g.name;
        if g.wide {
            text(
                &p,
                pos2(g.size, r.center().y),
                Align2::RIGHT_CENTER,
                fmt::bytes(live.map_or(v.size, |u| u.total)),
                font(13.0),
                t.dim,
            );
            let free = live.map_or_else(|| "—".to_string(), |u| fmt::bytes(u.free));
            text(
                &p,
                pos2(g.free, r.center().y),
                Align2::RIGHT_CENTER,
                free,
                if live.is_some() { bold(14.0) } else { font(13.0) },
                if live.is_some() { t.text } else { t.dim },
            );
        } else {
            let end = if v.mount.is_some() { bx + 8.0 } else { g.bar.1 };
            let s = live.map_or_else(|| fmt::bytes(v.size), |u| format!("{} free", fmt::bytes(u.free)));
            name_end = text(&p, pos2(end, line), Align2::RIGHT_CENTER, s, bold(14.0), ink).min.x - 12.0;
        }

        // Its name, and what kind of thing it is.
        elided(&p, pos2(g.x0, line), name_end - g.x0, &v.name, bold(13.5), ink);
        if g.wide {
            let place = v.mount.as_ref().map(|m| m.to_string_lossy().into_owned()).unwrap_or_default();
            let sub =
                [v.fs.as_str(), place.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  ");
            elided(&p, pos2(g.x0, small), g.name - g.x0, &sub, font(11.5), t.dim);
        }

        // How full it is.
        match live {
            Some(u) => {
                let f = u.fraction();
                let l = level(f);
                meter(&p, bar, f, t.meter(l));
                let mut say = if g.wide {
                    format!("{} used", fmt::bytes(u.used))
                } else {
                    format!("{} used of {}", fmt::bytes(u.used), fmt::bytes(u.total))
                };
                match l {
                    Level::Fine => {}
                    Level::Low => say += &format!("   {} Nearly full", ph::WARNING),
                    Level::Critical => say += &format!("   {} Full", ph::WARNING_CIRCLE),
                }
                let n = text(
                    &p,
                    pos2(g.bar.1, small),
                    Align2::RIGHT_CENTER,
                    format!("{:.0} %", f * 100.0),
                    font(12.0),
                    t.dim,
                );
                elided(&p, pos2(g.bar.0, small), n.min.x - g.bar.0 - 8.0, &say, font(12.0), t.dim);
                self.usage_tip(ui, bar, v, u);
            }
            None => {
                // Outlined and empty: how full it is cannot be known yet.
                p.rect_stroke(bar, CornerRadius::same(4), Stroke::new(1.0, t.line), StrokeKind::Inside);
                let end = if g.wide { g.free - 30.0 } else { g.bar.1 };
                elided(&p, pos2(g.bar.0, small), end - g.bar.0, state, font(12.0), t.dim);
            }
        }

        if closed || used_button {
            return;
        }
        if let (Some(m), Some(files)) = (&v.mount, resp.dnd_release_payload::<super::Dragged>()) {
            self.actions.push(Action::Drop { items: files.items.clone(), to: m.clone() });
        }
        if let (true, Some(m)) = (resp.drag_started_by(egui::PointerButton::Primary), &v.mount) {
            resp.dnd_set_drag_payload(super::DragPlace {
                name: v.name.clone(),
                uri: crate::core::thumbs::uri(m),
                path: Some(m.clone()),
                from: None,
            });
        }
        if resp.clicked() && !busy {
            self.actions.push(match &v.mount {
                Some(m) => Action::Go(Loc::Folder(m.clone())),
                None => to_open(v),
            });
        }
        if resp.middle_clicked()
            && let Some(m) = &v.mount
        {
            self.actions.push(Action::NewTab(Loc::Folder(m.clone())));
        }
        resp.context_menu(|ui| self.volume_menu(ui, d, v));
    }

    /// All the numbers behind a bar.
    fn usage_tip(&self, ui: &Ui, bar: Rect, v: &Volume, u: crate::core::drives::Usage) {
        let t = self.t;
        let tip = ui.interact(bar.expand2(vec2(0.0, 7.0)), ui.scope_id().with(("bar", &v.dev)), Sense::hover());
        tip.on_hover_ui_at_pointer(|ui| {
            egui::Grid::new("usage").num_columns(2).spacing([18.0, 3.0]).show(ui, |ui| {
                let mut row = |k: &str, n: u64| {
                    ui.label(egui::RichText::new(k).color(t.dim));
                    ui.label(format!("{}  ({} bytes)", fmt::bytes(n), fmt::count(n)));
                    ui.end_row();
                };
                row("Used", u.used);
                row("Free", u.free);
                if u.reserved > 0 {
                    row("Reserved for the system", u.reserved);
                }
                row("Size", u.total);
            });
            ui.add_space(4.0);
            let ro = if v.read_only { ", read-only" } else { "" };
            let at = v.mount.as_deref().unwrap_or(Path::new("")).display();
            ui.label(egui::RichText::new(format!("{}{ro}  ·  {}  ·  {at}", v.fs, v.dev)).color(t.dim));
        });
    }

    pub(super) fn volume_menu(&mut self, ui: &mut Ui, d: &Disk, v: &Volume) {
        match &v.mount {
            Some(m) => {
                self.pick(ui, ph::FOLDER_OPEN, "Open", "", Action::Go(Loc::Folder(m.clone())));
                self.pick(ui, ph::PLUS, "Open in new tab", "", Action::NewTab(Loc::Folder(m.clone())));
                self.pick(
                    ui,
                    ph::CHART_PIE_SLICE,
                    "What is using the space",
                    "",
                    Action::Go(Loc::Space { root: m.clone(), rel: Vec::new() }),
                );
                self.pick(ui, ph::TERMINAL_WINDOW, "Open in terminal", "", Action::Terminal(m.clone()));
                self.pick(ui, ph::COPY, "Copy path", "", Action::CopyText(m.to_string_lossy().into_owned()));
                self.keep_lines(ui, m, "");
                if can_unmount(d, v) {
                    ui.separator();
                    self.pick(ui, ph::EJECT_SIMPLE, "Unmount", "", Action::Unmount(v.dev.clone()));
                }
            }
            None if v.role == Role::Locked => self.pick(ui, ph::LOCK_OPEN, "Unlock…", "", to_open(v)),
            None => self.pick(ui, ph::FOLDER_OPEN, "Mount and open", "", to_open(v)),
        }
        if let Some(m) = &v.mount {
            ui.separator();
            self.pick(ui, ph::INFO, "Properties", "", Action::Properties(vec![m.clone()]));
        }
        if d.external() {
            self.pick(ui, ph::EJECT, "Eject the drive", "", Action::Eject(d.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_running_system_stays_mounted() {
        let is = |m: &str| of_the_system(Path::new(m), Path::new("/home/ann"));
        assert!(["/", "/home", "/home/ann", "/boot/efi", "/var", "/usr"].into_iter().all(is));
        assert!(of_the_system(Path::new("/home"), Path::new("/root")));
        assert!(!["/mnt/data", "/media/ann/Stick", "/home/ann/Drives/Big", "/variety"].into_iter().any(is));
    }
}
