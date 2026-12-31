//! The left side: the usual folders, pinned folders, bookmarks and every device
//! with what is on it. Each part folds away, and stays that way next time.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Align2, DragAndDrop, Pos2, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use egui_phosphor::regular as ph;

use super::overview::can_unmount;
use super::theme::{BACK, arrow, bold, elided, font, level, meter, named, paint_icon_button, text};
use super::{Action, App, DragPlace, Dragged, Loc, icons};
use crate::core::drives::{Bus, Disk, Role, Volume};
use crate::core::places::{self, Kind};
use crate::core::servers::Login;
use crate::core::{fmt, thumbs};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    /// Kept by Platter alone.
    Pinned,
    /// Shared with the desktop's other programs.
    Bookmarks,
}

impl Section {
    fn key(self) -> &'static str {
        if self == Self::Pinned { "pinned" } else { "bookmarks" }
    }
}

/// What was let go in a section.
pub enum Placed {
    Folders(Vec<PathBuf>),
    /// Something already in that section, moving to another line.
    Again(String),
}

struct Line {
    name: String,
    path: Option<PathBuf>,
    uri: String,
    missing: bool,
}

/// The tree of folders.
#[derive(Default)]
pub struct Tree {
    /// The ones that are unfolded.
    pub open: HashSet<PathBuf>,
    /// The folder it has been unfolded for.
    at: Option<PathBuf>,
    /// That one is still to be brought into view.
    show: bool,
}

/// Unlike the other parts it is folded away at first.
const FOLDERS: &str = "folders";

/// Where the picture and the name of a line go.
const ICON: f32 = 19.0;
const NAME: f32 = 36.0;
/// This much of the right side belongs to the edge that can be pulled. The scroll
/// bar is beside it, and ends where the lines do.
pub(super) const EDGE: f32 = 3.0;
const BAR: f32 = 5.0;
/// Where the branch of a volume ends and its line begins.
const TREE: f32 = 30.0;

/// Say more about a line of the sidebar, next to it: below, it would cover the
/// lines one is about to go to.
fn beside(line: &Response, tip: impl Into<egui::WidgetText>) {
    let mut t = egui::Tooltip::for_enabled(line);
    use egui::RectAlign as At;
    t.popup = t.popup.align(At::RIGHT).align_alternatives(&[At::RIGHT_END, At::RIGHT_START]);
    t.show(|ui| {
        ui.label(tip);
    });
}

impl App {
    pub(super) fn sidebar(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
        // In line with the toolbar. Further down it is a list, and no title bar.
        let top = ui.max_rect().with_max_y(ui.max_rect().min.y + 50.0);
        let top = ui.interact(top, ui.scope_id().with("empty"), BACK);
        self.title_bar(ui, &top);
        let left = self.desktop.buttons.0.clone();
        if self.cfg.own_frame && !left.is_empty() {
            // The buttons of the window sit above the list, in line with the
            // toolbar.
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
            self.window_buttons(ui, r.min.x + 12.0, &left, false, r.min.y + 25.0);
        }
        // The first line stays beside the toolbar. The others scroll below it, and
        // not through the title bar and the round corner of the window.
        ui.add_space(12.0);
        let here = self.tab().loc.clone();
        let r = self.side_line(ui, "overview", 0.0, "Overview", here == Loc::Overview, false);
        self.side_glyph(ui, &r, ph::CHART_DONUT, here == Loc::Overview);
        self.side_events(ui, &r, Loc::Overview);
        r.context_menu(|ui| self.place_menu(ui, &Loc::Overview));
        beside(&r, "Every drive, and how full it is");
        // As far down as the toolbar goes.
        ui.add_space(8.0);
        let line = ui.cursor().min.y;

        let scroll = &mut ui.spacing_mut().scroll;
        (scroll.bar_width, scroll.bar_outer_margin) = (BAR, EDGE);
        let list = egui::ScrollArea::vertical().id_salt("sidebar").auto_shrink(false).show(ui, |ui| {
            if self.side_head(ui, "places", "Places") {
                for p in self.places.clone() {
                    let on = here.folder() == Some(&p.path);
                    let r = self.side_line(ui, ("place", &p.path), 0.0, &p.name, on, false);
                    self.side_place(ui, &r, Some(p.kind), ph::FOLDER, on, 1.0);
                    let tip = p.path.display().to_string();
                    let to = Loc::Folder(p.path);
                    self.side_events(ui, &r, to.clone());
                    r.context_menu(|ui| self.place_menu(ui, &to));
                    beside(&r, tip);
                }
                let on = here == Loc::Recent;
                let r = self.side_line(ui, "recent", 0.0, "Recent", on, false);
                self.side_recent(ui, &r, on);
                self.side_events(ui, &r, Loc::Recent);
                r.context_menu(|ui| self.place_menu(ui, &Loc::Recent));
                beside(&r, "The files you used last, here and in other programs");
                let on = here == Loc::Trash;
                let r = self.side_line(ui, "trash", 0.0, "Trash", on, false);
                self.side_trash(ui, &r, on);
                self.side_events(ui, &r, Loc::Trash);
                r.context_menu(|ui| self.place_menu(ui, &Loc::Trash));
                beside(&r, "What you deleted. It can be put back until you empty the Trash.");
            }
            self.side_tree(ui, &here);
            self.side_kept(ui, Section::Pinned, "Pinned", &here);
            self.side_kept(ui, Section::Bookmarks, "Bookmarks", &here);
            self.side_devices(ui, &here);
            ui.add_space(12.0);
            // While dragging, the list moves along at its upper and lower end.
            let r = ui.clip_rect();
            if DragAndDrop::has_any_payload(ui.ctx())
                && let Some(p) = ui.ctx().pointer_interact_pos().filter(|p| r.contains(*p))
            {
                let by = if p.y < r.min.y + 24.0 {
                    6.0
                } else if p.y > r.max.y - 24.0 {
                    -6.0
                } else {
                    0.0
                };
                if by != 0.0 {
                    ui.scroll_with_delta(vec2(0.0, by));
                    ui.ctx().request_repaint();
                }
            }
        });
        if list.state.clamped_offset().y > 0.5 {
            // Something is hidden above.
            ui.painter().hline(ui.max_rect().x_range(), line, Stroke::new(1.0, self.t.seam()));
        }
    }

