//! What is using the space: a breakdown by type, a ranked list and a map in
//! which every tile is as large as the folder it stands for.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;

use eframe::egui::{self, Align2, Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use egui_phosphor::regular as ph;

use super::theme::{BACK, bold, elided, font, meter, named, primary, secondary, text, width};
use super::{Action, App, Loc};
use crate::core::fmt;
use crate::core::kinds::{Class, GROUPS};
use crate::core::scan::{Dir, squarify};

#[derive(Clone, PartialEq)]
enum What {
    Dir(Box<OsStr>),
    File(Box<OsStr>, Class),
    /// Files too small to list one by one.
    Rest(u64),
}

#[derive(Clone)]
struct Item {
    what: What,
    size: u64,
    unreadable: bool,
}

impl Item {
    fn name(&self) -> String {
        match &self.what {
            What::Dir(n) | What::File(n, _) => n.to_string_lossy().into_owned(),
            What::Rest(n) => format!("{} smaller", fmt::plural(*n, "file", "files")),
        }
    }
}

/// Everything directly inside a folder, largest first.
fn items(d: &Dir) -> Vec<Item> {
    let mut v: Vec<Item> = d
        .dirs
        .iter()
        .map(|c| Item { what: What::Dir(c.name.clone()), size: c.size, unreadable: c.unreadable })
        .collect();
    v.extend(d.top.iter().map(|f| Item { what: What::File(f.name.clone(), f.class), size: f.size, unreadable: false }));
    if d.rest.0 > 0 {
        v.push(Item { what: What::Rest(d.rest.0), size: d.rest.1, unreadable: false });
    }
    v.sort_by_key(|i| std::cmp::Reverse(i.size));
    v
}

impl App {
    pub(super) fn space_view(&mut self, ui: &mut Ui) {
        let t = self.t;
        let Loc::Space { root, rel } = self.tab().loc.clone() else { return };
        let Some(scan) = self.scans.get(&root) else {
            return self.ensure_scan(&root, false);
        };
        let r = ui.max_rect().shrink2(vec2(24.0, 18.0));
        let scanning = scan.took.is_none();
        let (files, bytes) = (scan.progress.files.load(Relaxed), scan.progress.bytes.load(Relaxed));
        if scanning {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
        }
        let (took, expected, unread) = (scan.took, scan.expected, scan.progress.unreadable.load(Relaxed));
        let Some(tree) = scan.result.clone() else {
            let c = r.center();
            let p = ui.painter();
            if let Some(e) = &scan.error {
                text(p, c, Align2::CENTER_CENTER, format!("Could not read this folder: {e}"), font(14.0), t.text);
                return;
            }
            text(
                p,
                c - vec2(0.0, 34.0),
                Align2::CENTER_CENTER,
                format!("Measuring {}", self.name_of(&root)),
                bold(17.0),
                t.text,
            );
            let bar = Rect::from_center_size(c, vec2(r.width().min(420.0), 10.0));
            // Only a real share is shown; otherwise the counter says enough.
            let share = expected.map(|e| (bytes as f64 / e.max(1) as f64).min(1.0) as f32);
            meter(p, bar, share.unwrap_or(0.0), (t.accent, t.track));
            text(
                p,
                c + vec2(0.0, 26.0),
                Align2::CENTER_CENTER,
                format!("{} in {}", fmt::bytes(bytes), fmt::plural(files, "file", "files")),
                font(13.0),
                t.dim,
            );
            return;
        };
        let Some(dir) = tree.find(&rel) else {
            self.actions.push(Action::Go(Loc::Space { root, rel: Vec::new() }));
            return;
        };

        // Heading.
        let p = ui.painter().clone();
        let big = text(&p, r.min, Align2::LEFT_TOP, fmt::bytes(dir.size), bold(28.0), t.text);
        let place = rel.last().map_or_else(|| self.name_of(&root), |n| n.to_string_lossy().into_owned());
        let speed = took.map_or_else(
            || "measuring again…".into(),
            |d| {
                if d.as_secs_f32() < 1.0 {
                    format!("measured in {} ms", d.as_millis())
                } else {
                    format!("measured in {:.1} s", d.as_secs_f32())
                }
            },
        );
        let mut line = format!("in {}  ·  {}  ·  {speed}", place, fmt::plural(dir.files, "file", "files"));
        if unread > 0 && rel.is_empty() {
            line += &format!("  ·  {} could not be read", fmt::plural(unread, "folder", "folders"));
        }
        let bar_r = Rect::from_min_size(pos2(r.max.x - 250.0, r.min.y), vec2(250.0, 32.0));
        elided(&p, pos2(big.max.x + 12.0, big.max.y - 11.0), bar_r.min.x - big.max.x - 24.0, &line, font(13.0), t.dim);
        let here: PathBuf = rel.iter().fold(root.clone(), |p, n| p.join(&**n));
        ui.scope_builder(
            UiBuilder::new().max_rect(bar_r).layout(egui::Layout::right_to_left(egui::Align::Min)),
            |ui| {
                if primary(ui, t, "Open folder", false).clicked() {
                    self.actions.push(Action::Go(Loc::Folder(here.clone())));
                }
                ui.add_enabled_ui(!scanning, |ui| {
                    if secondary(ui, "Measure again").clicked() {
                        self.actions.push(Action::Rescan);
                    }
                });
            },
        );

        let mut y = r.min.y + 48.0;
        y = self.type_bar(ui, Rect::from_min_size(pos2(r.min.x, y), vec2(r.width(), 60.0)), dir) + 16.0;

        let list = items(dir);
        if list.is_empty() {
            text(&p, r.center(), Align2::CENTER_CENTER, "Nothing in here takes up space.", font(14.0), t.dim);
            return;
        }
        let body = Rect::from_min_max(pos2(r.min.x, y), r.max);
        let hover_id = ui.scope_id().with("hover");
        let hovered: Option<usize> = ui.data(|d| d.get_temp(hover_id)).flatten();
        let mut now: Option<usize> = None;
        let list_w = (body.width() * 0.36).clamp(230.0, 400.0);
        let left = Rect::from_min_size(body.min, vec2(list_w, body.height()));
        self.ranked(ui, left, &list, dir.size, hovered, &mut now, &root, &rel);
        let right = Rect::from_min_max(pos2(left.max.x + 18.0, body.min.y), body.max);
        if right.width() > 120.0 && right.height() > 80.0 {
            self.treemap(ui, right, dir, &list, hovered, &mut now, &root, &rel);
        }
        if now != hovered {
            ui.data_mut(|d| d.insert_temp(hover_id, now));
            ui.ctx().request_repaint();
        }
    }

    /// One bar split by type of file, with a legend. Returns where it ends.
    fn type_bar(&self, ui: &mut Ui, r: Rect, d: &Dir) -> f32 {
        let t = self.t;
        let p = ui.painter().clone();
        let total: u64 = d.groups.iter().sum();
        if total == 0 {
            return r.min.y;
        }
        let shown: Vec<usize> = (0..6).filter(|&i| d.groups[i] > 0).collect();
        let gaps = 2.0 * (shown.len() - 1) as f32;
        let mut x = r.min.x;
        let share = |i: usize| (d.groups[i] as f64 / total as f64) as f32;
        for &i in &shown {
            let w = ((r.width() - gaps) * share(i)).max(1.0);
            let b = Rect::from_min_size(pos2(x, r.min.y), vec2(w, 28.0));
            p.rect_filled(b, CornerRadius::same(4.0f32.min(w / 2.0) as u8), t.groups[i]);
            let label = fmt::bytes(d.groups[i]);
            if width(&p, &label, bold(12.0)) + 18.0 < w {
                text(&p, pos2(x + 9.0, b.center().y), Align2::LEFT_CENTER, label, bold(12.0), t.ink_on(t.groups[i]));
            }
            let tip = format!("{}: {} ({:.1}%)", GROUPS[i], fmt::bytes(d.groups[i]), share(i) * 100.0);
            ui.interact(b.expand2(vec2(1.0, 4.0)), ui.scope_id().with(("type", i)), Sense::hover())
                .on_hover_text_at_pointer(tip);
            x += w + 2.0;
        }
        // The legend wraps; it gives the amount only where the bar could not.
        let (mut lx, mut ly) = (r.min.x, r.min.y + 44.0);
        for &i in &shown {
            let w = (r.width() - gaps) * share(i);
            let inside = width(&p, &fmt::bytes(d.groups[i]), bold(12.0)) + 18.0 < w;
            let s = if inside { GROUPS[i].to_string() } else { format!("{}  {}", GROUPS[i], fmt::bytes(d.groups[i])) };
            let sw = width(&p, &s, font(12.0)) + 34.0;
            if lx + sw > r.max.x && lx > r.min.x {
                lx = r.min.x;
                ly += 19.0;
            }
            p.rect_filled(Rect::from_center_size(pos2(lx + 5.0, ly), vec2(10.0, 10.0)), 3, t.groups[i]);
            text(&p, pos2(lx + 16.0, ly), Align2::LEFT_CENTER, s, font(12.0), t.dim);
            lx += sw;
        }
        ly + 10.0
    }

    #[allow(clippy::too_many_arguments)]
    fn ranked(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        list: &[Item],
        total: u64,
        hovered: Option<usize>,
        now: &mut Option<usize>,
        root: &std::path::Path,
        rel: &[Box<OsStr>],
    ) {
        let t = self.t;
        const H: f32 = 42.0;
        let most = list[0].size.max(1);
        ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
            egui::ScrollArea::vertical().id_salt(("ranked", rel)).auto_shrink(false).show_viewport(ui, |ui, view| {
                ui.set_height(list.len() as f32 * H);
                let top = ui.max_rect().min;
                let w = ui.available_width() - 8.0;
                let from = (view.min.y / H).floor().max(0.0) as usize;
                let to = ((view.max.y / H).ceil() as usize).min(list.len());
                for (k, it) in list.iter().enumerate().take(to).skip(from) {
                    let c = Rect::from_min_size(top + vec2(0.0, k as f32 * H), vec2(w, H - 2.0));
                    let resp = ui.interact(c, ui.scope_id().with(k), Sense::click());
                    named(&resp, &format!("{}, {}", it.name(), fmt::bytes(it.size)));
                    let p = ui.painter();
                    if resp.hovered() {
                        *now = Some(k);
                    }
                    if resp.hovered() || hovered == Some(k) || resp.has_focus() {
                        p.rect_filled(c, 7, t.hover);
                    }
                    let icon = Rect::from_center_size(pos2(c.min.x + 18.0, c.min.y + 14.0), vec2(17.0, 17.0));
                    match &it.what {
                        What::Dir(_) => self.name_icon(p, icon, Class::Folder, "", 0, 1.0),
                        What::File(n, class) => self.name_icon(p, icon, *class, &n.to_string_lossy(), 0, 1.0),
                        What::Rest(_) => {
                            text(p, icon.center(), Align2::CENTER_CENTER, ph::DOTS_THREE, font(16.0), t.dim);
                        }
                    }
                    let x = icon.max.x + 8.0;
                    let n = text(
                        p,
                        pos2(c.max.x - 8.0, icon.center().y),
                        Align2::RIGHT_CENTER,
                        fmt::bytes(it.size),
                        font(12.5),
                        t.text,
                    );
                    let name = if it.unreadable { format!("{} {}", ph::LOCK, it.name()) } else { it.name() };
                    elided(p, pos2(x, icon.center().y), n.min.x - x - 8.0, &name, font(13.0), t.text);
                    // Every bar starts at the same line and shares one scale.
                    let full = if it.size > 0 { c.max.x - 8.0 - x } else { 0.0 };
                    let len = (full * (it.size as f64 / most as f64) as f32).max(2.0f32.min(full));
                    p.rect_filled(
                        Rect::from_min_size(pos2(x, c.max.y - 11.0), vec2(len, 5.0)),
                        CornerRadius { nw: 0, sw: 0, ne: 3, se: 3 },
                        t.accent,
                    );
                    let tip = format!(
                        "{}\n{} · {:.1}% of this folder",
                        it.name(),
                        fmt::bytes(it.size),
                        it.size as f64 / total.max(1) as f64 * 100.0
                    );
                    let resp = resp.on_hover_text_at_pointer(tip);
                    self.tile_events(&resp, it, root, rel);
                }
            });
        });
    }

    fn tile_events(&mut self, resp: &egui::Response, it: &Item, root: &std::path::Path, rel: &[Box<OsStr>]) {
        let path = |n: &OsStr| rel.iter().fold(root.to_path_buf(), |p, n| p.join(&**n)).join(n);
        match &it.what {
            What::Dir(n) => {
                if resp.clicked() {
                    let mut rel = rel.to_vec();
                    rel.push(n.clone());
                    self.actions.push(Action::Go(Loc::Space { root: root.into(), rel }));
                }
            }
            What::File(n, _) => {
                if resp.double_clicked() {
                    self.actions.push(Action::GoSelect(path(n)));
                }
            }
            What::Rest(_) => {
                if resp.clicked() {
                    self.actions
                        .push(Action::Go(Loc::Folder(rel.iter().fold(root.to_path_buf(), |p, n| p.join(&**n)))));
                }
                return;
            }
        }
        let (What::Dir(n) | What::File(n, _)) = &it.what else { return };
        let p = path(n);
        resp.context_menu(|ui| {
            let mut pick = |ui: &mut Ui, s: String, a: Action| {
                let r = ui.button(&s);
                named(&r, super::menus::plain(&s));
                if r.clicked() {
                    self.actions.push(a);
                    ui.close();
                }
            };
            if matches!(it.what, What::Dir(_)) {
                pick(ui, format!("{}  Open folder", ph::FOLDER_OPEN), Action::Go(Loc::Folder(p.clone())));
            }
            pick(ui, format!("{}  Show in its folder", ph::FOLDER), Action::GoSelect(p.clone()));
            pick(ui, format!("{}  Copy path", ph::COPY), Action::CopyText(p.to_string_lossy().into_owned()));
            ui.separator();
            let r = ui.button(format!("{}  Move to Trash", ph::TRASH));
            named(&r, "Move to Trash");
            if r.clicked() {
                self.actions.push(Action::Trash(vec![p.clone()]));
                self.remeasure = true;
                ui.close();
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn treemap(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        dir: &Dir,
        list: &[Item],
        hovered: Option<usize>,
        now: &mut Option<usize>,
        root: &std::path::Path,
        rel: &[Box<OsStr>],
    ) {
        let t = self.t;
        // Tiles too small to see are left to the list.
        let n = list.iter().take(160).filter(|i| i.size > 0).count();
        let sizes: Vec<f64> = list[..n].iter().map(|i| i.size as f64).collect();
        let area = |q: &[f32; 4]| Rect::from_min_size(pos2(q[0], q[1]), vec2(q[2], q[3]));
        let p = ui.painter().with_clip_rect(r.expand(2.0));
        let gap = 1.0;
        for (k, q) in squarify(&sizes, [r.min.x, r.min.y, r.width(), r.height()]).iter().enumerate() {
            let cell = area(q).shrink(gap);
            if cell.width() < 1.5 || cell.height() < 1.5 {
                continue;
            }
            let it = &list[k];
            let resp = ui.interact(cell, ui.scope_id().with(("tile", k)), BACK);
            if resp.hovered() {
                *now = Some(k);
            }
            let inner = match &it.what {
                What::Dir(name) => dir.dirs.iter().find(|d| d.name == *name),
                _ => None,
            };
            let round = CornerRadius::same(4.0f32.min(cell.width().min(cell.height()) / 3.0) as u8);
            let label = |p: &egui::Painter, c: Rect, s: &str, size: Option<u64>, on: Color32, strong: bool| {
                if c.width() < 38.0 || c.height() < 16.0 {
                    return;
                }
                let ink = t.ink_on(on);
                let f = if strong { bold(12.0) } else { font(11.0) };
                elided(p, pos2(c.min.x + 6.0, c.min.y + 10.0), c.width() - 10.0, s, f, ink);
                if let Some(b) = size.filter(|_| c.height() > 32.0) {
                    elided(p, pos2(c.min.x + 6.0, c.min.y + 24.0), c.width() - 10.0, &fmt::bytes(b), font(11.0), ink);
                }
            };
            match inner.filter(|_| cell.width() > 54.0 && cell.height() > 46.0) {
                Some(d) => {
                    p.rect_filled(cell, round, t.tiles[0]);
                    let title = format!("{}  {}", it.name(), fmt::bytes(it.size));
                    label(&p, Rect::from_min_size(cell.min, vec2(cell.width(), 20.0)), &title, None, t.tiles[0], true);
                    let sub = items(d);
                    let sub: Vec<&Item> = sub.iter().filter(|i| i.size > 0).take(60).collect();
                    let sizes: Vec<f64> = sub.iter().map(|i| i.size as f64).collect();
                    let body = Rect::from_min_max(cell.min + vec2(3.0, 20.0), cell.max - vec2(3.0, 3.0));
                    for (it, q) in
                        sub.iter().zip(squarify(&sizes, [body.min.x, body.min.y, body.width(), body.height()]))
                    {
                        let c = area(&q).shrink(gap);
                        if c.width() < 1.0 || c.height() < 1.0 {
                            continue;
                        }
                        let fill = if matches!(it.what, What::Dir(_)) { t.tiles[1] } else { t.tiles[2] };
                        p.rect_filled(c, 2, fill);
                        label(&p, c, &it.name(), Some(it.size), fill, false);
                    }
                }
                None => {
                    let fill = if matches!(it.what, What::Dir(_)) { t.tiles[1] } else { t.tiles[2] };
                    p.rect_filled(cell, round, fill);
                    label(&p, cell, &it.name(), Some(it.size), fill, false);
                }
            }
            if resp.hovered() || hovered == Some(k) {
                p.rect_stroke(cell, round, Stroke::new(2.0, t.text), StrokeKind::Inside);
            }
            let kind = match &it.what {
                What::Dir(_) => "Click to look inside",
                What::File(..) => "Double-click to show the file",
                What::Rest(_) => "Click to open the folder",
            };
            let share = it.size as f64 / dir.size.max(1) as f64 * 100.0;
            let resp =
                resp.on_hover_text_at_pointer(format!("{}\n{} · {share:.1}%\n{kind}", it.name(), fmt::bytes(it.size)));
            self.tile_events(&resp, it, root, rel);
        }
    }
}
