//! The toolbar, the tab strip and the line at the bottom.

use std::path::PathBuf;
use std::time::Duration;

use eframe::egui::{self, Align2, Key, Rect, Sense, TextEdit, Ui, pos2, vec2};
use egui_phosphor::regular as ph;

use super::menus::{plain, tick, ticked};
use super::theme::{
    BACK, bold, bottom_line, elided, font, icon_button_at, level, meter, more_menu, named, place, struck, text,
    top_line, width,
};
use super::{Action, App, DragPlace, Dragged, Loc};
use crate::core::config::View;
use crate::core::desktop::Button;
use crate::core::sync::within;
use crate::core::{fmt, thumbs};

/// Which parts of the toolbar there is room for.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Fit {
    /// Width of the search field; 0 for a button instead.
    search: f32,
    /// All views next to each other, or one button that offers them.
    views: bool,
    tools: bool,
    up: bool,
}

const TOOL: f32 = 32.0;
const VIEWS: f32 = 5.0 * 30.0 + 6.0;

impl Fit {
    /// What is needed least goes first, and what is left never overlaps. All
    /// of it can also be found in the menu.
    fn for_width(w: f32, lists: bool, folder: bool) -> (Self, f32) {
        let all = Self { search: (w * 0.22).clamp(150.0, 260.0), views: true, tools: true, up: true };
        let steps = [
            all,
            Self { search: 150.0, ..all },
            Self { search: 150.0, tools: false, ..all },
            Self { search: 0.0, tools: false, ..all },
            Self { search: 0.0, tools: false, views: false, ..all },
            Self { search: 0.0, tools: false, views: false, up: false },
        ];
        let rest = |f: &Self| {
            let mut used = 4.0 * TOOL + 24.0; // Back, forward, the jobs and the menu.
            used += if f.up { TOOL } else { 0.0 };
            if lists {
                used += if f.search > 0.0 { f.search + 8.0 } else { TOOL } + if f.views { VIEWS + 8.0 } else { TOOL };
            }
            used += if folder && f.tools { 2.0 * TOOL + 6.0 } else { 0.0 };
            w - used
        };
        let f = *steps.iter().find(|f| rest(f) >= if f.search > 0.0 { 210.0 } else { 130.0 }).unwrap_or(&steps[5]);
        (f, rest(&f).max(0.0))
    }
}

impl App {
    /// The top of the window: where one is, what can be done here, and, unless
    /// the desktop has put a title bar above, the buttons of the window.
    pub(super) fn toolbar(&mut self, ui: &mut Ui) {
        let t = self.t;
        let r = ui.max_rect();
        bottom_line(ui.painter(), r, if self.tab().loc.lists() { t.line } else { t.seam() });
        let bar = ui.interact(r, ui.scope_id().with("bar"), BACK);
        self.title_bar(ui, &bar);
        let y = r.center().y;
        let (mut left, mut right) = (r.min.x + 10.0, r.max.x - 10.0);
        if self.cfg.own_frame {
            let (l, rr) = self.desktop.buttons.clone();
            right = self.window_buttons(ui, right, &rr, true, y);
            if !self.side_now() {
                left = self.window_buttons(ui, left, &l, false, y);
            }
        }
        // A button of its own size at the left end, moving that end along.
        let at = |x: f32| Rect::from_min_size(pos2(x, y - 15.0), vec2(30.0, 30.0));
        if icon_button_at(ui, t, at(left), ph::SIDEBAR_SIMPLE, "Show or hide the sidebar  (F9)", true, false).clicked()
        {
            self.actions.push(Action::ToggleSide);
        }
        left += TOOL + 6.0;

        let folder = self.tab().loc.folder().map(|p| p.to_path_buf());
        let lists = self.tab().loc.lists();
        let (fit, path_w) = Fit::for_width(right - left, lists, folder.is_some());

        let (can_back, can_forward) = (!self.tab().back.is_empty(), !self.tab().forward.is_empty());
        for (glyph, tip, can, a) in [
            (ph::CARET_LEFT, "Back  (Alt+Left)", can_back, Action::Back),
            (ph::CARET_RIGHT, "Forward  (Alt+Right)", can_forward, Action::Forward),
            (ph::ARROW_UP, "Up  (Alt+Up)", self.tab().loc != Loc::Overview, Action::Up),
        ] {
            if matches!(a, Action::Up) && !fit.up {
                continue;
            }
            if icon_button_at(ui, t, at(left), glyph, tip, can, false).clicked() {
                self.actions.push(a);
            }
            left += TOOL;
        }
        left += 8.0;

        let more = icon_button_at(ui, t, at(right - 30.0), ph::DOTS_THREE, "More", true, false);
        egui::Popup::menu(&more)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| self.main_menu(ui));
        right -= TOOL;
        self.jobs_button(ui, at(right - 30.0));
        right -= TOOL;

