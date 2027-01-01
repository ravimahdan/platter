//! Lists of files, as rows, icons or columns. Only what is on screen is ever
//! laid out, so a folder with 100,000 files scrolls like one with ten.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{
    self, Align, Align2, CornerRadius, CursorIcon, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, TextEdit,
    Ui, UiBuilder, Vec2, pos2, vec2,
};
use egui_phosphor::regular as ph;

use super::theme::{
    BACK, arrow, bold, bottom_line, elided, figures, font, layout, left_line, named, place, primary, right_line,
    secondary, text,
};
use super::{Action, App, Dragged, Loc, Thumb, icons, is_media};
use crate::core::config::{Icons, View};
use crate::core::dates::{self, Days, Form, Slot};
use crate::core::kinds::{Class, describe, extension};
use crate::core::listing::{BROKEN, Entry, LINK, Listing, META, SortKey};
use crate::core::places::{self, Kind};
use crate::core::{fmt, icontheme, thumbs, users};

/// How far the contents of an opened folder are moved to the right.
const INDENT: f32 = 20.0;
/// From this size of the icons on, List and Columns show what is in a picture,
/// a video or a PDF. Smaller than this one could not make it out.
const PREVIEWS_FROM: f32 = 24.0;

/// A box drawn with the mouse to select what it touches.
pub struct Band {
    tab: u64,
    /// Measured from the top of the list, so it stays put while scrolling.
    from: Vec2,
    /// Selected before, and kept because Ctrl was held.
    keep: HashSet<u32>,
}

type Columns = Vec<(SortKey, f32)>;

/// Where the parts of a date go in a column of them, so that days are below
/// days and times below times.
pub(super) struct DateGrid {
    form: Form,
    days: Days,
    /// Each part from here to there.
    at: Vec<(Slot, f32, f32)>,
    pub width: f32,
}

const DATE_FONT: f32 = 12.5;

impl DateGrid {
    fn new(p: &Painter, form: Form) -> Self {
        let wide = |s: &str| super::theme::width(p, s, figures(DATE_FONT));
        let (mut at, mut x) = (Vec::with_capacity(6), 0.0f32);
        for (slot, all) in form.slots() {
            if x > 0.0 {
                x += match slot {
                    Slot::Time => 12.0,
                    Slot::Half => 4.0,
                    Slot::Month | Slot::Year => 5.0,
                    _ => 7.0,
                };
            }
            if slot == Slot::Time
                && let Some(w) = form.word()
            {
                x = x.max(wide(w) + 12.0);
            }
            let w = all.into_iter().map(wide).fold(0.0, f32::max);
            at.push((slot, x, x + w));
            x += w;
        }
        Self { form, days: Days::new(fmt::now()), at, width: x.max(form.word().map_or(0.0, wide)) }
    }

    /// Everything the user wants to see in a date, or as much as there is room
    /// for.
    fn fitting(p: &Painter, mut form: Form, room: f32) -> Self {
        loop {
            let g = Self::new(p, form);
            match form.shorter() {
                Some(f) if g.width > room => form = f,
                _ => return g,
            }
        }
    }

    fn paint(&self, p: &Painter, at: egui::Pos2, time: i64, c: egui::Color32) {
        if time == 0 {
            text(p, at, Align2::LEFT_CENTER, "—", font(DATE_FONT), c);
            return;
        }
        for (slot, s) in self.form.pieces(time, &self.days) {
            let (from, to) = self.at.iter().find(|a| a.0 == slot).map_or((0.0, 0.0), |a| (a.1, a.2));
            let (x, align) = if slot.right() { (to, Align2::RIGHT_CENTER) } else { (from, Align2::LEFT_CENTER) };
            text(p, at + vec2(x, 0.0), align, s, figures(DATE_FONT), c);
        }
    }
}

impl App {
    /// The height of a row in a list, which follows the size of the icons.
    pub(super) fn row(&self) -> f32 {
        self.folder_view().list_size.round() + 9.0
    }

    /// Is this one of the usual folders, which have an icon of their own?
    fn place_at(&self, dir: &Path, name: &OsStr) -> Option<Kind> {
        self.places.iter().find(|p| p.path.file_name() == Some(name) && p.path.parent() == Some(dir)).map(|p| p.kind)
    }

    /// The icon of a file or folder, from the desktop's theme or our own.
    pub(super) fn entry_icon(&mut self, p: &Painter, r: Rect, dir: Option<&Path>, e: &Entry, fade: f32) {
        if let Some(icon) = dir.and_then(|d| self.marked.get(d)).and_then(|m| m.get(e.file_name())).cloned()
            && self.sys.paint(p, r, &format!("mark:{icon}"), || vec![icon.clone()], fade)
        {
            return;
        }
        if e.is_dir()
            && let Some(k) = dir.and_then(|d| self.place_at(d, e.file_name()))
            && self.place_icon(p, r, k, fade)
        {
            return;
        }
        self.name_icon(p, r, e.class, &e.name, e.mode, fade);
    }

    pub(super) fn name_icon(&mut self, p: &Painter, r: Rect, class: Class, name: &str, mode: u16, fade: f32) {
        if self.cfg.icons != Icons::Own {
            let painted = if class == Class::Folder {
                self.sys.paint_folder(p, r, "folder", || vec!["folder".into()], fade)
            } else {
                let program = mode & 0o111 != 0;
                let key = match extension(name.as_bytes()) {
                    Some(x) => format!("file:{}", String::from_utf8_lossy(x).to_lowercase()),
                    None if program => "program".into(),
                    None => "plain".into(),
                };
                self.sys.paint(p, r, &key, || icontheme::names_for(Path::new(name), program), fade)
            };
            if painted {
                return;
            }
        }
        let mut p = p.clone();
        p.multiply_opacity(fade);
        let r = if r.width() > 40.0 { r.shrink(r.width() * 0.06) } else { r };
        icons::entry(&p, r, self.t, class, name, self.folder_colour());
    }

    pub(super) fn folder_colour(&self) -> egui::Color32 {
        if self.cfg.tint { self.t.accent } else { icons::class_color(Class::Folder) }
    }

    pub(super) fn place_icon(&mut self, p: &Painter, r: Rect, k: Kind, fade: f32) -> bool {
        self.cfg.icons != Icons::Own && self.sys.paint_folder(p, r, &format!("{k:?}"), || icons::place_names(k), fade)
    }