    // --------------------------------------------------------------- pieces

    /// The name of a part, which folds and unfolds it. True if it is open.
    fn side_head(&mut self, ui: &mut Ui, key: &str, name: &str) -> bool {
        ui.add_space(8.0);
        let t = self.t;
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 27.0), Sense::click());
        let open = if key == FOLDERS { self.cfg.tree } else { !self.cfg.closed.contains(key) };
        let r = r.shrink2(vec2(8.0, 0.0));
        if resp.hovered() || resp.has_focus() {
            ui.painter().rect_filled(r, 7, t.hover);
        }
        let col = if resp.hovered() { t.dim } else { t.faint };
        text(ui.painter(), pos2(r.min.x + 10.0, r.center().y), Align2::LEFT_CENTER, name, bold(11.5), col);
        arrow(ui.painter(), pos2(r.max.x - 15.0, r.center().y), open, col);
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                true,
                format!("{name}, {}", if open { "shown" } else { "folded away" }),
            )
        });
        if resp.clicked() {
            self.fold(key);
        }
        open
    }

    fn fold(&mut self, key: &str) {
        if key == FOLDERS {
            self.cfg.tree = !self.cfg.tree;
            // Unfold it for the folder that is open then.
            self.tree.at = None;
        } else if !self.cfg.closed.remove(key) {
            self.cfg.closed.insert(key.into());
        }
    }

    fn side_back(&self, ui: &Ui, r: Rect, resp: &Response, on: bool) {
        let dropping = resp.dnd_hover_payload::<Dragged>().is_some();
        if on || dropping {
            ui.painter().rect_filled(r, 7, self.t.accent_soft);
        } else if resp.hovered() || resp.has_focus() || (resp.contains_pointer() && !ui.ctx().egui_is_using_pointer()) {
            // Also while pointing at a button on it.
            ui.painter().rect_filled(r, 7, self.t.hover);
        }
    }

    /// Room for a line that is known by what it stands for. By its place in the
    /// sidebar, a click or files let go would be for the next line if one above it
    /// came or went at that moment.
    fn side_room(ui: &mut Ui, key: impl egui::AsIdSalt, height: f32, sense: Sense) -> (Rect, Response) {
        let (_, r) = ui.allocate_space(vec2(ui.available_width(), height));
        let resp = ui.interact(r, ui.scope_id().with(key), sense);
        (r, resp)
    }

    /// One line with a name. The picture is painted on top of it afterwards.
    fn side_line(
        &mut self,
        ui: &mut Ui,
        key: impl egui::AsIdSalt,
        indent: f32,
        name: &str,
        on: bool,
        pale: bool,
    ) -> Response {
        let (r, resp) = Self::side_room(ui, key, 29.0, Sense::click_and_drag());
        let r = r.shrink2(vec2(8.0, 0.0));
        self.side_back(ui, r, &resp, on);
        let t = self.t;
        elided(
            ui.painter(),
            pos2(r.min.x + NAME + indent, r.center().y),
            r.width() - NAME - 8.0 - indent,
            name,
            font(13.0),
            if pale { t.dim } else { t.text },
        );
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, on, name));
        resp
    }

    fn side_glyph(&self, ui: &Ui, resp: &Response, glyph: &str, on: bool) {
        let c = pos2(resp.rect.min.x + 8.0 + ICON, resp.rect.center().y);
        text(ui.painter(), c, Align2::CENTER_CENTER, glyph, font(16.0), if on { self.t.accent } else { self.t.dim });
    }

    /// The picture of a folder: from the desktop's icons, or one of our own.
    fn side_place(&mut self, ui: &Ui, resp: &Response, kind: Option<Kind>, glyph: &'static str, on: bool, fade: f32) {
        let c = pos2(resp.rect.min.x + 8.0 + ICON, resp.rect.center().y);
        self.folder_picture(ui, c, kind, glyph, on, fade);
    }

    fn folder_picture(&mut self, ui: &Ui, c: Pos2, kind: Option<Kind>, glyph: &'static str, on: bool, fade: f32) {
        let at = Rect::from_center_size(c, vec2(18.0, 18.0));
        let p = ui.painter().clone();
        let painted = match kind {
            Some(k) => self.place_icon(&p, at, k, fade),
            None => {
                self.cfg.icons != crate::core::config::Icons::Own
                    && self.sys.paint_folder(&p, at, "folder", || vec!["folder".into()], fade)
            }
        };
        if !painted {
            let ink = if on || self.cfg.tint { self.t.accent } else { self.t.dim };
            text(&p, c, Align2::CENTER_CENTER, kind.map_or(glyph, icons::place_glyph), font(16.0), ink);
        }
    }

    /// Icon themes show the recent files as a folder with a clock on it, so it has the
    /// colour of the folders.
    fn side_recent(&mut self, ui: &Ui, resp: &Response, on: bool) {
        let c = pos2(resp.rect.min.x + 8.0 + ICON, resp.rect.center().y);
        let at = Rect::from_center_size(c, vec2(18.0, 18.0));
        let p = ui.painter().clone();
        if self.cfg.icons == crate::core::config::Icons::Own
            || !self.sys.paint_folder(&p, at, "recent", || vec!["folder-recent".into()], 1.0)
        {
            self.side_glyph(ui, resp, ph::CLOCK_COUNTER_CLOCKWISE, on || self.cfg.tint);
        }
    }

    fn side_trash(&mut self, ui: &Ui, resp: &Response, on: bool) {
        let at = Rect::from_center_size(pos2(resp.rect.min.x + 8.0 + ICON, resp.rect.center().y), vec2(18.0, 18.0));
        let p = ui.painter().clone();
        if self.cfg.icons == crate::core::config::Icons::Own
            || !self.sys.paint(&p, at, "trash", || vec!["user-trash".into()], 1.0)
        {
            self.side_glyph(ui, resp, ph::TRASH, on || self.cfg.tint);
        }
    }

    fn side_events(&mut self, ui: &Ui, resp: &Response, loc: Loc) {
        if let Some(files) = resp.dnd_release_payload::<Dragged>() {
            match &loc {
                Loc::Folder(p) => self.actions.push(Action::Drop { items: files.items.clone(), to: p.clone() }),
                Loc::Trash => self.actions.push(Action::Trash(files.items.clone())),
                _ => {}
            }
        }
        if let (true, Loc::Folder(p)) = (resp.drag_started_by(egui::PointerButton::Primary), &loc) {
            resp.dnd_set_drag_payload(DragPlace {
                name: self.name_of(p),
                uri: thumbs::uri(p),
                path: Some(p.clone()),
                from: None,
            });
        }
        if resp.middle_clicked() || (resp.clicked() && ui.input(|i| i.modifiers.command)) {
            self.actions.push(Action::NewTab(loc));
        } else if resp.clicked() {
            self.actions.push(Action::Go(loc));
        }
    }

    fn place_menu(&mut self, ui: &mut Ui, loc: &Loc) {
        ui.set_min_width(190.0);
        self.pick(ui, ph::FOLDER_OPEN, "Open", "", Action::Go(loc.clone()));
        self.pick(ui, ph::PLUS, "Open in new tab", "", Action::NewTab(loc.clone()));
        match loc {
            Loc::Folder(p) => {
                self.pick(ui, ph::TERMINAL_WINDOW, "Open in terminal", "", Action::Terminal(p.clone()));
                ui.separator();
                self.keep_lines(ui, p, "");
                ui.separator();
                self.pick(ui, ph::INFO, "Properties", "", Action::Properties(vec![p.clone()]));
            }
            Loc::Trash => self.pick(ui, ph::TRASH, "Empty Trash…", "", Action::AskEmptyTrash),
            _ => {}
        }
    }

    // ------------------------------------------------------------ the folders

    /// The folders inside each other, from Home and from the drive that is
    /// open, unfolded down to the folder one is in.
    fn side_tree(&mut self, ui: &mut Ui, here: &Loc) {
        if !self.side_head(ui, FOLDERS, "Folders") {
            return;
        }
        let home = places::home();
        let at = here.folder().unwrap_or(&home).to_path_buf();
        let chain: Vec<PathBuf> = self.crumbs(&at).into_iter().map(|c| c.1).collect();
        if self.tree.at.as_ref() != Some(&at) {
            self.tree.open.insert(home.clone());
            self.tree.open.insert(chain[0].clone());
            self.tree.open.extend(chain[..chain.len() - 1].iter().cloned());
            self.tree.show = here.folder().is_some();
            self.tree.at = Some(at);
        }
        // What is still being read above it would push it out of view again.
        let read = |p: &PathBuf| self.columns.get(p).is_some_and(|c| c.folders.is_some());
        let settled = read(&home) && chain[..chain.len() - 1].iter().all(read);
        self.folder_line(ui, here, &chain, home.clone(), 0);
        if chain[0] != home {
            self.folder_line(ui, here, &chain, chain[0].clone(), 0);
        }
        self.tree.show &= !settled;
    }

    fn folder_line(&mut self, ui: &mut Ui, here: &Loc, chain: &[PathBuf], path: PathBuf, depth: usize) {
        let t = self.t;
        let on = here.folder() == Some(&path);
        let open = self.tree.open.contains(&path);
        let size = vec2(ui.available_width(), 27.0);
        let seen = ui.is_rect_visible(Rect::from_min_size(ui.cursor().min, size));
        let show = on && self.tree.show;
        if seen || show {
            let (full, resp) = Self::side_room(ui, ("tree", &path), size.y, Sense::click_and_drag());
            let r = full.shrink2(vec2(8.0, 0.0));
            self.side_back(ui, r, &resp, on);
            // Deep down the names would have no room left.
            let x = r.min.x + (depth as f32 * 12.0).min(r.width() * 0.45);
            let name = self.name_of(&path);
            let kind = self.places.iter().find(|p| p.path == path).map(|p| p.kind);
            self.folder_picture(ui, pos2(x + 29.0, r.center().y), kind, ph::FOLDER, on, 1.0);
            let left = x + 44.0;
            let end = elided(ui.painter(), pos2(left, r.center().y), r.max.x - 8.0 - left, &name, font(13.0), t.text);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, on, &name));
            let to = Loc::Folder(path.clone());
            self.side_events(ui, &resp, to.clone());
            resp.context_menu(|ui| self.place_menu(ui, &to));
            // Only where the name does not say it all.
            if end.max.x > r.max.x - 14.0 {
                beside(&resp, path.display().to_string());
            }
            let c = Rect::from_center_size(pos2(x + 10.0, r.center().y), vec2(20.0, 25.0));
            let q = ui.interact(c, ui.scope_id().with(("unfold", &path)), Sense::click());
            named(&q, &format!("{} {name} in the tree", if open { "Fold away" } else { "Unfold" }));
            arrow(ui.painter(), c.center(), open, if q.hovered() || q.has_focus() { t.accent } else { t.dim });
            if q.clicked() && !self.tree.open.remove(&path) {
                self.tree.open.insert(path.clone());
            }
            if show {
                ui.scroll_to_rect_animation(full, None, egui::style::ScrollAnimation::none());
            }
        } else {
            ui.allocate_space(size);
        }
        if !open {
            return;
        }
        self.request_column(&path);
        // The way to the open folder is there from the start, and also if a
        // part of it is hidden.
        let next = chain.iter().position(|c| *c == path).and_then(|k| chain.get(k + 1)).cloned();
        let column = self.columns.get(&path).map(|c| (c.listing.clone(), c.folders.clone()));
        let (l, folders) = column.unwrap_or_default();
        let folders = folders.as_deref();
        let name = |i: u32| l.entries[i as usize].file_name();
        let listed = next
            .as_deref()
            .and_then(Path::file_name)
            .is_none_or(|n| folders.is_some_and(|f| f.iter().any(|&i| name(i) == n)));
        if let Some(n) = next.filter(|_| !listed) {
            self.folder_line(ui, here, chain, n, depth + 1);
        } else if folders.is_some_and(|f| f.is_empty()) {
            let (r, resp) = ui.allocate_exact_size(size, Sense::hover());
            let x = r.min.x + 8.0 + ((depth + 1) as f32 * 12.0).min((r.width() - 16.0) * 0.45) + 20.0;
            let word = if l.error.is_some() { "Cannot be opened" } else { "No folders inside" };
            elided(ui.painter(), pos2(x, r.center().y), r.max.x - 16.0 - x, word, font(12.0), t.dim);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, word));
        }
        for &i in folders.into_iter().flatten() {
            self.folder_line(ui, here, chain, path.join(name(i)), depth + 1);
        }
    }

    // ----------------------------------------------------- pinned, bookmarks

    fn lines(&self, s: Section) -> Vec<Line> {
        match s {
            Section::Pinned => self
                .cfg
                .pinned
                .iter()
                .map(|p| Line {
                    name: self.name_of(p),
                    uri: thumbs::uri(p),
                    missing: self.missing.contains(p),
                    path: Some(p.clone()),
                })
                .collect(),
            Section::Bookmarks => self
                .bookmarks
                .iter()
                .map(|(b, there)| Line {
                    name: b.path.as_ref().filter(|_| b.label.is_none()).map_or_else(|| b.name(), |p| self.name_of(p)),
                    path: b.path.clone(),
                    uri: b.uri.clone(),
                    missing: !there,
                })
                .collect(),
        }
    }

    /// Is a folder being dragged, from anywhere? That is what can be kept here.
    fn folder_in_hand(ui: &Ui) -> bool {
        DragAndDrop::has_payload_of_type::<DragPlace>(ui.ctx())
            || DragAndDrop::payload::<Dragged>(ui.ctx()).is_some_and(|d| !d.folders.is_empty())
    }

    /// Between which lines a dragged folder would go if let go now: 0 above
    /// this one, 1 below it. `None` when it would go into the folder instead.
    fn gap(ui: &Ui, r: Rect) -> Option<usize> {
        if !Self::folder_in_hand(ui) || !ui.rect_contains_pointer(r) {
            return None;
        }
        let y = ui.ctx().pointer_interact_pos()?.y;
        // A line of the sidebar is never dropped into a folder.
        let edge = if DragAndDrop::has_payload_of_type::<DragPlace>(ui.ctx()) { r.height() / 2.0 } else { 7.5 };
        if y <= r.min.y + edge { Some(0) } else { (y >= r.max.y - edge).then_some(1) }
    }

    fn let_go(&mut self, ui: &Ui, s: Section, at: usize) {
        if !ui.input(|i| i.pointer.any_released()) {
            return;
        }
        // Taking it as the wrong type would throw it away, so look first.
        let what = if let Some(d) = DragAndDrop::payload::<DragPlace>(ui.ctx()) {
            DragAndDrop::clear_payload(ui.ctx());
            match (&d.path, d.from) {
                (_, Some(f)) if f == s => Placed::Again(d.uri.clone()),
                (Some(p), _) => Placed::Folders(vec![p.clone()]),
                _ => return,
            }
        } else if let Some(d) = DragAndDrop::take_payload::<Dragged>(ui.ctx()) {
            Placed::Folders(d.folders.clone())
        } else {
            return;
        };
        self.actions.push(Action::Place { section: s, at, what });
    }

    fn side_kept(&mut self, ui: &mut Ui, s: Section, title: &str, here: &Loc) {
        let t = self.t;
        let open = self.side_head(ui, s.key(), title);
        let lines = self.lines(s);
        let hand = Self::folder_in_hand(ui);
        let head = Rect::from_min_size(
            pos2(ui.max_rect().min.x + 8.0, ui.cursor().min.y - 28.0),
            vec2(ui.available_width() - 16.0, 27.0),
        );
        if hand && ui.rect_contains_pointer(head) {
            ui.painter().rect_stroke(head, 7, Stroke::new(1.5, t.accent), egui::StrokeKind::Inside);
            self.let_go(ui, s, lines.len());
        }
        if !open {
            return;
        }
        for (k, l) in lines.iter().enumerate() {
            let on = l.path.is_some() && here.folder() == l.path.as_deref();
            // The same place can have been kept twice.
            let again = lines[..k].iter().filter(|o| o.uri == l.uri).count();
            let r = self.side_line(ui, (title, &l.uri, again), 0.0, &l.name, on, l.missing);
            let kind = l.path.as_ref().and_then(|p| self.places.iter().find(|q| q.path == *p)).map(|p| p.kind);
            if l.path.is_none() {
                self.side_glyph(ui, &r, ph::GLOBE, on);
            } else {
                let glyph = if s == Section::Pinned { ph::PUSH_PIN } else { ph::BOOKMARK_SIMPLE };
                self.side_place(ui, &r, kind, glyph, on, if l.missing { 0.45 } else { 1.0 });
            }
            if let Some(g) = Self::gap(ui, r.rect) {
                let y = if g == 0 { r.rect.min.y } else { r.rect.max.y };
                ui.painter().hline(r.rect.min.x + 10.0..=r.rect.max.x - 10.0, y, Stroke::new(2.0, t.accent));
                self.let_go(ui, s, k + g);
            }
            match &l.path {
                Some(p) => self.side_events(ui, &r, Loc::Folder(p.clone())),
                None if r.clicked() => self.actions.push(Action::OpenUri(l.uri.clone())),
                None => {}
            }
            if r.drag_started_by(egui::PointerButton::Primary) {
                r.dnd_set_drag_payload(DragPlace {
                    name: l.name.clone(),
                    uri: l.uri.clone(),
                    path: l.path.clone(),
                    from: Some(s),
                });
            }
            r.context_menu(|ui| self.kept_menu(ui, s, l));
            let tip = match &l.path {
                Some(p) if l.missing => format!("{}\nNot there right now", p.display()),
                Some(p) => p.display().to_string(),
                None => format!("{}\nOn a server: opens in your desktop's own file manager", l.uri),
            };
            beside(&r, tip);
        }
        if hand || lines.is_empty() {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
            let r = r.shrink2(vec2(12.0, 2.0));
            let over = hand && ui.rect_contains_pointer(r);
            let say = match (hand, s) {
                (true, Section::Pinned) => "Drop here to pin",
                (true, _) => "Drop here to bookmark",
                _ => "Drag a folder here",
            };
            if hand {
                ui.painter().rect(
                    r,
                    7,
                    if over { t.accent_soft } else { egui::Color32::TRANSPARENT },
                    Stroke::new(1.0, if over { t.accent } else { t.line }),
                    egui::StrokeKind::Inside,
                );
            }
            elided(
                ui.painter(),
                pos2(r.min.x + if hand { 12.0 } else { 6.0 }, r.center().y),
                r.width() - 14.0,
                say,
                font(12.0),
                if over { t.text } else { t.dim },
            );
            if over {
                self.let_go(ui, s, lines.len());
            }
            if !hand {
                beside(
                    &resp,
                    match s {
                        Section::Pinned => {
                            "Kept by Platter only. You can also right-click a folder and choose “Pin to sidebar”."
                        }
                        Section::Bookmarks => {
                            "Shared with your desktop's other programs. You can also press Ctrl+D in a folder."
                        }
                    },
                );
            }
        }
    }

    fn kept_menu(&mut self, ui: &mut Ui, s: Section, l: &Line) {
        ui.set_min_width(190.0);
        match &l.path {
            Some(p) => {
                self.pick(ui, ph::FOLDER_OPEN, "Open", "", Action::Go(Loc::Folder(p.clone())));
                self.pick(ui, ph::PLUS, "Open in new tab", "", Action::NewTab(Loc::Folder(p.clone())));
                self.pick(ui, ph::TERMINAL_WINDOW, "Open in terminal", "", Action::Terminal(p.clone()));
                ui.separator();
                if s == Section::Bookmarks {
                    self.pick(
                        ui,
                        ph::PENCIL_SIMPLE,
                        "Change the name…",
                        "",
                        Action::LabelBookmark(l.uri.clone(), l.name.clone()),
                    );
                }
                // The keys are for the folder that is open, not for this one.
                self.keep_lines(ui, p, "");
                ui.separator();
                self.pick(ui, ph::INFO, "Properties", "", Action::Properties(vec![p.clone()]));
            }
            None => {
                self.pick(ui, ph::GLOBE, "Open", "", Action::OpenUri(l.uri.clone()));
                self.pick(
                    ui,
                    ph::PENCIL_SIMPLE,
                    "Change the name…",
                    "",
                    Action::LabelBookmark(l.uri.clone(), l.name.clone()),
                );
                self.pick(ui, ph::BOOKMARK_SIMPLE, "Remove bookmark", "", Action::Unplace(s, l.uri.clone()));
            }
        }
    }

    // -------------------------------------------------------------- devices

    fn side_devices(&mut self, ui: &mut Ui, here: &Loc) {
        let disks = self.snapshot();
        // Highlight only the innermost drive that holds this folder, and only
        // if no other line stands for it already.
        let at: Option<PathBuf> = here.folder().map(Path::to_path_buf).or_else(|| here.space_path());
        let listed = at.as_ref().is_some_and(|f| {
            self.places.iter().any(|p| p.path == *f)
                || self.cfg.pinned.contains(f)
                || self.bookmarks.iter().any(|b| b.0.path.as_ref() == Some(f))
        });
        let current = at.filter(|_| !listed).and_then(|p| self.volume_of(&disks, &p).map(|(_, v)| v.dev.clone()));
        let (net, local): (Vec<&Disk>, Vec<&Disk>) = disks.iter().partition(|d| d.bus == Bus::Network);
        if self.side_head(ui, "devices", "Devices") {
            for d in local {
                self.side_device(ui, d, current.as_deref());
            }
        }
        if self.side_head(ui, "network", "Network") {
            for d in net {
                for v in &d.volumes {
                    self.side_volume(ui, d, v, current.as_deref(), None);
                }
            }
            self.side_connect(ui);
        }
    }

    fn side_connect(&mut self, ui: &mut Ui) {
        const NAMED: &str = "Connect to a server…";
        let t = self.t;
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 29.0), Sense::click());
        let r = r.shrink2(vec2(8.0, 0.0));
        self.side_back(ui, r, &resp, false);
        let y = r.center().y;
        text(ui.painter(), pos2(r.min.x + ICON, y), Align2::CENTER_CENTER, ph::PLUS, font(14.0), t.dim);
        elided(ui.painter(), pos2(r.min.x + NAME, y), r.width() - NAME, NAMED, font(13.0), t.dim);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, NAMED));
        if resp.clicked() {
            self.actions.push(Action::Connect(Login::default()));
        }
        beside(&resp, "SFTP (SSH), Windows shares, FTP, WebDAV, NFS");
    }

    /// A drive by its own name, with what is on it below.
    fn side_device(&mut self, ui: &mut Ui, d: &Disk, current: Option<&str>) {
        let t = self.t;
        let volumes: Vec<&Volume> = d.data_volumes().filter(|v| matches!(v.role, Role::Data | Role::Locked)).collect();
        let key = format!("dev {}", d.model);
        let open = !self.cfg.closed.contains(&key);
        let inside = volumes.iter().any(|v| current == Some(&v.dev));
        let (r, resp) = Self::side_room(ui, ("drive", &d.id), 31.0, Sense::click());
        let r = r.shrink2(vec2(8.0, 0.0));
        // Folded away, the drive stands for everything on it.
        self.side_back(ui, r, &resp, inside && !open);
        let p = ui.painter().clone();
        let y = r.center().y;
        if open {
            // The trunk of the tree comes out from behind the drive.
            let x = p.round_to_pixel_center(r.min.x + ICON);
            p.vline(x, y..=r.max.y + ui.spacing().item_spacing.y, self.tree_line());
        }
        icons::drive(&p, Rect::from_center_size(pos2(r.min.x + ICON, y), vec2(20.0, 20.0)), t, d.form());
        let mut end = r.max.x - 6.0;
        arrow(&p, pos2(r.max.x - 15.0, y), open, if resp.hovered() { t.text } else { t.dim });
        end -= 20.0;
        if d.external() {
            let b = Rect::from_center_size(pos2(end - 12.0, y), vec2(24.0, 24.0));
            let busy = self.busy.contains(&d.id);
            let q = ui
                .interact(b, ui.scope_id().with(("eject", &d.id)), Sense::click())
                .on_hover_text("Eject so it can be unplugged");
            named(&q, &format!("Eject {}", d.model));
            paint_icon_button(ui, t, b, ph::EJECT, &q, !busy, false);
            if q.clicked() && !busy {
                self.actions.push(Action::Eject(d.clone()));
            }
            end -= 28.0;
        }
        if !open && let Some((_, free)) = d.totals() {
            end = text(&p, pos2(end, y), Align2::RIGHT_CENTER, format!("{} free", fmt::bytes(free)), font(11.0), t.dim)
                .min
                .x
                - 6.0;
        }
        elided(&p, pos2(r.min.x + NAME, y), end - r.min.x - NAME, &d.model, bold(12.5), t.text);
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                true,
                format!("{}, {}", d.model, if open { "shown" } else { "folded away" }),
            )
        });
        if resp.clicked() {
            self.fold(&key);
        }
        beside(&resp, format!("{}\n{}, {}", d.model, d.kind(), fmt::bytes(d.size)));
        if open {
            for (k, v) in volumes.iter().enumerate() {
                self.side_volume(ui, d, v, current, Some(k + 1 == volumes.len()));
            }
            if volumes.is_empty() {
                let r = self.side_line(ui, ("nothing", &d.id), TREE + 8.0 - NAME, "Nothing to open", false, true);
                self.branch(ui, r.rect.shrink2(vec2(8.0, 0.0)), r.rect.center().y, true);
                beside(&r, "This drive has no volume that can be opened.");
            }
        }
    }

    fn tree_line(&self) -> Stroke {
        Stroke::new(1.0, self.t.side.lerp_to_gamma(self.t.faint, 0.65))
    }

    /// The branch from a drive to the line `r`, and the trunk on to the next one
    /// unless this is the last.
    fn branch(&self, ui: &Ui, r: Rect, y: f32, last: bool) {
        let (p, s) = (ui.painter(), self.tree_line());
        let (x, y) = (p.round_to_pixel_center(r.min.x + ICON), p.round_to_pixel_center(y));
        const BEND: f32 = 6.0;
        if !last {
            p.vline(x, r.min.y..=r.max.y + ui.spacing().item_spacing.y, s);
        }
        let mut path = vec![pos2(x, if last { r.min.y } else { y - BEND })];
        path.extend((0..=6).map(|i| {
            let k = i as f32 / 6.0;
            pos2(x + BEND * k * k, y - BEND * (1.0 - k) * (1.0 - k))
        }));
        path.push(pos2(r.min.x + TREE - 1.0, y));
        p.line(path, s);
    }

    /// `tree` says if it is the last one on its drive. A network folder is on
    /// none that could be shown.
    fn side_volume(&mut self, ui: &mut Ui, d: &Disk, v: &Volume, current: Option<&str>, tree: Option<bool>) {
        let t = self.t;
        let on = current == Some(&v.dev);
        let used = v.usage.filter(|_| v.mount.is_some());
        let busy = self.busy.contains(&v.dev);
        let note = match (&v.mount, used) {
            (Some(_), _) if busy => "Unmounting…".into(),
            _ if busy => "Opening…".into(),
            (None, _) if v.role == Role::Locked => "Locked".into(),
            (None, _) => "Not mounted".into(),
            (_, Some(u)) => format!("{} free", fmt::bytes(u.free)),
            _ => String::new(),
        };
        let height = if used.is_some() { 40.0 } else { 29.0 };
        let (r, resp) = Self::side_room(ui, ("volume", &d.id, &v.dev), height, Sense::click_and_drag());
        let r = r.shrink2(vec2(8.0, 0.0));
        let y = r.min.y + if used.is_some() { 14.0 } else { 14.5 };
        let mut x = r.min.x + NAME;
        if let Some(last) = tree {
            // What is selected is marked beside the tree, not on top of it.
            self.side_back(ui, r.with_min_x(r.min.x + TREE), &resp, on);
            self.branch(ui, r, y, last);
            x = r.min.x + TREE + 8.0;
        } else {
            self.side_back(ui, r, &resp, on);
            icons::drive(
                ui.painter(),
                Rect::from_center_size(pos2(r.min.x + ICON, r.center().y), vec2(20.0, 20.0)),
                t,
                d.form(),
            );
        }
        let mut end = r.max.x - 10.0;
        let mut unmount = false;
        if tree.is_some() || can_unmount(d, v) {
            // Below the arrow of the drive. Every volume keeps that place free, so
            // that the bars of all of them can be compared.
            end = r.max.x - 30.0;
            if can_unmount(d, v) {
                let b = Rect::from_center_size(pos2(r.max.x - 15.0, r.center().y), vec2(24.0, 24.0));
                let q = ui.interact(b, ui.scope_id().with(("unmount", &v.dev)), Sense::click());
                q.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, !busy, format!("Unmount {}", v.name)));
                paint_icon_button(ui, t, b, ph::EJECT_SIMPLE, &q, !busy, false);
                unmount = q.clicked() && !busy;
                beside(&q, format!("Unmount {}", v.name));
            }
        }
        let p = ui.painter();
        let (track, pale) = t.on_selected();
        // The name comes first. How much is free is in the bar and the tip as well.
        let name = super::theme::width(p, &v.name, font(13.0));
        let fits = |s: &str| super::theme::width(p, s, font(11.0)) + name + 6.0 <= end - x;
        let short = used.map(|u| fmt::bytes(u.free)).unwrap_or_default();
        let said = match used {
            Some(_) if busy || fits(&note) => note.as_str(),
            Some(_) if fits(&short) => &short,
            Some(_) => "",
            None => &note,
        };
        let n = text(p, pos2(end, y), Align2::RIGHT_CENTER, said, font(11.0), if on { pale } else { t.dim });
        elided(
            p,
            pos2(x, y),
            n.min.x - x - if said.is_empty() { 0.0 } else { 6.0 },
            &v.name,
            font(13.0),
            if v.mount.is_some() { t.text } else { t.dim },
        );
        if let Some(u) = used {
            let bar = Rect::from_min_max(pos2(x, r.min.y + 28.0), pos2(end, r.min.y + 32.0));
            let (fill, usual) = t.meter(level(u.fraction()));
            meter(p, bar, u.fraction(), (fill, if on { track } else { usual }));
        }
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, on, format!("{}, {note}", v.name)));
        match &v.mount {
            Some(_) if unmount => self.actions.push(Action::Unmount(v.dev.clone())),
            Some(m) => self.side_events(ui, &resp, Loc::Folder(m.clone())),
            None if resp.clicked() => self.actions.push(super::overview::to_open(v)),
            None => {}
        }
        resp.context_menu(|ui| self.volume_menu(ui, d, v));
        let mut tip = v.name.clone();
        match &v.mount {
            Some(m) => tip += &format!("\n{}", m.display()),
            None if !busy && v.role == Role::Locked => tip += "\nEncrypted. Click to unlock it",
            None if !busy => tip += "\nClick to open it",
            None => {}
        }
        if let Some(u) = used {
            tip += &format!(
                "\n{} free of {}, {:.0} % full",
                fmt::bytes(u.free),
                fmt::bytes(u.total),
                u.fraction() * 100.0
            );
        }
        tip += &format!("\n{}  ·  {}", if v.fs.is_empty() { "Unknown format" } else { &v.fs }, v.dev);
        if v.read_only {
            tip += "  ·  can only be read";
        }
        beside(&resp, tip);
    }
}
