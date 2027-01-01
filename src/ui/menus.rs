//! Everything on the right mouse button.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Rect, Response, Ui, pos2, vec2};
use egui_phosphor::regular as ph;

use super::chooser::Purpose;
use super::sidebar::Section;
use super::theme::{font, more_menu, named, text};
use super::{Action, App, Loc, Msg, icons, thread};
use crate::core::actions::{self, Custom, Item};
use crate::core::apps;
use crate::core::archive;
use crate::core::config::View;
use crate::core::dates::{Clock, Dates, Days, Style};
use crate::core::kinds::classify;
use crate::core::listing::SortKey;
use crate::core::newfile::{self, Group, NewFile};
use crate::core::views::FolderView;

/// What the open menu was opened on.
#[derive(Default)]
pub struct Menu {
    pub id: u64,
    /// Since when it is open.
    since: Option<Instant>,
    actions: Vec<Custom>,
    /// Those that were found when the menu was already being read. They stand
    /// at the end, as nothing may move away from under the pointer.
    late: Vec<Custom>,
    sel: Vec<Item>,
    here: PathBuf,
}

pub fn tick(on: bool, s: &str) -> String {
    format!("{}  {s}", if on { ph::CHECK } else { "\u{2003}" })
}

/// Screen readers get the name of such a line and whether it is ticked.
pub fn ticked(r: Response, on: bool, name: &str) -> Response {
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, name));
    r
}

/// The words of such a line, without the picture that a screen reader cannot say.
pub fn plain(line: &str) -> &str {
    line.split_once("  ").map_or(line, |(_, s)| s)
}

pub(super) const CLOCKS: [(Clock, &str); 3] =
    [(Clock::Desktop, "Clock as on the desktop"), (Clock::H12, "12-hour clock"), (Clock::H24, "24-hour clock")];

impl App {
    /// Work out which of the user's own actions belong in the menu. Those that
    /// have to ask another program first join it a moment later.
    pub(super) fn prepare_menu(&mut self, space: bool) {
        self.menu = Menu { id: self.menu.id + 1, ..Menu::default() };
        let tab = self.tab();
        let sel: Vec<Item> = if space {
            Vec::new()
        } else {
            tab.rows
                .iter()
                .filter(|i| tab.selected.contains(i))
                .map(|&i| Item { path: tab.listing.path_of(i as usize), dir: tab.listing.entries[i as usize].is_dir() })
                .collect()
        };
        let here = match &tab.loc {
            Loc::Folder(p) => p.clone(),
            Loc::Search { root, .. } => sel.first().and_then(|i| i.path.parent()).unwrap_or(root).to_path_buf(),
            Loc::Recent => match sel.first().and_then(|i| i.path.parent()) {
                Some(p) => p.to_path_buf(),
                None => return,
            },
            _ => return,
        };
        self.set_menu(sel, here);
    }

    /// The same for a folder that is not in the list, such as a bookmark.
    fn set_menu(&mut self, sel: Vec<Item>, here: PathBuf) {
        self.menu.since = Some(Instant::now());
        let (ready, maybe) = actions::fitting(&self.custom, &sel, &here);
        self.menu.actions = ready;
        if !maybe.is_empty() {
            let (id, out, sel, here) = (self.menu.id, self.out.clone(), sel.clone(), here.clone());
            thread("menu", move || out.send(Msg::MenuAsked(id, actions::asked(maybe, &sel, &here))));
        }
        self.menu.sel = sel;
        self.menu.here = here;
    }