    pub(super) fn files_view(&mut self, ui: &mut Ui) {
        let loc = self.tab().loc.clone();
        if loc == Loc::Trash && !self.tab().listing.entries.is_empty() {
            self.trash_bar(ui);
        }
        let tab = self.tab();
        if let Some(e) = tab.listing.error.clone() {
            let help = match &loc {
                Loc::Folder(p) if e.contains("permission") && !self.is_root => {
                    Some(("Open as root…", Action::AsRoot(p.clone())))
                }
                _ => None,
            };
            return self.notice(ui, ph::LOCK, "Could not open this folder", &e, help);
        }
        if tab.rows.is_empty() {
            // Only mention waiting once there has been some.
            if let Some(since) = tab.loading {
                let shown = since.elapsed().as_millis() > 250;
                if shown {
                    let word =
                        if matches!(loc, Loc::Search { .. }) { "Searching…" } else { "Reading this folder…" };
                    self.notice(ui, ph::MAGNIFYING_GLASS, word, "", None);
                }
                return ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
            let filter = tab.filter.trim().to_string();
            if self.folder_view().view != View::Columns || !matches!(loc, Loc::Folder(_)) || !filter.is_empty() {
                let hidden = tab.listing.entries.len() as u64;
                match loc {
                    _ if !filter.is_empty() && matches!(loc, Loc::Folder(_)) => self.notice(
                        ui,
                        ph::MAGNIFYING_GLASS,
                        &format!("Nothing here is called “{filter}”"),
                        "Press Enter to search the folders inside too.",
                        Some(("Search inside folders", Action::SearchBelow)),
                    ),
                    Loc::Search { .. } => self.notice(
                        ui,
                        ph::MAGNIFYING_GLASS,
                        "Nothing found",
                        "Hidden folders are only searched while hidden files are shown (Ctrl+H).",
                        None,
                    ),
                    Loc::Recent if !filter.is_empty() => {
                        self.notice(ui, ph::MAGNIFYING_GLASS, &format!("No recent file is called “{filter}”"), "", None)
                    }
                    Loc::Recent => self.notice(
                        ui,
                        ph::CLOCK_COUNTER_CLOCKWISE,
                        "No recent files",
                        "Files that you open show up here.",
                        None,
                    ),
                    Loc::Trash => self.notice(ui, ph::TRASH, "The Trash is empty", "", None),
                    _ if hidden > 0 => self.notice(
                        ui,
                        ph::EYE_SLASH,
                        "Nothing to show",
                        &format!(
                            "{} hidden. Press Ctrl+H to show hidden files.",
                            fmt::plural(hidden, "item is", "items are")
                        ),
                        None,
                    ),
                    _ => self.notice(ui, ph::FOLDER_OPEN, "This folder is empty", "", None),
                }
                self.background(ui, ui.max_rect());
                if let Loc::Folder(p) = &loc {
                    self.drop_into(ui, ui.max_rect(), p);
                }
                return;
            }
        }
        if self.cfg.folder_sizes
            && let Loc::Folder(p) = &loc
        {
            self.ensure_sizes(p);
            for p in self.tab().open.clone() {
                self.ensure_sizes(&p);
            }
        }
        let area = ui.available_rect_before_wrap();
        match (self.folder_view().view, &loc) {
            (v, _) if v.is_grid() => self.grid_view(ui),
            (View::Columns, Loc::Folder(p)) => self.column_view(ui, p),
            _ => self.list_view(ui),
        }
        if let Loc::Folder(p) = &loc {
            self.drop_into(ui, area, p);
        }
    }

    fn notice(&mut self, ui: &mut Ui, glyph: &str, title: &str, more: &str, button: Option<(&str, Action)>) {
        let t = self.t;
        let r = ui.max_rect();
        let c = r.center() - vec2(0.0, 40.0);
        let p = ui.painter();
        text(p, c, Align2::CENTER_CENTER, glyph, font(44.0), t.faint);
        text(p, c + vec2(0.0, 48.0), Align2::CENTER_CENTER, title, bold(16.0), t.text);
        text(p, c + vec2(0.0, 72.0), Align2::CENTER_CENTER, more, font(13.0), t.dim);
        if let Some((b, a)) = button {
            let at = Rect::from_center_size(c + vec2(0.0, 112.0), vec2(190.0, 32.0));
            let clicked = ui
                .scope_builder(UiBuilder::new().max_rect(at).layout(egui::Layout::top_down(Align::Center)), |ui| {
                    primary(ui, t, b, false).clicked()
                })
                .inner;
            if clicked {
                self.actions.push(a);
            }
        }
    }

    fn trash_bar(&mut self, ui: &mut Ui) {
        let t = self.t;
        let picked = self.tab().paths();
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric(14, 8)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_height(30.0);
                ui.label(egui::RichText::new("Items stay here until you empty the Trash.").color(t.dim));
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if secondary(ui, "Empty Trash…").clicked() {
                        self.actions.push(Action::AskEmptyTrash);
                    }
                    ui.add_enabled_ui(!picked.is_empty(), |ui| {
                        if secondary(ui, "Restore").clicked() {
                            self.actions.push(Action::Restore(picked));
                        }
                    });
                });
            });
        });
    }

    // --------------------------------------------------------------- events

    /// Clicks, drags and menus, the same in every view.
    ///
    /// `grab` is the icon and the name: pulling there moves the files, pulling
    /// the empty rest of a row starts a selection box.
    fn item_events(&mut self, ui: &Ui, resp: &Response, i: u32, grab: Rect) {
        let l = self.tab().listing.clone();
        let e = &l.entries[i as usize];
        let m = ui.input(|i| i.modifiers);
        let selected = self.tab().selected.contains(&i);
        // A quick tap can press and release within one frame.
        let pressed = (resp.is_pointer_button_down_on() || resp.clicked()) && ui.input(|i| i.pointer.primary_pressed());
        if (pressed || resp.clicked() || resp.secondary_clicked()) && self.tab().rename.is_none() {
            ui.memory_mut(|m| {
                if let Some(f) = m.focused() {
                    m.surrender_focus(f);
                }
            });
        }
        // Select on press, not release: it feels immediate.
        if pressed {
            self.ctrl_down_on = None;
            self.pressed_new = !selected;
            if m.shift {
                self.tab_mut().extend_to(i);
            } else if m.command && selected {
                self.ctrl_down_on = Some(i);
            } else if m.command {
                self.tab_mut().toggle(i);
            } else if !selected {
                self.tab_mut().select_only(i);
            }
        } else if resp.clicked() && !m.any() {
            self.tab_mut().select_only(i);
        }
        if resp.clicked() && self.ctrl_down_on.take() == Some(i) {
            self.tab_mut().toggle(i);
        }
        let tab = self.tab_mut();
        if resp.secondary_clicked() {
            if !selected {
                tab.select_only(i);
            }
            self.prepare_menu(false);
        }
        if resp.double_clicked() && !m.any() {
            self.actions.push(Action::OpenSelection);
        }
        if resp.middle_clicked() && e.is_dir() {
            self.actions.push(Action::NewTab(Loc::Folder(l.path_of(i as usize))));
        }
        if resp.drag_started_by(egui::PointerButton::Primary) {
            let from = ui.input(|i| i.pointer.press_origin());
            if self.pressed_new && from.is_some_and(|p| !grab.contains(p)) {
                self.band_start = from;
            } else {
                let tab = self.tab();
                let picked: Vec<u32> = tab.rows.iter().copied().filter(|i| tab.selected.contains(i)).collect();
                let folders = picked
                    .iter()
                    .filter(|&&i| l.entries[i as usize].is_dir())
                    .map(|&i| l.path_of(i as usize))
                    .collect();
                resp.dnd_set_drag_payload(Dragged { items: tab.paths(), folders });
            }
        }
        if e.is_dir()
            && self.tab().loc != Loc::Trash
            && let Some(f) = resp.dnd_release_payload::<Dragged>()
        {
            let to = l.path_of(i as usize);
            if !f.items.contains(&to) {
                self.actions.push(Action::Drop { items: f.items.clone(), to });
            }
        }
        let by_key = self.menu_key && self.tab().selected.contains(&i) && self.tab().cursor.is_none_or(|c| c == i);
        self.menu_popup(resp, by_key, false).show(|ui| self.item_menu(ui));
        if self.cfg.tips
            && self.tab().rename.is_none()
            && self.dialog.is_none()
            && self.quick.is_none()
            && !egui::Popup::is_any_open(ui.ctx())
        {
            resp.clone().on_hover_ui_at_pointer(|ui| self.tip(ui, &l, i));
        }
    }

    /// The whole name and the most useful facts, when the pointer rests on
    /// something.
    fn tip(&mut self, ui: &mut Ui, l: &Listing, i: u32) {
        let t = self.t;
        let e = &l.entries[i as usize];
        let path = l.path_of(i as usize);
        ui.set_max_width(380.0);
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.add(egui::Label::new(egui::RichText::new(&*e.name).font(bold(13.0))).wrap());
        let dim =
            |ui: &mut Ui, s: String| ui.add(egui::Label::new(egui::RichText::new(s).color(t.dim).size(12.0)).wrap());
        let mut first = describe(&e.name, e.class);
        if e.has(LINK) {
            let to = self.link_of(&path).unwrap_or_default();
            first =
                if e.has(BROKEN) { format!("Link to something that is gone: {to}") } else { format!("Link to {to}") };
        } else if !e.is_dir() && e.has(META) {
            first += &format!("  ·  {}", fmt::bytes(e.size));
        }
        dim(ui, first);
        if e.is_dir() && !e.has(BROKEN) {
            let sum = self.folder_size(&l.dirs[e.dir as usize], e.file_name());
            let inside = match self.count_of(&path, e.mtime) {
                Some((0, 0)) => "Empty".into(),
                Some((d, f)) => format!("{}, {}", fmt::plural(d, "folder", "folders"), fmt::plural(f, "file", "files")),
                None => "Counting…".to_string(),
            };
            dim(ui, if sum.starts_with(|c: char| c.is_ascii_digit()) { format!("{inside}  ·  {sum}") } else { inside });
        }
        if e.has(META) {
            dim(ui, format!("Changed {}", fmt::date(e.mtime, fmt::now())));
        }
    }

    /// Where a link leads to, once a thread has looked. Its drive may not answer.
    pub(super) fn link_of(&mut self, p: &Path) -> Option<String> {
        if let Some(to) = self.links.get(p) {
            return to.clone();
        }
        self.links.insert(p.into(), None);
        let (out, p) = (self.out.clone(), p.to_path_buf());
        super::thread("link", move || {
            let to = std::fs::read_link(&p).ok().map(|t| t.to_string_lossy().into_owned());
            out.send(super::Msg::LinkTo(p, to));
        });
        None
    }

    /// How many folders and files are in a folder. Counted by a thread the
    /// first time it is asked for.
    fn count_of(&mut self, p: &Path, mtime: i64) -> Option<(u64, u64)> {
        match self.counts.get(p) {
            Some((m, n)) if *m == mtime => return *n,
            _ => {}
        }
        if self.counts.len() > 500 {
            self.counts.clear();
        }
        self.counts.insert(p.into(), (mtime, None));
        let (out, p) = (self.out.clone(), p.to_path_buf());
        super::thread("count", move || {
            let n = crate::core::listing::count(&p).unwrap_or_default();
            out.send(super::Msg::Counted(p, mtime, n));
        });
        None
    }

    fn drop_target(&self, resp: &Response, l: &Listing, i: u32) -> bool {
        l.entries[i as usize].is_dir()
            && resp.dnd_hover_payload::<Dragged>().is_some_and(|f| !f.items.contains(&l.path_of(i as usize)))
    }

    /// The empty space around the items.
    fn background(&mut self, ui: &mut Ui, r: Rect) {
        let resp = ui.interact(r, ui.scope_id().with("background"), BACK);
        if resp.clicked() || resp.secondary_clicked() {
            self.tab_mut().by_hand();
            self.tab_mut().clear_selection();
        }
        if resp.secondary_clicked() {
            self.prepare_menu(true);
        }
        if resp.drag_started_by(egui::PointerButton::Primary) {
            self.band_start = ui.input(|i| i.pointer.press_origin());
        }
        let by_key = self.menu_key && self.tab().selected.is_empty();
        self.menu_popup(&resp, by_key, true).show(|ui| self.folder_menu(ui));
    }

    /// Files let go anywhere else in a view go into the folder it shows. Call it
    /// after the items: the first to ask gets the files.
    fn drop_into(&mut self, ui: &Ui, area: Rect, dir: &Path) {
        if ui.rect_contains_pointer(area)
            && ui.input(|i| i.pointer.any_released())
            && let Some(f) = egui::DragAndDrop::take_payload::<Dragged>(ui.ctx())
        {
            self.actions.push(Action::Drop { items: f.items.clone(), to: dir.to_path_buf() });
        }
    }

    /// The selection box, while one is being drawn. `top` is where the list
    /// starts and `hit` finds the rows that touch an area measured from there.
    fn draw_band(&mut self, ui: &Ui, top: Pos2, rows: &[u32], hit: impl Fn(Rect) -> Vec<usize>) {
        let (down, m, at) = ui.input(|i| (i.pointer.primary_down(), i.modifiers, i.pointer.latest_pos()));
        if let Some(p) = self.band_start.take() {
            let keep = if m.command || m.shift { self.tab().selected.clone() } else { HashSet::new() };
            self.band = Some(Band { tab: self.tab().id, from: p - top, keep });
        }
        let Some(b) = self.band.take_if(|b| b.tab == self.tabs[self.active].id) else { return };
        let Some(at) = at.filter(|_| down) else { return };
        let view = ui.clip_rect();
        let r = Rect::from_two_pos(top + b.from, at);
        let picked = hit(r.translate(-top.to_vec2()));
        let mut set = b.keep.clone();
        set.extend(picked.iter().map(|&k| rows[k]));
        let last = picked.last().map(|&k| rows[k]);
        let tab = self.tab_mut();
        if tab.selected != set {
            tab.by_hand();
            tab.selected = set;
            tab.cursor = last;
            tab.anchor = picked.first().map(|&k| rows[k]);
        }
        let a = self.t.accent;
        ui.painter().rect(r, 3, a.gamma_multiply(0.16), Stroke::new(1.0, a), StrokeKind::Inside);
        // Held beyond the edge, the list moves along.
        let over = (at.y - view.max.y).max(0.0) - (view.min.y - at.y).max(0.0);
        if over != 0.0 {
            ui.scroll_with_delta(vec2(0.0, -over.clamp(-60.0, 60.0) * 0.4));
            ui.ctx().request_repaint();
        }
        self.band = Some(b);
    }

    fn rename_field(&mut self, ui: &mut Ui, r: Rect, centred: bool) {
        let t = self.t;
        let Some(mut rn) = self.tab_mut().rename.take() else { return };
        let path = self.tab().listing.path_of(rn.entry as usize);
        ui.painter().rect(r, CornerRadius::same(5), t.bg, Stroke::new(1.5, t.accent), StrokeKind::Outside);
        let id = ui.make_persistent_id("rename");
        let align = if centred { Align2::CENTER_CENTER } else { Align2::LEFT_CENTER };
        let edit =
            TextEdit::singleline(&mut rn.text).id(id).frame(egui::Frame::NONE).align(align).margin(vec2(3.0, 0.0));
        let resp = place(ui, r, edit);
        let pass = ui.ctx().cumulative_pass_nr();
        // What was not drawn for a moment, as the list has moved, has lost the
        // keys without anybody having left it.
        let away = std::mem::replace(&mut rn.drawn, pass) + 1 < pass;
        if !rn.focused {
            rn.focused = true;
            resp.request_focus();
            // Select the name but not the extension.
            let dir = self.tab().listing.entries[rn.entry as usize].is_dir();
            let stem = if dir { None } else { rn.text.rfind('.').filter(|&i| i > 0) };
            let end = stem.map_or(rn.text.chars().count(), |b| rn.text[..b].chars().count());
            let mut st = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            let c = egui::text::CCursor::new;
            st.cursor.set_char_range(Some(egui::text::CCursorRange::two(c(0), c(end))));
            TextEdit::store_state(ui.ctx(), id, st);
        } else if away {
            resp.request_focus();
        } else if resp.lost_focus() {
            if !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                let dir = self.tab().listing.entries[rn.entry as usize].is_dir();
                self.actions.push(Action::FinishRename(path, rn.text, dir));
            }
            return;
        }
        self.tab_mut().rename = Some(rn);
    }

    // ----------------------------------------------------------------- list

    /// How wide a column is to begin with. For dates that depends on how they
    /// are written.
    pub(super) fn usual_width(&self, k: SortKey) -> f32 {
        if !k.is_date() {
            return k.width();
        }
        let p = self.out.ctx.debug_painter();
        (DateGrid::new(&p, dates::used()).width + 24.0).ceil().max(110.0)
    }

    /// Make room for dates written in another way.
    pub(super) fn fit_dates(&mut self) {
        let w = self.usual_width(SortKey::Modified);
        self.cfg.columns.iter_mut().filter(|c| c.0.is_date()).for_each(|c| c.1 = w);
    }

    /// The columns there is room for beside the name.
    fn columns_shown(&self, w: f32) -> Columns {
        let mut v = self.cfg.columns.clone();
        if matches!(self.tab().loc, Loc::Search { .. }) && !v.iter().any(|c| c.0 == SortKey::Folder) {
            // Results come from many places, so say where each one is.
            v.insert(0, (SortKey::Folder, SortKey::Folder.width()));
            v.retain(|c| c.0 != SortKey::Kind);
        }
        if self.tab().loc == Loc::Recent {
            // Where each one is and when it was used come first.
            v.retain(|c| ![SortKey::Folder, SortKey::Accessed, SortKey::Kind].contains(&c.0));
            let width = |k| self.cfg.columns.iter().find(|c| c.0 == k).map_or_else(|| self.usual_width(k), |c| c.1);
            v.splice(0..0, [SortKey::Folder, SortKey::Accessed].map(|k| (k, width(k))));
        }
        while !v.is_empty() && v.iter().map(|c| c.1).sum::<f32>() > w - 210.0 {
            // The kind says the least: the icon and the ending show it too.
            let k = v.iter().position(|c| c.0 == SortKey::Kind).unwrap_or(v.len() - 1);
            v.remove(k);
        }
        v
    }

    /// While zooming, keep the same files in view although the height of a line
    /// or the number of files in it changes. `None` if nothing changed.
    fn keep_place(&mut self, line: f32, per_line: usize) -> Option<f32> {
        let tab = self.tab_mut();
        let old = tab.lines.replace((line, per_line))?;
        (old != (line, per_line) && !tab.reveal)
            .then(|| (tab.scroll / old.0 * old.1 as f32 / per_line as f32).floor() * line)
    }

    fn list_view(&mut self, ui: &mut Ui) {
        let cols = self.columns_shown(ui.available_width());
        self.list_head(ui, &cols);
        let area = ui.available_rect_before_wrap();
        self.background(ui, area);
        let (l, rows) = (self.tab().listing.clone(), self.tab().rows.clone());
        let h = self.row();
        self.page_rows = (area.height() / h) as usize;
        let form = dates::used();
        let grids: Vec<Option<DateGrid>> =
            cols.iter().map(|c| c.0.is_date().then(|| DateGrid::fitting(ui.painter(), form, c.1 - 14.0))).collect();
        let salt = (self.tab().id, format!("{:?}", self.tab().loc));
        let mut scroll = egui::ScrollArea::vertical().id_salt(salt).auto_shrink(false);
        if let Some(y) = self.keep_place(h, 1) {
            scroll = scroll.vertical_scroll_offset(y);
        }
        let out = scroll.show_viewport(ui, |ui, view| {
            let full = ui.available_width();
            ui.set_height(rows.len() as f32 * h + 12.0);
            let top = ui.max_rect().min + vec2(0.0, 4.0);
            let rect = |r: usize| Rect::from_min_size(top + vec2(0.0, r as f32 * h), vec2(full, h));
            self.reveal(ui, &rows, rect);
            let from = ((view.min.y - 4.0) / h).floor().max(0.0) as usize;
            let to = (((view.max.y - 4.0) / h).ceil().max(0.0) as usize).min(rows.len());
            for (r, &i) in rows.iter().enumerate().take(to).skip(from) {
                self.list_row(ui, rect(r), &l, i, r, (&cols, &grids));
            }
            self.draw_band(ui, top, &rows, |b| {
                let row = |y: f32| (y / h).floor().max(0.0) as usize;
                (row(b.min.y)..(row(b.max.y) + 1).min(rows.len())).filter(|_| b.max.y > 0.0).collect()
            });
        });
        self.tab_mut().scroll = out.state.clamped_offset().y;
    }

    fn reveal(&mut self, ui: &Ui, rows: &[u32], rect: impl Fn(usize) -> Rect) {
        let tab = self.tab_mut();
        if std::mem::take(&mut tab.reveal)
            && let Some(r) = tab.cursor.and_then(|c| rows.iter().position(|&x| x == c))
        {
            ui.scroll_to_rect_animation(rect(r).expand2(vec2(0.0, 6.0)), None, egui::style::ScrollAnimation::none());
        }
    }

    /// Names of the columns: click to sort, pull to reorder, pull the line
    /// between two to change their width, right-click to choose them.
    fn list_head(&mut self, ui: &mut Ui, cols: &Columns) {
        let t = self.t;
        let (r, back) = ui.allocate_exact_size(vec2(ui.available_width(), 27.0), BACK);
        ui.advance_cursor_after_rect(Rect::from_min_size(r.min, vec2(r.width(), 20.0)));
        bottom_line(ui.painter(), r, t.line);
        let mut x = r.max.x - 10.0 - cols.iter().map(|c| c.1).sum::<f32>();
        let mut cells = vec![(SortKey::Name, Rect::from_min_max(pos2(r.min.x + 8.0, r.min.y), pos2(x, r.max.y)))];
        for &(k, w) in cols {
            cells.push((k, Rect::from_min_max(pos2(x, r.min.y), pos2(x + w, r.max.y))));
            x += w;
        }
        let mut heads = vec![back];
        let (sort, descending) = self.order(&self.tab().loc);
        for (n, &(key, c)) in cells.iter().enumerate() {
            let resp = ui.interact(
                c,
                ui.scope_id().with(("head", key.id())),
                if n > 0 { Sense::click_and_drag() } else { Sense::click() },
            );
            let on = sort == key;
            let arrow = match (on, descending) {
                (false, _) => "",
                (_, true) => ph::CARET_DOWN,
                (_, false) => ph::CARET_UP,
            };
            let name = if key == SortKey::Modified && self.tab().loc == Loc::Trash { "Deleted" } else { key.title() };
            let order = match (on, descending) {
                (false, _) => "",
                (_, true) => ", sorted downwards",
                (_, false) => ", sorted upwards",
            };
            named(&resp, &format!("Sort by {name}{order}"));
            let lifted = resp.dragged();
            let col = if on || resp.hovered() || resp.has_focus() || lifted { t.text } else { t.dim };
            let y = c.center().y;
            let p = ui.painter().with_clip_rect(c);
            if lifted {
                p.rect_filled(c.shrink2(vec2(2.0, 3.0)), 5, t.accent_soft);
            } else if n > 0 {
                left_line(&p, c.shrink2(vec2(0.0, 8.0)), t.line);
            }
            if key == SortKey::Size {
                text(&p, pos2(c.max.x - 14.0, y), Align2::RIGHT_CENTER, format!("{arrow} {name}"), font(12.0), col);
            } else {
                text(
                    &p,
                    pos2(c.min.x + if n == 0 { 6.0 } else { 8.0 }, y),
                    Align2::LEFT_CENTER,
                    format!("{name} {arrow}"),
                    font(12.0),
                    col,
                );
            }
            if resp.clicked() {
                self.actions.push(Action::Sort(key));
            }
            // Pulled to another place.
            if (lifted || resp.drag_stopped())
                && let Some(at) = ui.input(|i| i.pointer.latest_pos())
            {
                let to = cells.iter().skip(1).filter(|c| c.1.center().x < at.x).count();
                let mark = cells.get(to + 1).map_or(r.max.x - 10.0, |c| c.1.min.x);
                ui.painter().vline(mark, r.y_range(), Stroke::new(2.0, t.accent));
                if resp.drag_stopped() {
                    let before = cells.get(to + 1).map(|c| c.0);
                    let all = &mut self.cfg.columns;
                    if let Some(i) = all.iter().position(|c| c.0 == key).filter(|_| before != Some(key)) {
                        let c = all.remove(i);
                        let j = before.and_then(|b| all.iter().position(|c| c.0 == b)).unwrap_or(all.len());
                        all.insert(j, c);
                    }
                }
            }
            heads.push(resp);
        }
        // Above the names, or those would get the mouse first.
        for &(key, c) in cells.iter().skip(1) {
            let grip = Rect::from_center_size(pos2(c.min.x, c.center().y), vec2(9.0, c.height()));
            let g = ui
                .interact(grip, ui.scope_id().with(("width", key.id())), BACK)
                .on_hover_cursor(CursorIcon::ResizeHorizontal);
            let usual = if g.double_clicked() { self.usual_width(key) } else { 0.0 };
            if let Some(w) = self.cfg.columns.iter_mut().find(|w| w.0 == key) {
                if g.dragged() {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                    w.1 = (w.1 - g.drag_delta().x).clamp(44.0, 900.0);
                }
                if g.double_clicked() {
                    w.1 = usual;
                }
            }
            if g.hovered() || g.dragged() {
                ui.painter().vline(c.min.x, r.y_range(), Stroke::new(2.0, t.accent));
            }
        }
        for h in heads {
            egui::Popup::context_menu(&h)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| self.columns_menu(ui));
        }
    }

    /// What a column says about a file.
    fn cell(&self, l: &Listing, e: &Entry, key: SortKey) -> String {
        let known = e.has(META);
        let date = |v: i64| {
            if !known {
                String::new()
            } else if v == 0 {
                "—".into()
            } else {
                fmt::date(v, fmt::now())
            }
        };
        match key {
            SortKey::Name => e.name.to_string(),
            SortKey::Size if e.is_dir() => self.folder_size(&l.dirs[e.dir as usize], e.file_name()),
            SortKey::Size => {
                if known {
                    fmt::bytes(e.size)
                } else {
                    String::new()
                }
            }
            SortKey::Kind => describe(&e.name, e.class),
            SortKey::Modified => date(e.mtime),
            SortKey::Created => date(e.btime),
            SortKey::Accessed => date(e.atime),
            SortKey::Owner => {
                if known {
                    users::user(e.uid).to_string()
                } else {
                    String::new()
                }
            }
            SortKey::Group => {
                if known {
                    users::group(e.gid).to_string()
                } else {
                    String::new()
                }
            }
            SortKey::Mode => {
                if known {
                    fmt::permissions(e.mode as u32)
                } else {
                    String::new()
                }
            }
            SortKey::Folder => {
                let d = &l.dirs[e.dir as usize];
                let home = places::home();
                let root = match &self.tab().loc {
                    Loc::Search { root, .. } => root,
                    Loc::Recent => &home,
                    _ => return d.to_string_lossy().into_owned(),
                };
                let rel = d.strip_prefix(root).unwrap_or(d);
                if rel.as_os_str().is_empty() { self.name_of(root) } else { rel.to_string_lossy().into_owned() }
            }
        }
    }

    fn list_row(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        l: &Arc<Listing>,
        i: u32,
        row: usize,
        (cols, grids): (&Columns, &[Option<DateGrid>]),
    ) {
        let t = self.t;
        let e = &l.entries[i as usize];
        let resp = ui.interact(rect, ui.scope_id().with(("row", l.key_of(i))), Sense::click_and_drag());
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::ListItem, true, self.tab().selected.contains(&i), &*e.name)
        });
        let p = ui.painter().clone();
        let r = rect.shrink2(vec2(8.0, 0.0));
        if self.drop_target(&resp, l, i) {
            p.rect(r, CornerRadius::same(6), t.accent_soft, Stroke::new(1.5, t.accent), StrokeKind::Inside);
        } else if self.tab().selected.contains(&i) {
            p.rect_filled(r, 6, t.accent_soft);
        } else if resp.hovered() {
            p.rect_filled(r, 6, t.hover);
        } else if row % 2 == 1 {
            p.rect_filled(r, 6, t.stripe);
        }
        let fade = self.fade(l, i);
        let y = r.center().y;
        // Folders can be opened in place where the list shows one folder.
        let opens = matches!(self.tab().loc, Loc::Folder(_));
        let lead = r.min.x + if opens { 21.0 } else { 6.0 } + l.depth(e) as f32 * INDENT;
        let s = self.folder_view().list_size.round();
        let icon = Rect::from_min_size(pos2(lead + 3.0, y - s / 2.0), vec2(s, s));
        if s >= PREVIEWS_FROM {
            self.picture(ui, icon, l, i, fade);
        } else {
            self.entry_icon(&p, icon, Some(&l.dirs[e.dir as usize]), e, fade);
        }
        if e.has(LINK) {
            icons::link_badge(&p, icon, t, e.has(BROKEN));
        }
        let ink = |c: egui::Color32| c.gamma_multiply(fade);
        let mut x = r.max.x - 2.0 - cols.iter().map(|c| c.1).sum::<f32>();
        let end = x;
        for (&(key, w), grid) in cols.iter().zip(grids) {
            if let Some(g) = grid {
                let time = match key {
                    SortKey::Created => e.btime,
                    SortKey::Accessed => e.atime,
                    _ => e.mtime,
                };
                if e.has(META) {
                    g.paint(
                        &p.with_clip_rect(p.clip_rect().intersect(Rect::from_x_y_ranges(x..=x + w, rect.y_range()))),
                        pos2(x + 8.0, y),
                        time,
                        ink(t.dim),
                    );
                }
                x += w;
                continue;
            }
            let s = self.cell(l, e, key);
            if key == SortKey::Size {
                text(&p, pos2(x + w - 14.0, y), Align2::RIGHT_CENTER, s, figures(12.5), ink(t.dim));
            } else {
                elided(&p, pos2(x + 8.0, y), w - 14.0, &s, font(12.5), ink(t.dim));
            }
            x += w;
        }
        let size = if s >= 48.0 { 14.0 } else { 13.0 };
        let nx = icon.max.x + 9.0;
        let mut name = Rect::from_min_max(pos2(nx, r.min.y), pos2(end - 8.0, r.max.y));
        if self.tab().rename.as_ref().is_some_and(|q| q.entry == i) {
            self.rename_field(
                ui,
                Rect::from_min_max(pos2(nx - 3.0, y - 11.5), pos2(end.min(nx + 480.0), y + 11.5)),
                false,
            );
        } else {
            name.max.x = elided(&p, pos2(nx, y), name.width(), &e.name, font(size), ink(t.text)).max.x + 6.0;
        }
        self.item_events(ui, &resp, i, icon.union(name));
        if opens && e.is_dir() {
            let c = Rect::from_center_size(pos2(lead - 8.0, y), vec2(22.0, rect.height().min(30.0)));
            let q = ui.interact(c, ui.scope_id().with(("open", l.key_of(i))), Sense::click());
            let path = l.path_of(i as usize);
            let open = self.tab().open.contains(&path);
            named(&q, &format!("{} {}", if open { "Fold away" } else { "Unfold" }, e.name));
            arrow(&p, c.center(), open, if q.hovered() || q.has_focus() { t.accent } else { t.dim });
            if q.clicked() {
                self.actions.push(Action::OpenInPlace(path, !open));
            }
        }
    }

    fn folder_size(&self, dir: &Path, name: &OsStr) -> String {
        if !self.cfg.folder_sizes {
            return "—".into();
        }
        match self.sizes.get(dir) {
            Some(Some(m)) => m.get(name).map_or_else(|| "—".into(), |&n| fmt::bytes(n)),
            Some(None) => "…".into(),
            None => "—".into(),
        }
    }

    /// Hidden files and files waiting to be moved are drawn paler.
    fn fade(&self, l: &Listing, i: u32) -> f32 {
        if let Some(c) = self.own_clip()
            && c.cut
            && c.items.contains(&l.path_of(i as usize))
        {
            return 0.45;
        }
        if l.entries[i as usize].hidden() { 0.62 } else { 1.0 }
    }

    // ---------------------------------------------------------------- icons

    /// Icons, compact and tiles: they differ in the size of a cell and in what
    /// it says.
    fn grid_view(&mut self, ui: &mut Ui) {
        let area = ui.available_rect_before_wrap();
        self.background(ui, area);
        let (l, rows) = (self.tab().listing.clone(), self.tab().rows.clone());
        let s = self.folder_view().size().0.round();
        // Never so narrow that names cannot be read.
        let (want, ch) = match self.folder_view().view {
            View::Compact => (s + 190.0, self.row()),
            View::Tiles => (s + 200.0, s.max(48.0) + 18.0),
            _ => ((s + 34.0).max(104.0), s + 56.0),
        };
        let salt = (self.tab().id, "icons", format!("{:?}", self.tab().loc));
        let full = area.width() - 24.0;
        let n = (full / want).floor().max(1.0) as usize;
        let mut scroll = egui::ScrollArea::vertical().id_salt(salt).auto_shrink(false);
        if let Some(y) = self.keep_place(ch, n) {
            scroll = scroll.vertical_scroll_offset(y);
        }
        let out = scroll.show_viewport(ui, |ui, view| {
            // Spread what is left over so the grid reaches both edges.
            let cw = full / n as f32;
            self.per_line = n;
            self.page_rows = (area.height() / ch) as usize;
            let lines = rows.len().div_ceil(n);
            ui.set_height(lines as f32 * ch + 24.0);
            let top = ui.max_rect().min + vec2(12.0, 12.0);
            let cell =
                |k: usize| Rect::from_min_size(top + vec2((k % n) as f32 * cw, (k / n) as f32 * ch), vec2(cw, ch));
            self.reveal(ui, &rows, cell);
            let from = ((view.min.y - 12.0) / ch).floor().max(0.0) as usize * n;
            let to = ((((view.max.y - 12.0) / ch).ceil().max(0.0) as usize) * n).min(rows.len());
            for k in from..to {
                self.grid_cell(ui, cell(k), &l, rows[k], s);
            }
            self.draw_band(ui, top, &rows, |b| {
                let lines = |y: f32| (y / ch).floor().max(0.0) as usize;
                (lines(b.min.y) * n..((lines(b.max.y) + 1) * n).min(rows.len()))
                    .filter(|&k| cell(k).shrink(6.0_f32.min(ch / 6.0)).translate(-top.to_vec2()).intersects(b))
                    .collect()
            });
        });
        self.tab_mut().scroll = out.state.clamped_offset().y;
    }

    fn grid_cell(&mut self, ui: &mut Ui, cell: Rect, l: &Arc<Listing>, i: u32, s: f32) {
        let t = self.t;
        let e = &l.entries[i as usize];
        let view = self.folder_view().view;
        let (compact, tiles) = (view == View::Compact, view == View::Tiles);
        let (r, round) = if compact { (cell.shrink2(vec2(3.0, 0.0)), 6) } else { (cell.shrink(3.0), 10) };
        let resp = ui.interact(r, ui.scope_id().with(("icon", l.key_of(i))), Sense::click_and_drag());
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::ListItem, true, self.tab().selected.contains(&i), &*e.name)
        });
        let p = ui.painter().clone();
        if self.drop_target(&resp, l, i) {
            p.rect(r, CornerRadius::same(round), t.accent_soft, Stroke::new(1.5, t.accent), StrokeKind::Inside);
        } else if self.tab().selected.contains(&i) {
            p.rect_filled(r, round, t.accent_soft);
        } else if resp.hovered() {
            p.rect_filled(r, round, t.hover);
        }
        let fade = self.fade(l, i);
        let beside = compact || tiles;
        let mid = if beside {
            pos2(r.min.x + 7.0 + s / 2.0, r.center().y)
        } else {
            pos2(r.center().x, r.min.y + 8.0 + s / 2.0)
        };
        let pic = Rect::from_center_size(mid, vec2(s, s));
        if s >= PREVIEWS_FROM {
            self.picture(ui, pic, l, i, fade);
        } else {
            self.entry_icon(&p, pic, Some(&l.dirs[e.dir as usize]), e, fade);
        }
        if e.has(LINK) {
            icons::link_badge(&p, pic, t, e.has(BROKEN));
        }
        let ty = pic.max.y + 6.0;
        let renamed = self.tab().rename.as_ref().is_some_and(|q| q.entry == i);
        if beside {
            let (x, end) = (pic.max.x + if tiles { 10.0 } else { 8.0 }, r.max.x - 6.0);
            let mut more = Vec::new();
            if tiles {
                more.push(self.cell(l, e, SortKey::Kind));
                let size = self.cell(l, e, SortKey::Size);
                if !e.is_dir() || self.cfg.folder_sizes {
                    more.push(size);
                }
                more.retain(|s| !s.is_empty());
            }
            const LINE: f32 = 16.0;
            let mut y = r.center().y - LINE * more.len() as f32 / 2.0;
            if renamed {
                self.rename_field(ui, Rect::from_min_max(pos2(x - 3.0, y - 11.5), pos2(end, y + 11.5)), false);
            } else {
                let name = elided(&p, pos2(x, y), end - x, &e.name, font(13.0), t.text.gamma_multiply(fade));
                // It may have been cut short.
                if name.max.x > end - 10.0 {
                    resp.clone().on_hover_text(&*e.name);
                }
            }
            for s in more {
                y += LINE;
                elided(&p, pos2(x, y), end - x, &s, font(11.5), t.dim.gamma_multiply(fade));
            }
        } else if renamed {
            self.rename_field(
                ui,
                Rect::from_min_size(pos2(r.min.x + 4.0, ty - 2.0), vec2(r.width() - 8.0, 22.0)),
                true,
            );
        } else {
            let g = layout(&p, r.width() - 12.0, 2, &e.name, font(12.5), t.text.gamma_multiply(fade), Align::Center);
            p.galley(pos2(r.center().x, ty), g, t.text);
        }
        self.item_events(ui, &resp, i, r);
    }

    /// The thumbnail if there is one, otherwise the icon.
    pub(super) fn picture(&mut self, ui: &Ui, r: Rect, l: &Listing, i: u32, fade: f32) {
        let e = &l.entries[i as usize];
        if is_media(e.class)
            && e.has(META)
            && !e.has(BROKEN)
            && thumbs::wanted(e.file_name().as_encoded_bytes(), e.size)
            && self.tab().loc != Loc::Trash
        {
            let path = l.path_of(i as usize);
            let frame = self.frame;
            match self.thumbs.get_mut(&path) {
                Some(Thumb::Ready { tex, size, mtime, used }) if *mtime == e.mtime => {
                    *used = frame;
                    let k = (r.width() / size.x).min(r.height() / size.y).min(1.0);
                    let q = Rect::from_center_size(r.center(), *size * k);
                    let shape = egui::epaint::RectShape::filled(
                        q,
                        CornerRadius::same(if r.width() > 40.0 { 4 } else { 2 }),
                        egui::Color32::WHITE.gamma_multiply(fade),
                    )
                    .with_texture(tex.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
                    ui.painter().add(shape);
                    ui.painter().rect_stroke(q, 4, Stroke::new(1.0, self.t.line), StrokeKind::Outside);
                    if e.class == Class::Video && r.width() > 40.0 {
                        let c = pos2(q.max.x - 12.0, q.max.y - 12.0);
                        ui.painter().circle_filled(c, 9.0, egui::Color32::from_black_alpha(150));
                        text(
                            ui.painter(),
                            c,
                            Align2::CENTER_CENTER,
                            ph::PLAY,
                            super::theme::solid(9.0),
                            egui::Color32::WHITE,
                        );
                    }
                    return;
                }
                Some(Thumb::Pending) => {}
                Some(Thumb::Nothing(m)) if *m == e.mtime => {}
                _ => {
                    self.thumbs.insert(path.clone(), Thumb::Pending);
                    self.thumb_maker.ask(path);
                }
            }
        }
        let p = ui.painter().clone();
        self.entry_icon(&p, r, Some(&l.dirs[e.dir as usize]), e, fade);
    }

    // -------------------------------------------------------------- columns

    fn column_view(&mut self, ui: &mut Ui, here: &Path) {
        // From Home, or the top of the drive, down to the current folder.
        let chain: Vec<PathBuf> = self.crumbs(here).into_iter().map(|c| c.1).collect();
        for d in &chain[..chain.len() - 1] {
            self.request_column(d);
        }
        const W: f32 = 236.0;
        let t = self.t;
        let salt = (self.tab().id, "columns");
        egui::ScrollArea::horizontal().id_salt(salt).auto_shrink(false).stick_to_right(true).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            ui.horizontal_top(|ui| {
                let h = ui.available_height();
                for (k, dir) in chain.iter().enumerate() {
                    let last = k == chain.len() - 1;
                    let w = if last { W.max(ui.available_width()) } else { W };
                    let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                    if !ui.is_rect_visible(r) {
                        continue;
                    }
                    right_line(ui.painter(), r, t.line);
                    let next = chain.get(k + 1).cloned();
                    ui.scope_builder(UiBuilder::new().max_rect(r.with_max_x(r.max.x - 1.0)).id_salt(dir), |ui| {
                        self.column(ui, dir, last, next, W)
                    });
                }
            });
        });
    }

    fn column(&mut self, ui: &mut Ui, dir: &Path, last: bool, next: Option<PathBuf>, _w: f32) {
        let t = self.t;
        let (l, rows) = if last {
            (self.tab().listing.clone(), self.tab().rows.clone())
        } else {
            match self.columns.get(dir) {
                Some(c) => (c.listing.clone(), c.rows.clone()),
                None => return,
            }
        };
        let area = ui.max_rect();
        let h = self.row();
        let s = self.folder_view().list_size.round();
        if last {
            self.background(ui, area);
            self.page_rows = (area.height() / h) as usize;
            if rows.is_empty() && self.tab().loading.is_none() {
                text(
                    ui.painter(),
                    pos2(area.min.x + 20.0, area.min.y + 24.0),
                    Align2::LEFT_CENTER,
                    "Empty",
                    font(13.0),
                    t.dim,
                );
            }
        }
        // The first time a column appears, bring the open folder into view.
        let seen = ui.scope_id().with("seen");
        let first = !rows.is_empty() && !ui.data(|d| d.get_temp::<bool>(seen).unwrap_or(false));
        egui::ScrollArea::vertical().id_salt(("column", dir)).auto_shrink(false).show_viewport(ui, |ui, view| {
            let full = ui.available_width();
            ui.set_height(rows.len() as f32 * h + 12.0);
            let top = ui.max_rect().min + vec2(0.0, 6.0);
            let rect = |r: usize| Rect::from_min_size(top + vec2(0.0, r as f32 * h), vec2(full, h));
            if last {
                self.reveal(ui, &rows, rect);
            } else if first && let Some(n) = &next {
                ui.data_mut(|d| d.insert_temp(seen, true));
                if let Some(r) = rows.iter().position(|&i| Some(l.entries[i as usize].file_name()) == n.file_name()) {
                    ui.scroll_to_rect_animation(rect(r), Some(Align::Center), egui::style::ScrollAnimation::none());
                }
            }
            let from = ((view.min.y - 6.0) / h).floor().max(0.0) as usize;
            let to = (((view.max.y - 6.0) / h).ceil().max(0.0) as usize).min(rows.len());
            for (r, &i) in rows.iter().enumerate().take(to).skip(from) {
                let e = &l.entries[i as usize];
                let c = rect(r);
                let resp = ui.interact(c, ui.scope_id().with(("col", l.key_of(i))), Sense::click_and_drag());
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::ListItem, true, self.tab().selected.contains(&i), &*e.name)
                });
                let q = c.shrink2(vec2(6.0, 0.0));
                let open = next.as_deref().and_then(Path::file_name) == Some(e.file_name());
                let selected = last && self.tab().selected.contains(&i);
                let p = ui.painter().clone();
                if self.drop_target(&resp, &l, i) || selected || open {
                    p.rect_filled(q, 6, t.accent_soft);
                } else if resp.hovered() {
                    p.rect_filled(q, 6, t.hover);
                }
                let y = q.center().y;
                let icon = Rect::from_min_size(pos2(q.min.x + 7.0, y - s / 2.0), vec2(s, s));
                let fade = self.fade(&l, i);
                if s >= PREVIEWS_FROM {
                    self.picture(ui, icon, &l, i, fade);
                } else {
                    self.entry_icon(&p, icon, Some(dir), e, fade);
                }
                if e.has(LINK) {
                    icons::link_badge(&p, icon, t, e.has(BROKEN));
                }
                let end = q.max.x - if e.is_dir() { 24.0 } else { 8.0 };
                if last && self.tab().rename.as_ref().is_some_and(|x| x.entry == i) {
                    self.rename_field(
                        ui,
                        Rect::from_min_max(pos2(icon.max.x + 5.0, y - 11.5), pos2(end, y + 11.5)),
                        false,
                    );
                } else {
                    elided(
                        &p,
                        pos2(icon.max.x + 8.0, y),
                        end - icon.max.x - 10.0,
                        &e.name,
                        font(13.0),
                        t.text.gamma_multiply(fade),
                    );
                }
                if e.is_dir() {
                    arrow(&p, pos2(q.max.x - 12.0, y), false, if open { t.accent } else { t.dim });
                }
                if last {
                    self.item_events(ui, &resp, i, c);
                    // One click opens a folder into the next column.
                    if resp.clicked() && e.is_dir() && !ui.input(|i| i.modifiers.any()) && !resp.double_clicked() {
                        self.actions.push(Action::Go(Loc::Folder(l.path_of(i as usize))));
                    }
                } else if resp.clicked() {
                    let p = l.path_of(i as usize);
                    self.actions.push(if e.is_dir() { Action::Go(Loc::Folder(p)) } else { Action::GoSelect(p) });
                } else if e.is_dir()
                    && let Some(f) = resp.dnd_release_payload::<Dragged>()
                {
                    self.actions.push(Action::Drop { items: f.items.clone(), to: l.path_of(i as usize) });
                }
            }
        });
        self.drop_into(ui, area, dir);
    }
}