        let mut path = Rect::from_min_size(pos2(left, y - 16.0), vec2(path_w, 32.0));
        if lists {
            let id = ui.make_persistent_id("search");
            let busy = self.focus_search || !self.tab().filter.is_empty() || ui.memory(|m| m.has_focus(id));
            if fit.search > 0.0 {
                self.search_box(
                    ui,
                    Rect::from_min_size(pos2(right - fit.search, y - 15.0), vec2(fit.search, 30.0)),
                    id,
                );
                right -= fit.search + 8.0;
            } else if busy {
                // While searching, the field takes the place of the path.
                self.search_box(
                    ui,
                    path.shrink2(vec2(0.0, 1.0)).with_max_x(right - 4.0 - if fit.views { VIEWS + 4.0 } else { TOOL }),
                    id,
                );
                path = Rect::NOTHING;
            } else {
                if icon_button_at(ui, t, at(right - 30.0), ph::MAGNIFYING_GLASS, "Search  (Ctrl+F)", true, false)
                    .clicked()
                {
                    self.focus_search = true;
                }
                right -= TOOL;
            }
            self.view_buttons(ui, &mut right, y, fit.views, folder.is_some());
        }
        if let Some(p) = folder.filter(|_| fit.tools) {
            right -= 6.0;
            if icon_button_at(
                ui,
                t,
                at(right - 30.0),
                ph::CHART_PIE_SLICE,
                "See what is using the space here  (Ctrl+U)",
                true,
                false,
            )
            .clicked()
            {
                self.actions.push(Action::Go(Loc::Space { root: p, rel: Vec::new() }));
            }
            right -= TOOL;
            if icon_button_at(ui, t, at(right - 30.0), ph::FOLDER_PLUS, "New folder  (Ctrl+Shift+N)", true, false)
                .clicked()
            {
                self.actions.push(Action::NewFolder);
            }
        }
        if path.width() > 20.0 {
            self.path_bar(ui, path);
        }
    }

    /// List, icons or columns: one control with three parts, or a single
    /// button that offers them.
    fn view_buttons(&mut self, ui: &mut Ui, right: &mut f32, y: f32, all: bool, folder: bool) {
        let t = self.t;
        const V: [(View, &str, &str, &str, &str); 5] = [
            (View::List, ph::LIST_BULLETS, "List", "List  (Ctrl+1)", "Ctrl+1"),
            (View::Icons, ph::SQUARES_FOUR, "Icons", "Icons  (Ctrl+2)", "Ctrl+2"),
            (View::Columns, ph::COLUMNS, "Columns", "Columns  (Ctrl+3)", "Ctrl+3"),
            (View::Compact, ph::DOTS_SIX, "Compact", "Compact  (Ctrl+4)", "Ctrl+4"),
            (View::Tiles, ph::ROWS, "Tiles", "Tiles  (Ctrl+5)", "Ctrl+5"),
        ];
        // Columns follow a path, which the Trash and a search do not have.
        let now = self.folder_view().view;
        let now = if now == View::Columns && !folder { View::List } else { now };
        let fits = |v: View| v != View::Columns || folder;
        if !all {
            let b = Rect::from_min_size(pos2(*right - 30.0, y - 15.0), vec2(30.0, 30.0));
            let glyph = V.iter().find(|v| v.0 == now).map_or(ph::LIST_BULLETS, |v| v.1);
            let q = icon_button_at(ui, t, b, glyph, "How files are shown", true, false);
            egui::Popup::menu(&q).show(|ui| {
                for (v, _, name, _, keys) in V.into_iter().filter(|v| fits(v.0)) {
                    self.pick(ui, if v == now { ph::CHECK } else { "\u{2003}" }, name, keys, Action::View(v));
                }
            });
            *right -= TOOL;
            return;
        }
        let r = Rect::from_min_size(pos2(*right - VIEWS, y - 15.0), vec2(VIEWS, 30.0));
        ui.painter().rect_filled(r, 8, t.hover);
        for (k, (v, glyph, _, tip, _)) in V.into_iter().enumerate() {
            let c = Rect::from_min_size(pos2(r.min.x + 3.0 + 30.0 * k as f32, r.min.y + 3.0), vec2(30.0, 24.0));
            let q = ui
                .interact(c, ui.scope_id().with(tip), if fits(v) { Sense::click() } else { Sense::hover() })
                .on_hover_text(tip);
            q.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, fits(v), v == now, tip));
            if v == now {
                ui.painter().rect_filled(c, 6, t.accent_soft);
            }
            let ink = if v == now {
                t.accent
            } else if !fits(v) {
                t.faint.gamma_multiply(0.6)
            } else if q.hovered() || q.has_focus() {
                t.text
            } else {
                t.dim
            };
            text(ui.painter(), c.center(), Align2::CENTER_CENTER, glyph, font(16.0), ink);
            if q.clicked() {
                self.actions.push(Action::View(v));
            }
        }
        *right -= VIEWS + 2.0;
    }

    /// Empty parts of the top act as a title bar: pull to move the window,
    /// click twice to fill the screen, right-click for the window's menu.
    pub(super) fn title_bar(&self, ui: &Ui, resp: &egui::Response) {
        if !self.cfg.own_frame {
            return;
        }
        let ctx = ui.ctx();
        if resp.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if resp.double_clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!self.edge.maximised()));
        }
        if resp.secondary_clicked()
            && let Some(p) = resp.interact_pointer_pos()
        {
            self.edge.menu(p, ctx.pixels_per_point());
        }
    }

    /// Minimise, maximise and close, in the order the desktop has them. Gives
    /// back where they end.
    pub(super) fn window_buttons(&mut self, ui: &Ui, from: f32, list: &[Button], right: bool, y: f32) -> f32 {
        let t = self.t;
        const W: f32 = 30.0;
        if list.is_empty() {
            return from;
        }
        let x = if right { from + 2.0 - W * list.len() as f32 } else { from - 2.0 };
        for (k, b) in list.iter().enumerate() {
            let c = Rect::from_center_size(pos2(x + W * (k as f32 + 0.5), y), vec2(26.0, 26.0));
            let big = self.edge.maximised();
            let (glyph, tip) = match b {
                Button::Minimise => (ph::MINUS, "Minimise"),
                Button::Maximise if big => (ph::CORNERS_IN, "Back to its size"),
                Button::Maximise => (ph::SQUARE, "Maximise"),
                Button::Close => (ph::X, "Close"),
            };
            let q = ui.interact(c, ui.scope_id().with(("window", k)), Sense::click()).on_hover_text(tip);
            q.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
            let over = q.hovered() || q.has_focus();
            let ink = if over && *b == Button::Close {
                ui.painter().circle_filled(c.center(), 12.0, t.crit);
                t.ink_on(t.crit)
            } else {
                ui.painter().circle_filled(c.center(), 12.0, if over { t.track } else { t.hover });
                t.text
            };
            text(ui.painter(), c.center(), Align2::CENTER_CENTER, glyph, bold(12.0), ink);
            if q.clicked() {
                use egui::ViewportCommand as V;
                ui.ctx().send_viewport_cmd(match b {
                    Button::Minimise => V::Minimized(true),
                    Button::Maximise => V::Maximized(!big),
                    Button::Close => V::Close,
                });
            }
        }
        if right { x - 8.0 } else { x + W * list.len() as f32 + 8.0 }
    }

    fn search_box(&mut self, ui: &mut Ui, r: Rect, id: egui::Id) {
        let t = self.t;
        let focused = ui.memory(|m| m.has_focus(id));
        ui.painter().rect_filled(r, 8, if focused { t.accent_soft } else { t.hover });
        text(
            ui.painter(),
            pos2(r.min.x + 15.0, r.center().y),
            Align2::CENTER_CENTER,
            ph::MAGNIFYING_GLASS,
            font(14.0),
            t.dim,
        );
        let has = !self.tab().filter.is_empty();
        let field =
            Rect::from_min_max(pos2(r.min.x + 27.0, r.min.y), pos2(r.max.x - if has { 24.0 } else { 6.0 }, r.max.y));
        let mut s = std::mem::take(&mut self.tab_mut().filter);
        let edit = TextEdit::singleline(&mut s)
            .id(id)
            .frame(egui::Frame::NONE)
            .hint_text("Search")
            .margin(vec2(0.0, 0.0))
            .align(Align2::LEFT_CENTER);
        let resp = place(ui, field, edit);
        self.tab_mut().filter = s;
        if resp.changed() {
            self.tab_mut().stale_rows = true;
        }
        if has {
            let x = Rect::from_center_size(pos2(r.max.x - 14.0, r.center().y), vec2(20.0, 20.0));
            let q = ui.interact(x, id.with("clear"), Sense::click()).on_hover_text("Clear  (Esc)");
            named(&q, "Clear the search");
            text(ui.painter(), x.center(), Align2::CENTER_CENTER, ph::X, font(12.0), t.dim);
            if q.clicked() {
                self.tab_mut().filter.clear();
                self.tab_mut().stale_rows = true;
            }
        }
        if self.focus_search {
            self.focus_search = false;
            resp.request_focus();
            // The first typed letter is already in: continue after it.
            let end = self.tab().filter.chars().count();
            let mut st = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            let at = egui::text::CCursor::new(end);
            st.cursor.set_char_range(Some(egui::text::CCursorRange::one(at)));
            TextEdit::store_state(ui.ctx(), id, st);
        }
        if !(focused || resp.lost_focus()) {
            return;
        }
        let (enter, esc, down) =
            ui.input(|i| (struck(i, Key::Enter), i.key_pressed(Key::Escape), i.key_pressed(Key::ArrowDown)));
        if esc {
            self.tab_mut().filter.clear();
            self.tab_mut().stale_rows = true;
            ui.memory_mut(|m| m.surrender_focus(id));
        } else if down {
            ui.memory_mut(|m| m.surrender_focus(id));
            self.walk(isize::MIN / 2, false);
        } else if enter {
            self.search_below();
            ui.memory_mut(|m| m.surrender_focus(id));
        }
    }

    /// Search the folders below for what is in the search field.
    pub(super) fn search_below(&mut self) {
        let query = self.tab().filter.trim().to_string();
        if query.is_empty() {
            return;
        }
        let root = match &self.tab().loc {
            Loc::Folder(p) => p.clone(),
            Loc::Search { root, .. } => root.clone(),
            _ => return,
        };
        self.actions.push(Action::Go(Loc::Search { root, text: query }));
    }

    fn path_bar(&mut self, ui: &mut Ui, r: Rect) {
        let t = self.t;
        if let Some((mut s, mut started)) = self.path_edit.take() {
            let id = ui.make_persistent_id("path");
            ui.painter().rect_filled(r, 8, t.accent_soft);
            let resp = place(
                ui,
                r.shrink2(vec2(8.0, 0.0)),
                TextEdit::singleline(&mut s)
                    .id(id)
                    .frame(egui::Frame::NONE)
                    .align(Align2::LEFT_CENTER)
                    .margin(vec2(0.0, 0.0)),
            );
            if !started {
                started = true;
                resp.request_focus();
                let mut st = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                // All selected, so that typing starts a new path and an arrow
                // key goes on with this one.
                let (from, end) = (egui::text::CCursor::new(0), egui::text::CCursor::new(s.chars().count()));
                st.cursor.set_char_range(Some(if s == "/" {
                    egui::text::CCursorRange::one(end)
                } else {
                    egui::text::CCursorRange::two(from, end)
                }));
                TextEdit::store_state(ui.ctx(), id, st);
            } else if resp.lost_focus() {
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    let typed = s.trim();
                    let p = match typed.strip_prefix('~') {
                        Some(rest) => crate::core::places::home().join(rest.trim_start_matches('/')),
                        None => PathBuf::from(typed),
                    };
                    let q = p.clone();
                    let limit = Duration::from_millis(500);
                    if within(limit, move || q.is_file()).unwrap_or(false) {
                        self.actions.push(Action::GoSelect(p));
                    } else if p.is_absolute() {
                        // Tidies up "a/../b" and the trailing slash.
                        let q = p.clone();
                        let p = within(limit, move || q.canonicalize().ok()).flatten().unwrap_or(p);
                        self.actions.push(Action::Go(Loc::Folder(p)));
                    } else {
                        self.say_error("Type a full path, starting with / or ~.".into());
                    }
                }
                return;
            }
            self.path_edit = Some((s, started));
            return;
        }

        let crumbs: Vec<(String, Option<Loc>)> = match self.tab().loc.clone() {
            Loc::Overview => vec![("Overview".into(), None)],
            Loc::Recent => vec![("Recent".into(), None)],
            Loc::Trash => vec![("Trash".into(), None)],
            Loc::Folder(p) => self.crumbs(&p).into_iter().map(|(n, p)| (n, Some(Loc::Folder(p)))).collect(),
            Loc::Search { root, text } => {
                vec![(self.name_of(&root), Some(Loc::Folder(root))), (format!("“{text}”"), None)]
            }
            Loc::Space { root, rel } => {
                let mut v = vec![(self.name_of(&root), Some(Loc::Space { root: root.clone(), rel: Vec::new() }))];
                for i in 0..rel.len() {
                    v.push((
                        rel[i].to_string_lossy().into_owned(),
                        Some(Loc::Space { root: root.clone(), rel: rel[..=i].to_vec() }),
                    ));
                }
                v
            }
        };
        let back = ui.interact(r, ui.scope_id().with("crumbs"), BACK);
        self.title_bar(ui, &back);
        // With our own title bar the last part of the path is there for this.
        if back.clicked()
            && !self.cfg.own_frame
            && let Loc::Folder(at) = &self.tab().loc
        {
            let mut s = at.to_string_lossy().into_owned();
            if !s.ends_with('/') {
                s.push('/');
            }
            self.path_edit = Some((s, false));
        }
        // If the path is too long, drop parts from the middle.
        let last = crumbs.len() - 1;
        let sep = 16.0;
        let w: Vec<f32> = crumbs
            .iter()
            .enumerate()
            .map(|(i, (n, _))| {
                width(ui.painter(), n, if i == last { bold(13.5) } else { font(13.0) }).min(220.0) + 12.0
            })
            .collect();
        let mut from = 1;
        let mut total: f32 = w.iter().sum::<f32>() + sep * last as f32;
        while total > r.width() - 10.0 && from < last {
            total -= w[from] + sep;
            from += 1;
        }
        let p = ui.painter().with_clip_rect(r);
        let mut x = r.min.x;
        let y = r.center().y;
        for i in std::iter::once(0).chain(from.max(1)..=last) {
            if i > last || (i == 0 && total > r.width() + 40.0 && last > 0) {
                continue;
            }
            if x > r.min.x {
                let gap = if i == from && from > 1 { "…" } else { ph::CARET_RIGHT };
                text(&p, pos2(x + sep / 2.0, y), Align2::CENTER_CENTER, gap, font(11.0), t.faint);
                x += sep;
            }
            let (name, loc) = &crumbs[i];
            let cell = Rect::from_min_size(pos2(x, r.min.y + 2.0), vec2(w[i].min(r.max.x - x), r.height() - 4.0));
            let resp = ui.interact(cell, ui.scope_id().with(("crumb", i)), Sense::click_and_drag());
            named(&resp, name);
            // Any part of the path can be pulled to the bookmarks.
            if let (Some(Loc::Folder(at)), true) = (loc, resp.drag_started_by(egui::PointerButton::Primary)) {
                resp.dnd_set_drag_payload(DragPlace {
                    name: name.clone(),
                    uri: thumbs::uri(at),
                    path: Some(at.clone()),
                    from: None,
                });
            }
            let dropping = resp.dnd_hover_payload::<Dragged>().is_some();
            if (resp.hovered() && loc.is_some() && i != last) || dropping {
                p.rect_filled(cell, 6, if dropping { t.accent_soft } else { t.hover });
            }
            elided(
                &p,
                pos2(x + 6.0, y),
                cell.width() - 10.0,
                name,
                if i == last { bold(13.5) } else { font(13.0) },
                if i == last { t.text } else { t.dim },
            );
            if let Some(l) = loc {
                if let (Some(f), Loc::Folder(to)) = (resp.dnd_release_payload::<Dragged>(), l) {
                    self.actions.push(Action::Drop { items: f.items.clone(), to: to.clone() });
                }
                if resp.clicked() && i != last {
                    self.actions.push(Action::Go(l.clone()));
                } else if let (true, Loc::Folder(at)) = (resp.clicked(), l) {
                    let mut s = at.to_string_lossy().into_owned();
                    if !s.ends_with('/') {
                        s.push('/');
                    }
                    self.path_edit = Some((s, false));
                }
                if resp.middle_clicked() {
                    self.actions.push(Action::NewTab(l.clone()));
                }
            }
            x += w[i];
        }
    }

    fn main_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(240.0);
        let mut acts: Vec<Action> = Vec::new();
        let item = |ui: &mut Ui, label: &str, keys: &str| {
            let r = ui.add(egui::Button::new(label).shortcut_text(keys));
            named(&r, plain(label));
            r.clicked()
        };
        let tick_item = |ui: &mut Ui, on: bool, label: &str, keys: &str| {
            ticked(ui.add(egui::Button::new(tick(on, label)).shortcut_text(keys)), on, label).clicked()
        };
        let with = |glyph: &str, label: &str| format!("{glyph}  {label}");
        if item(ui, &with(ph::TABS, "New tab"), "Ctrl+T") {
            acts.push(Action::NewTab(self.first_place()));
        }
        if item(
            ui,
            &with(ph::SQUARE_SPLIT_HORIZONTAL, if self.panes.is_some() { "One side only" } else { "Two sides" }),
            "F3",
        ) {
            acts.push(Action::Split);
        }
        if item(ui, &with(ph::APP_WINDOW, "New window"), "Ctrl+N") {
            acts.push(Action::NewWindow);
        }
        if self.tab().loc.folder().is_some() {
            more_menu(ui, ph::FILE_PLUS, "New", false, |ui| self.new_menu(ui));
            if item(ui, &with(ph::CLIPBOARD, "Paste"), "Ctrl+V") {
                acts.push(Action::Paste);
            }
        }
        let undo = self.undo.last().map(|u| format!("Undo {}", u.label.to_lowercase()));
        ui.add_enabled_ui(undo.is_some(), |ui| {
            if item(ui, &with(ph::ARROW_COUNTER_CLOCKWISE, undo.as_deref().unwrap_or("Undo")), "Ctrl+Z") {
                acts.push(Action::Undo);
            }
        });
        ui.separator();
        if let Some(p) = self.tab().loc.folder().map(|p| p.to_path_buf()) {
            if item(ui, &with(ph::CHART_PIE_SLICE, "What is using the space"), "Ctrl+U") {
                acts.push(Action::Go(Loc::Space { root: p.clone(), rel: Vec::new() }));
            }
            if item(ui, &with(ph::INFO, "Properties"), "Alt+Enter") {
                acts.push(Action::Properties(vec![p]));
            }
            ui.separator();
        }
        more_menu(ui, ph::SORT_ASCENDING, "Sort by", false, |ui| self.sort_menu(ui));
        self.view_lines(ui);
        more_menu(ui, ph::COLUMNS, "Columns in the list", true, |ui| self.columns_menu(ui));
        if tick_item(ui, self.cfg.hidden, "Show hidden files", "Ctrl+H") {
            acts.push(Action::ToggleHidden);
        }
        if tick_item(ui, self.cfg.folder_sizes, "Show folder sizes", "") {
            acts.push(Action::ToggleSizes);
        }
        if tick_item(ui, self.cfg.preview, "Show preview", "Ctrl+I") {
            acts.push(Action::TogglePreview);
        }
        ui.separator();
        self.app_size_row(ui, true);
        if item(ui, &with(ph::LIST_CHECKS, "File jobs"), "Ctrl+J") {
            acts.push(Action::ShowJobs);
        }
        if item(ui, &with(ph::GEAR_SIX, "Settings…"), "Ctrl+,") {
            acts.push(Action::Settings);
        }
        if item(ui, &with(ph::KEYBOARD, "Keyboard shortcuts"), "F1") {
            acts.push(Action::Shortcuts);
            ui.close();
        }
        if !acts.is_empty() {
            ui.close();
            self.actions.append(&mut acts);
        }
    }

    /// The size of everything, not only of the icons.
    pub(super) fn app_size_row(&mut self, ui: &mut Ui, in_menu: bool) {
        let t = self.t;
        // A menu is as wide as its lines need. All there is room for would be
        // half the window.
        let w = if in_menu { ui.min_rect().width() } else { ui.available_width() };
        let (r, _) = ui.allocate_exact_size(vec2(w.max(200.0), 30.0), Sense::hover());
        let (x, y) = (r.max.x - 4.0, r.center().y);
        // In line with what is above and below it.
        let (indent, label) = if in_menu {
            (ui.spacing().button_padding.x, format!("{}  App size", ph::MAGNIFYING_GLASS_PLUS))
        } else {
            (0.0, "App size".into())
        };
        text(ui.painter(), pos2(r.min.x + indent, y), Align2::LEFT_CENTER, label, font(13.0), t.text);
        for (at, glyph, by, tip) in [
            (x - 13.0, ph::PLUS, 1, "Everything larger  (Ctrl+Alt and +)"),
            (x - 91.0, ph::MINUS, -1, "Everything smaller  (Ctrl+Alt and −)"),
        ] {
            if icon_button_at(ui, t, Rect::from_center_size(pos2(at, y), vec2(26.0, 26.0)), glyph, tip, true, false)
                .clicked()
            {
                self.actions.push(Action::AppSize(by));
            }
        }
        let c = Rect::from_center_size(pos2(x - 52.0, y), vec2(50.0, 24.0));
        let q =
            ui.interact(c, ui.scope_id().with("usual"), Sense::click()).on_hover_text("Back to 100 %  (Ctrl+Alt+0)");
        named(&q, "App size back to 100 %");
        text(
            ui.painter(),
            c.center(),
            Align2::CENTER_CENTER,
            format!("{:.0} %", self.cfg.app_size * 100.0),
            font(13.0),
            if q.hovered() { t.accent } else { t.text },
        );
        if q.clicked() {
            self.actions.push(Action::AppSize(0));
        }
    }

    /// Smaller, a slider, larger. Works on whichever view is shown.
    fn zoom_bar(&mut self, ui: &mut Ui, r: Rect) {
        let t = self.t;
        let mut f = self.folder_view();
        let (now, range) = f.size();
        let (lo, hi) = (range.start().ln(), range.end().ln());
        let y = r.center().y;
        for (x, glyph, by, tip) in [
            (r.min.x + 9.0, ph::MINUS, -1, "Smaller  (Ctrl and −)"),
            (r.max.x - 9.0, ph::PLUS, 1, "Larger  (Ctrl and +)"),
        ] {
            let b = Rect::from_center_size(pos2(x, y), vec2(18.0, 18.0));
            let q = ui.interact(b, ui.scope_id().with(tip), Sense::click()).on_hover_text(tip);
            named(&q, tip);
            text(
                ui.painter(),
                b.center(),
                Align2::CENTER_CENTER,
                glyph,
                font(11.0),
                if q.hovered() { t.text } else { t.dim },
            );
            if q.clicked() {
                self.actions.push(Action::Zoom(by));
            }
        }
        let track = Rect::from_min_max(pos2(r.min.x + 25.0, y - 1.5), pos2(r.max.x - 25.0, y + 1.5));
        let resp = ui
            .interact(track.expand2(vec2(5.0, 9.0)), ui.scope_id().with("zoom"), Sense::click_and_drag())
            .on_hover_text("Size of the icons  (Ctrl and wheel)");
        if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.dragged() || resp.clicked()) {
            // Even steps look even when each is a share of the size before.
            let k = ((p.x - track.min.x) / track.width()).clamp(0.0, 1.0);
            *now = (lo + (hi - lo) * k).exp().round();
            self.choose_size(*now);
        }
        let x = track.min.x + track.width() * ((now.ln() - lo) / (hi - lo)).clamp(0.0, 1.0);
        ui.painter().rect_filled(track, 1.5, t.line);
        ui.painter().rect_filled(track.with_max_x(x), 1.5, t.accent);
        ui.painter().circle(pos2(x, y), 5.0, t.accent, egui::Stroke::new(1.5, t.bg));
        let now = *now;
        resp.widget_info(|| egui::WidgetInfo::slider(true, now as f64, "Size of the icons"));
    }

    /// Working as root is easy to forget, and nothing stops a mistake then.
    pub(super) fn root_bar(&self, ui: &mut Ui) {
        let r = ui.max_rect();
        ui.painter().rect_filled(r, 0, self.t.crit);
        let ink = self.t.ink_on(self.t.crit);
        let s = format!(
            "{}  You are working as root. Changes here can damage the system. Close this window when you are done.",
            ph::WARNING
        );
        elided(ui.painter(), pos2(r.min.x + 14.0, r.center().y), r.width() - 28.0, &s, bold(12.5), ink);
    }

    /// The name above each of two sides, and which one the keys go to.
    pub(super) fn pane_head(&mut self, ui: &mut Ui, i: usize) {
        let t = self.t;
        let r = ui.max_rect();
        let on = i == self.active;
        ui.painter().rect_filled(r, 0, if on { t.accent_soft } else { t.side });
        bottom_line(ui.painter(), r, if on { t.accent } else { t.line });
        let x = Rect::from_center_size(pos2(r.max.x - 15.0, r.center().y), vec2(20.0, 20.0));
        let name = self.loc_name(&self.tabs[i].loc);
        elided(
            ui.painter(),
            pos2(r.min.x + 14.0, r.center().y),
            r.width() - 44.0,
            &name,
            if on { bold(12.5) } else { font(12.5) },
            if on { t.text } else { t.dim },
        );
        let q = ui.interact(x, ui.scope_id().with("close"), Sense::click()).on_hover_text("Close this side");
        named(&q, "Close this side");
        text(
            ui.painter(),
            x.center(),
            Align2::CENTER_CENTER,
            ph::X,
            font(11.0),
            if q.hovered() { t.text } else { t.dim },
        );
        if q.clicked() {
            self.actions.push(Action::CloseTab(i));
        }
    }

    pub(super) fn tab_strip(&mut self, ui: &mut Ui) {
        let t = self.t;
        let r = ui.max_rect();
        let n = self.tabs.len();
        let w = ((r.width() - 16.0) / n as f32).min(230.0);
        bottom_line(ui.painter(), r, t.line);
        for i in 0..n {
            let c =
                Rect::from_min_size(pos2(r.min.x + 8.0 + w * i as f32, r.min.y + 4.0), vec2(w - 4.0, r.height() - 8.0));
            let on = i == self.active;
            // The other of two sides is open too, but not the one in use.
            let shown = self.panes.is_some_and(|p| p.contains(&self.tabs[i].id));
            let id = ui.scope_id().with(("tab", self.tabs[i].id));
            let resp = ui.interact(c, id, Sense::click());
            if on {
                ui.painter().rect_filled(c, 7, t.bg);
            } else if resp.hovered() || resp.has_focus() || shown {
                ui.painter().rect_filled(c, 7, t.hover);
            }
            let name = self.loc_name(&self.tabs[i].loc);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, &name));
            elided(
                ui.painter(),
                pos2(c.min.x + 12.0, c.center().y),
                c.width() - 38.0,
                &name,
                if on { bold(12.5) } else { font(12.5) },
                if on { t.text } else { t.dim },
            );
            let x = Rect::from_center_size(pos2(c.max.x - 14.0, c.center().y), vec2(20.0, 20.0));
            let close = ui.interact(x, id.with("close"), Sense::click());
            named(&close, &format!("Close the tab {name}"));
            if on || resp.contains_pointer() {
                if close.hovered() {
                    ui.painter().rect_filled(x, 5, t.hover);
                }
                text(ui.painter(), x.center(), Align2::CENTER_CENTER, ph::X, font(11.0), t.dim);
            }
            if close.clicked() || resp.middle_clicked() {
                self.actions.push(Action::CloseTab(i));
            } else if resp.clicked() {
                self.actions.push(Action::SwitchTab(i));
            }
            // Hold a drag over a tab to switch to it.
            if resp.dnd_hover_payload::<Dragged>().is_some() && !on {
                self.actions.push(Action::SwitchTab(i));
            }
        }
    }

    pub(super) fn status(&mut self, ui: &mut Ui) {
        let t = self.t;
        let r = ui.max_rect();
        let p = ui.painter().clone();
        top_line(&p, r, t.line);
        let y = r.center().y + 0.5;
        let tab = self.tab();
        let mut left = String::new();
        if tab.loc.lists() {
            let n = tab.rows.len() as u64;
            left = fmt::plural(n, "item", "items");
            if !tab.selected.is_empty() {
                let mut size = 0;
                let mut files = 0;
                for &i in &tab.selected {
                    let e = &tab.listing.entries[i as usize];
                    if !e.is_dir() {
                        size += e.size;
                        files += 1;
                    }
                }
                left = format!("{} of {} selected", fmt::count(tab.selected.len() as u64), fmt::count(n));
                if files > 0 {
                    left += &format!(", {}", fmt::bytes(size));
                }
            } else if !tab.filter.is_empty() {
                left += " match";
            }
            if let Some(s) = &tab.search {
                use std::sync::atomic::Ordering::Relaxed;
                let state = if tab.loading.is_some() { "searching" } else { "searched" };
                left += &format!("  ·  {state} {}", fmt::plural(s.seen.load(Relaxed), "name", "names"));
                if s.found.load(Relaxed) as usize >= crate::core::search::LIMIT {
                    left += ", stopped at the first 20,000";
                }
            }
        }
        let lists = tab.loc.lists();
        // In a narrow window the count and the free space matter most.
        let slider = lists && r.width() > 420.0;
        let mut end = r.max.x - if slider { 158.0 } else { 14.0 };
        let disks = self.snapshot();
        let at = match &tab.loc {
            Loc::Search { root, .. } => Some(root.clone()),
            l => l.folder().map(|p| p.to_path_buf()).or_else(|| l.space_path()),
        };
        if let Some((_, v)) = at.and_then(|p| self.volume_of(&disks, &p))
            && let Some(u) = v.usage
        {
            let free = format!("{} free", fmt::bytes(u.free));
            let whole = format!("{}: {free} of {}", v.name, fmt::bytes(u.total));
            let need = width(&p, &left, font(12.0)) + width(&p, &whole, font(12.0)) + 140.0;
            let roomy = need < end - r.min.x;
            if roomy {
                let bar = Rect::from_min_max(pos2(end - 70.0, y - 3.0), pos2(end, y + 3.0));
                meter(&p, bar, u.fraction(), t.meter(level(u.fraction())));
                end -= 80.0;
            }
            end =
                text(&p, pos2(end, y), Align2::RIGHT_CENTER, if roomy { whole } else { free }, font(12.0), t.dim).min.x;
        }
        elided(&p, pos2(r.min.x + 14.0, y), end - r.min.x - 30.0, &left, font(12.0), t.dim);
        if slider {
            self.zoom_bar(ui, Rect::from_min_max(pos2(r.max.x - 144.0, r.min.y + 2.0), pos2(r.max.x - 8.0, r.max.y)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_toolbar_always_fits() {
        for w in (120..2600).step_by(7).map(|w| w as f32) {
            for (lists, folder) in [(false, false), (true, false), (true, true)] {
                let (f, path) = Fit::for_width(w, lists, folder);
                let mut used = 3.0 * TOOL + 24.0 + path + if f.up { TOOL } else { 0.0 };
                if lists {
                    used +=
                        if f.search > 0.0 { f.search + 8.0 } else { TOOL } + if f.views { VIEWS + 8.0 } else { TOOL };
                }
                used += if folder && f.tools { 2.0 * TOOL + 6.0 } else { 0.0 };
                assert!(used <= w + 0.5 || w < 290.0, "{w}: {f:?} needs {used}");
                assert!(path >= 60.0 || w < 290.0, "{w}: no room for the path");
            }
        }
        let wide = Fit::for_width(1400.0, true, true).0;
        assert!(wide.tools && wide.views && wide.up && wide.search == 260.0);
    }
}