    /// The menu of a row, or of the empty space around them. A click opens it
    /// at the pointer, the menu key beside the row.
    pub(super) fn menu_popup(&mut self, resp: &Response, by_key: bool, space: bool) -> egui::Popup<'static> {
        if resp.secondary_clicked() {
            self.menu_at = None;
        }
        if by_key {
            self.menu_key = false;
            self.menu_focus = true;
            self.prepare_menu(space);
            let r = resp.rect;
            let at = if space { r.min + vec2(24.0, 24.0) } else { pos2(r.min.x + 40.0, r.max.y - 4.0) };
            self.menu_at = Some((resp.id, at));
            egui::Popup::open_id(&resp.ctx, egui::Popup::default_response_id(resp));
        }
        let p = egui::Popup::context_menu(resp);
        match self.menu_at {
            Some((id, at)) if id == resp.id => p.at_position(at),
            _ => p,
        }
    }

    /// The arrow keys start at the first entry.
    fn first(&mut self, r: &Response) {
        if std::mem::take(&mut self.menu_focus) {
            r.request_focus();
        }
    }

    pub(super) fn pick(&mut self, ui: &mut Ui, glyph: &str, label: &str, keys: &str, a: Action) {
        let r = ui.add(egui::Button::new(format!("{glyph}  {label}")).shortcut_text(keys));
        // Without the picture, which a screen reader cannot say.
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        self.first(&r);
        if r.clicked() {
            self.actions.push(a);
            ui.close();
        }
    }

    /// A line with the icon of a program.
    pub(super) fn program_line(&mut self, ui: &mut Ui, icon: &str, label: &str, glyph: &str) -> Response {
        let resp = ui.add(egui::Button::new(format!("\u{2003}  {label}")));
        let at = Rect::from_center_size(
            pos2(resp.rect.min.x + ui.spacing().button_padding.x + 6.5, resp.rect.center().y),
            vec2(17.0, 17.0),
        );
        let p = ui.painter().clone();
        if icon.is_empty() || !self.sys.paint(&p, at, &format!("name:{icon}"), || vec![icon.to_string()], 1.0) {
            text(&p, at.center(), Align2::CENTER_CENTER, glyph, font(14.0), self.t.text);
        }
        resp
    }

    /// More actions that fit, after a look at the files.
    pub(super) fn more_in_menu(&mut self, more: Vec<Custom>) {
        let m = &mut self.menu;
        let soon = m.since.is_some_and(|t| t.elapsed() < Duration::from_millis(200));
        if soon { &mut m.actions } else { &mut m.late }.extend(more);
    }

    /// The user's own actions, and those made for Nemo.
    fn custom_lines(&mut self, ui: &mut Ui) {
        self.actions_in_menu(ui, self.menu.actions.clone());
    }

    fn late_lines(&mut self, ui: &mut Ui) {
        if !self.menu.late.is_empty() {
            ui.separator();
            self.actions_in_menu(ui, self.menu.late.clone());
        }
    }

    fn actions_in_menu(&mut self, ui: &mut Ui, all: Vec<Custom>) {
        for a in all {
            let r = self.program_line(ui, &a.icon, &a.name, ph::LIGHTNING);
            if r.clicked() {
                self.actions.push(Action::Custom(Box::new(a), self.menu.sel.clone(), self.menu.here.clone()));
                ui.close();
            }
        }
    }

    fn open_with(&mut self, ui: &mut Ui, paths: &[PathBuf], dir: bool) {
        more_menu(ui, ph::APP_WINDOW, "Open with", false, |ui| {
            ui.set_min_width(200.0);
            let first = &paths[0];
            // No extension contains a slash, so this cannot be mistaken for one.
            let key = if dir {
                "/".into()
            } else {
                first.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
            };
            if !self.programs.contains_key(&key) {
                // Reads many small files, and looks at one that may be far away.
                self.programs.insert(key.clone(), None);
                let (out, key, first) = (self.out.clone(), key.clone(), first.clone());
                thread("apps", move || out.send(Msg::Apps(key, apps::apps_for(&first))));
            }
            // Nothing to click on before that, as it would move away.
            let Some(all) = self.programs.get(&key).cloned().flatten() else {
                ui.label(egui::RichText::new("Looking for apps…").color(self.t.dim));
                return;
            };
            for a in all {
                if self.program_line(ui, &a.icon, &a.name, ph::CUBE).clicked() {
                    self.actions.push(Action::OpenWith(a, paths.to_vec()));
                    ui.close();
                }
            }
            ui.separator();
            self.pick(ui, ph::DOTS_THREE, "Other app…", "", Action::OtherApp(paths.to_vec()));
        });
    }

    fn extract_lines(&mut self, ui: &mut Ui, paths: &[PathBuf], dir: bool) {
        let named = |p: &PathBuf| p.file_name().is_some_and(|n| archive::looks_like_one(&n.to_string_lossy()));
        if dir || !paths.iter().all(named) {
            return;
        }
        // Results of a search can be in many places: next to the first one.
        let Some(to) = self.tab().loc.folder().or_else(|| paths[0].parent()).map(Path::to_path_buf) else { return };
        let items = paths.to_vec();
        self.pick(
            ui,
            ph::FOLDER_SIMPLE_PLUS,
            "Extract here",
            "",
            Action::Extract { items: items.clone(), to: to.clone(), own_folder: false },
        );
        more_menu(ui, ph::FILE_ARCHIVE, "Extract", false, |ui| {
            ui.set_min_width(190.0);
            self.pick(
                ui,
                ph::FOLDER_PLUS,
                "Into a new folder",
                "",
                Action::Extract { items: items.clone(), to, own_folder: true },
            );
            let one = items.len() == 1;
            self.pick(ui, ph::FOLDER_OPEN, "Choose a folder…", "", Action::AskWhere(Purpose::Extract, items));
            if one {
                self.pick(ui, ph::LIST_CHECKS, "Only some files…", "Space", Action::QuickLook);
            }
        });
    }

    pub(super) fn new_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(210.0);
        self.pick(ui, ph::FOLDER, "Folder", "Ctrl+Shift+N", Action::NewFolder);
        if self.new_files.is_none() {
            let out = self.out.clone();
            thread("templates", move || out.send(Msg::NewFiles(newfile::all())));
            // Asked for once; the lines come a moment later.
            self.new_files = Some(Vec::new());
        }
        let all = self.new_files.clone().unwrap_or_default();
        let mut group = None;
        for f in all {
            if group.replace(f.group) != Some(f.group) {
                ui.separator();
                if f.group == Group::Templates {
                    ui.label(egui::RichText::new("Your templates").color(self.t.dim).size(11.5));
                }
            }
            self.new_line(ui, f);
        }
        ui.separator();
        let tip = "Any file you put into this folder shows up in this menu.";
        let r = ui.button(format!("{}  Add your own types…", ph::PLUS)).on_hover_text(tip);
        named(&r, "Add your own types…");
        if r.clicked() {
            self.actions.push(Action::OpenTemplates);
            ui.close();
        }
    }

    fn new_line(&mut self, ui: &mut Ui, f: NewFile) {
        let glyph = icons::class_glyph(classify(f.name.as_bytes()));
        let label = f.label.clone();
        self.pick(ui, glyph, &label, "", Action::NewFile(Box::new(f)));
    }

    pub(super) fn sort_menu(&mut self, ui: &mut Ui) {
        let (sort, descending) = self.order(&self.tab().loc);
        for k in [SortKey::Name].into_iter().chain(SortKey::COLUMNS) {
            let arrow = match (sort == k, descending) {
                (false, _) => "\u{2003}",
                (_, true) => ph::ARROW_DOWN,
                (_, false) => ph::ARROW_UP,
            };
            let r = ui.button(format!("{arrow}  {}", k.title()));
            named(&r, k.title());
            if r.clicked() {
                self.actions.push(Action::Sort(k));
                ui.close();
            }
        }
    }

    /// For a place that is shown in another way than usual.
    pub(super) fn view_lines(&mut self, ui: &mut Ui) {
        if self.folder_view() != FolderView::usual(&self.cfg) {
            self.pick(ui, ph::CHECKS, "Make this the usual view", "", Action::MakeViewUsual);
            self.pick(ui, ph::ARROW_COUNTER_CLOCKWISE, "Back to the usual view", "", Action::UseUsualView);
        }
    }

    /// Ticks for the columns. Stays open, to change several in one go.
    pub(super) fn columns_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(170.0);
        for k in SortKey::COLUMNS {
            let at = self.cfg.columns.iter().position(|c| c.0 == k);
            if ticked(ui.button(tick(at.is_some(), k.title())), at.is_some(), k.title()).clicked() {
                match at {
                    Some(i) => drop(self.cfg.columns.remove(i)),
                    None => self.cfg.columns.push((k, self.usual_width(k))),
                }
            }
        }
        ui.separator();
        let r = ui.button(tick(false, "Back to the usual ones"));
        named(&r, "Back to the usual ones");
        if r.clicked() {
            self.cfg.columns = crate::core::config::Config::default().columns;
            self.fit_dates();
            ui.close();
        }
        ui.separator();
        more_menu(ui, ph::CALENDAR_BLANK, "How dates look", true, |ui| self.dates_menu(ui));
    }

    /// Every way to write a date, each with this moment as the example.
    pub(super) fn date_styles(&self) -> [(Style, &'static str, String); 5] {
        let now = crate::core::fmt::now();
        let days = Days::new(now);
        Style::ALL.map(|style| {
            let name = match style {
                Style::Near => "Today and yesterday by name",
                Style::Short => "Short",
                Style::Long => "Long",
                Style::Numbers => "Numbers",
                Style::Iso => "Year first",
            };
            (style, name, Dates { style, ..self.cfg.dates }.form(self.desktop.clock_24h).text(now, &days))
        })
    }

    /// Stays open too, as the list next to it shows what each line does.
    fn dates_menu(&mut self, ui: &mut Ui) {
        let mut d = self.cfg.dates;
        for (style, name, example) in self.date_styles() {
            let r = ui.add(egui::Button::new(tick(d.style == style, name)).shortcut_text(&example));
            if ticked(r, d.style == style, &format!("{name}, {example}")).clicked() {
                d.style = style;
            }
        }
        ui.separator();
        for (on, name) in [(&mut d.weekday, "Day of the week"), (&mut d.seconds, "Seconds")] {
            if ticked(ui.button(tick(*on, name)), *on, name).clicked() {
                *on = !*on;
            }
        }
        ui.separator();
        for (clock, name) in CLOCKS {
            if ticked(ui.button(tick(d.clock == clock, name)), d.clock == clock, name).clicked() {
                d.clock = clock;
            }
        }
        if d != self.cfg.dates {
            self.actions.push(Action::Dates(d));
        }
    }

    fn open_columns(&mut self, ui: &mut Ui) {
        more_menu(ui, ph::COLUMNS, "Columns", true, |ui| self.columns_menu(ui));
    }

    /// Bookmark and pin, or the reverse if it already is.
    pub(super) fn keep_lines(&mut self, ui: &mut Ui, p: &Path, keys: &str) {
        if self.bookmarks.iter().any(|b| b.0.path.as_deref() == Some(p)) {
            self.pick(
                ui,
                ph::BOOKMARK_SIMPLE,
                "Remove bookmark",
                keys,
                Action::Unplace(Section::Bookmarks, crate::core::thumbs::uri(p)),
            );
        } else {
            self.pick(ui, ph::BOOKMARK_SIMPLE, "Bookmark this folder", keys, Action::Bookmark(p.into()));
        }
        if self.cfg.pinned.iter().any(|q| q == p) {
            self.pick(
                ui,
                ph::PUSH_PIN,
                "Unpin from sidebar",
                "",
                Action::Unplace(Section::Pinned, crate::core::thumbs::uri(p)),
            );
        } else {
            self.pick(ui, ph::PUSH_PIN, "Pin to sidebar", "", Action::Pin(p.into()));
        }
    }

    fn folder_lines(&mut self, ui: &mut Ui, p: &Path) {
        self.pick(
            ui,
            ph::CHART_PIE_SLICE,
            "What is using the space",
            "",
            Action::Go(Loc::Space { root: p.into(), rel: Vec::new() }),
        );
        self.pick(ui, ph::TERMINAL_WINDOW, "Open in terminal", "", Action::Terminal(p.into()));
        if !self.is_root {
            self.pick(ui, ph::SHIELD_WARNING, "Open as root", "", Action::AsRoot(p.into()));
        }
        self.keep_lines(ui, p, "Ctrl+D");
    }

    /// On the empty space of a folder.
    pub(super) fn folder_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(230.0);
        let Some(p) = self.tab().loc.folder().map(Path::to_path_buf) else {
            if self.tab().loc == Loc::Trash {
                self.pick(ui, ph::TRASH, "Empty Trash…", "", Action::AskEmptyTrash);
            }
            return;
        };
        let r = more_menu(ui, ph::FILE_PLUS, "New", false, |ui| self.new_menu(ui));
        self.first(&r);
        self.pick(ui, ph::CLIPBOARD, "Paste", "Ctrl+V", Action::Paste);
        if let Some(c) = self.own_clip().filter(|c| !c.cut) {
            let a = Action::Link { items: c.items.clone(), to: p.clone() };
            self.pick(ui, ph::LINK, "Paste as links", "", a);
        }
        self.custom_lines(ui);
        ui.separator();
        let (hidden, list) = (self.cfg.hidden, self.folder_view().view == View::List);
        self.pick(ui, if hidden { ph::CHECK } else { ph::EYE }, "Show hidden files", "Ctrl+H", Action::ToggleHidden);
        more_menu(ui, ph::SORT_ASCENDING, "Sort by", false, |ui| self.sort_menu(ui));
        self.view_lines(ui);
        if list {
            self.open_columns(ui);
        }
        ui.separator();
        self.folder_lines(ui, &p);
        self.pick(ui, ph::COPY, "Copy path", "", Action::CopyText(p.to_string_lossy().into_owned()));
        ui.separator();
        self.pick(ui, ph::PLUS_CIRCLE, "Add to this menu…", "", Action::NewAction { space: true });
        self.pick(ui, ph::INFO, "Properties", "Alt+Enter", Action::Properties(vec![p]));
        self.late_lines(ui);
    }

    pub(super) fn item_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(240.0);
        let paths = self.tab().paths();
        let Some(first) = paths.first().cloned() else { return };
        if self.tab().loc == Loc::Trash {
            self.pick(ui, ph::ARROW_COUNTER_CLOCKWISE, "Restore", "", Action::Restore(paths.clone()));
            self.pick(ui, ph::X_CIRCLE, "Delete for good…", "Del", Action::AskDelete(paths));
            return;
        }
        let one = self.tab().single();
        let dir = one.is_some_and(|i| self.tab().listing.entries[i as usize].is_dir());
        self.pick(ui, ph::FOLDER_OPEN, "Open", "Enter", Action::OpenSelection);
        if dir {
            self.pick(ui, ph::PLUS, "Open in new tab", "Ctrl+Enter", Action::NewTab(Loc::Folder(first.clone())));
        }
        self.open_with(ui, &paths, dir);
        self.custom_lines(ui);
        if one.is_some() || paths.len() <= 200 {
            self.extract_lines(ui, &paths, dir);
        }
        if !dir {
            self.pick(ui, ph::EYE, "Quick look", "Space", Action::QuickLook);
        }
        if matches!(self.tab().loc, Loc::Recent | Loc::Search { .. }) {
            self.pick(ui, ph::FOLDER, "Show in its folder", "", Action::GoSelect(first.clone()));
        }
        ui.separator();
        self.pick(ui, ph::SCISSORS, "Cut", "Ctrl+X", Action::Cut);
        self.pick(ui, ph::COPY, "Copy", "Ctrl+C", Action::Copy);
        if dir && let Some(c) = self.own_clip() {
            let (items, moving) = (c.items.clone(), c.cut);
            self.pick(
                ui,
                ph::CLIPBOARD,
                "Paste into this folder",
                "",
                Action::PasteInto { items, to: first.clone(), moving },
            );
        }
        if let Some(to) = self.other_folder() {
            self.pick(
                ui,
                ph::ARROW_SQUARE_RIGHT,
                "Copy to the other side",
                "",
                Action::Send { items: paths.clone(), to: to.clone(), moving: false },
            );
            self.pick(
                ui,
                ph::ARROW_SQUARE_RIGHT,
                "Move to the other side",
                "",
                Action::Send { items: paths.clone(), to, moving: true },
            );
        }
        let label = if one.is_some() { "Rename".to_string() } else { format!("Rename {} items…", paths.len()) };
        more_menu(ui, ph::COPY_SIMPLE, "Copy or move", false, |ui| {
            ui.set_min_width(190.0);
            self.pick(ui, ph::COPY, "Copy to…", "", Action::AskWhere(Purpose::Copy, paths.clone()));
            self.pick(ui, ph::ARROW_SQUARE_RIGHT, "Move to…", "", Action::AskWhere(Purpose::Move, paths.clone()));
            ui.separator();
            self.pick(ui, ph::COPY_SIMPLE, "Duplicate", "", Action::Duplicate(paths.clone()));
            if let Some(to) = first.parent().map(Path::to_path_buf) {
                self.pick(ui, ph::LINK, "Make a link", "", Action::Link { items: paths.clone(), to });
            }
        });
        self.pick(ui, ph::PENCIL_SIMPLE, &label, "F2", Action::StartRename);
        self.pick(ui, ph::FILE_ZIP, "Compress…", "", Action::AskCompress(paths.clone()));
        ui.separator();
        if dir {
            self.folder_lines(ui, &first);
        }
        let text = paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n");
        self.pick(ui, ph::COPY, "Copy path", "", Action::CopyText(text));
        ui.separator();
        self.pick(ui, ph::TRASH, "Move to Trash", "Del", Action::Trash(paths.clone()));
        self.pick(ui, ph::X_CIRCLE, "Delete for good…", "Shift+Del", Action::AskDelete(paths.clone()));
        ui.separator();
        self.pick(ui, ph::PLUS_CIRCLE, "Add to this menu…", "", Action::NewAction { space: false });
        self.pick(ui, ph::INFO, "Properties", "Alt+Enter", Action::Properties(paths));
        self.late_lines(ui);
    }
}
