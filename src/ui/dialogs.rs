//! Questions, running jobs and short messages, drawn over everything else.

use std::path::PathBuf;
use std::time::Instant;

use eframe::egui::{self, Align2, Key, Rect, RichText, Sense, TextEdit, Ui, pos2, vec2};
use egui_phosphor::regular as ph;

use super::theme::{bold, elided, font, paint_icon_button, primary, secondary, tick_box};
use super::{Action, App};
use crate::core::actions::{Custom, KINDS};
use crate::core::apps::App as Program;
use crate::core::archive::pack::Making;
use crate::core::archive::{Format, Level, Secret};
use crate::core::fmt;
use crate::core::ops::{Failure, valid_name};
use crate::core::rename::{Plan, Rule};

pub enum Dialog {
    Delete {
        what: super::Deleting,
        /// The paths, for showing.
        names: Vec<PathBuf>,
    },
    Errors(Box<Report>),
    /// The new name has another ending than the old one.
    Ending {
        path: PathBuf,
        name: String,
        old: String,
        new: String,
    },
    Compress(Box<Packing>),
    Where(Box<super::chooser::Where>),
    Connect(Box<super::connect::Asked>),
    Unlock(Box<super::unlock::Locked>),
    Shortcuts,
    Quit,
    /// Make or change an entry of the right-click menu.
    Action(Box<Editor>),
    /// All of them, to change or remove.
    Actions,
    /// Choose a program to open something with.
    OtherApp {
        paths: Vec<PathBuf>,
        find: String,
    },
    Rename(Box<Many>),
    Label {
        uri: String,
        name: String,
    },
    Settings(super::settings::Part),
    Props(Box<super::props::Props>),
}

/// What did not work, and what can be done about it.
pub struct Report {
    pub title: String,
    pub errors: Vec<Failure>,
    /// What it means for the files.
    pub after: &'static str,
    /// The job that can be tried again.
    pub again: Option<u64>,
    /// These could not go to the Trash. Deleting them for good is offered, and
    /// never done by itself.
    pub delete: Vec<PathBuf>,
    /// The rest has worked.
    pub worked: bool,
}

/// An archive about to be made.
pub struct Packing {
    items: Vec<PathBuf>,
    dir: PathBuf,
    name: String,
    format: Format,
    level: Level,
    password: String,
    show: bool,
}

impl Packing {
    pub fn new(items: Vec<PathBuf>, format: Format) -> Option<Self> {
        let first = items.first()?;
        let dir = first.parent()?.to_path_buf();
        // One item gives the archive its name; several get that of the folder.
        let name = if items.len() == 1 {
            fmt::name(first)
        } else {
            dir.file_name().map_or_else(|| "Archive".into(), |n| n.to_string_lossy().into_owned())
        };
        Some(Self { items, dir, name, format, level: Level::Normal, password: String::new(), show: false })
    }

    fn making(&mut self) -> Making {
        let name = self.name.trim();
        let ending = self.format.ending();
        // Typed with its ending, it does not get a second one.
        let name = if name.to_lowercase().ends_with(ending) { name.to_string() } else { format!("{name}{ending}") };
        let password = std::mem::take(&mut self.password);
        Making {
            items: std::mem::take(&mut self.items),
            to: self.dir.join(name),
            format: self.format,
            level: self.level,
            password: (!password.is_empty() && self.format.takes_password()).then_some(Secret(password)),
        }
    }
}

/// The endings of an old and a new name, if they differ in a way that can
/// change which app opens the file.
pub fn other_ending(old: &str, new: &str) -> Option<(String, String)> {
    let of = |n: &str| n.rfind('.').filter(|i| *i > 0 && *i + 1 < n.len()).map(|i| n[i..].to_string());
    let a = of(old)?;
    let b = of(new).unwrap_or_default();
    // "Notes from 1.5" has no ending: those are short and have no spaces.
    let real = |e: &str| e.len() <= 8 && !e.contains(' ');
    (real(&a) && !a.eq_ignore_ascii_case(&b)).then_some((a, b))
}

pub struct Editor {
    pub a: Custom,
    command: bool,
    find: String,
    endings: String,
    /// Typed by hand, so choosing a program no longer changes it.
    named: bool,
}

impl Editor {
    pub fn new(a: Option<Custom>) -> Self {
        let old = a.is_some();
        let a = a.unwrap_or_else(Custom::blank);
        Self { command: old && a.app.is_empty(), find: String::new(), endings: a.endings.join(" "), named: old, a }
    }

    fn ready(&self) -> bool {
        let does = if self.command { !self.a.exec.trim().is_empty() } else { !self.a.app.is_empty() };
        does && !self.a.name.trim().is_empty() && (self.a.on_files || self.a.on_folders || self.a.on_space)
    }

    fn finished(&self) -> Custom {
        let mut a = self.a.clone();
        a.name = a.name.trim().into();
        if self.command {
            a.app.clear();
            a.exec = a.exec.trim().into();
        } else {
            a.exec.clear();
            a.terminal = false;
        }
        a.endings = self
            .endings
            .split([' ', ',', ';'])
            .map(|e| e.trim_start_matches(['*', '.']).to_lowercase())
            .filter(|e| !e.is_empty())
            .collect();
        if !a.on_files {
            a.endings.clear();
            a.kind.clear();
        }
        a
    }
}

pub struct Many {
    pub items: Vec<PathBuf>,
    /// Name, and whether it is a folder.
    pub names: Vec<(String, bool)>,
    pub plan: Plan,
}

const KEYS: &[(&str, &str)] = &[
    ("Just type", "Filter this folder"),
    ("Enter in search", "Search the folders inside"),
    ("Space", "Quick look at a file"),
    ("Ctrl + wheel, +, −", "Larger, smaller icons"),
    ("Ctrl+Alt + wheel, +, −", "Larger, smaller app"),
    ("Ctrl+D", "Bookmark this folder"),
    ("Right, Left", "Open a folder in the list, close it"),
    ("F3, F6", "Two sides, go to the other"),
    ("Enter", "Open"),
    ("Backspace, Alt+Up", "Go up"),
    ("Alt+Left, Alt+Right", "Back, forward"),
    ("Alt+Home", "Home folder"),
    ("Ctrl+L", "Type a path"),
    ("Ctrl+T, Ctrl+W", "New tab, close tab"),
    ("Ctrl+N", "New window"),
    ("Ctrl+Tab", "Next tab"),
    ("Ctrl+1 to 5", "List, icons, columns, compact, tiles"),
    ("Ctrl+H", "Show hidden files"),
    ("Ctrl+I", "Show preview"),
    ("F9", "Show the sidebar"),
    ("F11", "Full screen"),
    ("Ctrl+J", "File jobs"),
    ("Alt+Enter", "Properties"),
    ("Ctrl+,", "Settings"),
    ("Ctrl+C, X, V", "Copy, cut, paste"),
    ("Ctrl+Z", "Undo"),
    ("Ctrl+Shift+N", "New folder"),
    ("F2", "Rename one or many"),
    ("Menu, Shift+F10", "Open the menu"),
    ("Delete", "Move to Trash"),
    ("Shift+Delete", "Delete for good"),
    ("Drag + Ctrl, Shift", "Always copy, always move"),
    ("F5", "Read again"),
    ("Ctrl+U", "What is using the space"),
];

fn names(ui: &mut Ui, list: &[PathBuf], dim: egui::Color32) {
    for p in list.iter().take(6) {
        let n = p.file_name().unwrap_or(p.as_os_str()).to_string_lossy();
        ui.add(egui::Label::new(RichText::new(format!("•  {n}")).color(dim)).truncate());
    }
    if list.len() > 6 {
        ui.label(RichText::new(format!("and {} more", list.len() - 6)).color(dim));
    }
}

/// A text field across the whole width.
pub(super) fn field(ui: &mut Ui, t: &super::theme::Theme, s: &mut String, hint: &str, id: &str) -> egui::Response {
    let id = ui.make_persistent_id(id);
    let on = ui.memory(|m| m.has_focus(id));
    egui::Frame::NONE
        .fill(t.hover)
        .stroke(egui::Stroke::new(1.0, if on { t.accent } else { t.line }))
        .corner_radius(7)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.add(
                TextEdit::singleline(s)
                    .id(id)
                    .frame(egui::Frame::NONE)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY)
                    .margin(vec2(0.0, 0.0)),
            )
        })
        .inner
}

/// When it has just come up, typing goes here and replaces what it says.
pub(super) fn focus_new(ui: &Ui, resp: &egui::Response, s: &str) {
    let (key, now) = (resp.id.with("seen"), ui.ctx().cumulative_pass_nr());
    let seen: Option<u64> = ui.data_mut(|d| {
        let before = d.get_temp(key);
        d.insert_temp(key, now);
        before
    });
    if seen.is_none_or(|p| p + 1 < now) {
        use egui::text::{CCursor, CCursorRange};
        resp.request_focus();
        let mut st = TextEdit::load_state(ui.ctx(), resp.id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(s.chars().count()))));
        TextEdit::store_state(ui.ctx(), resp.id, st);
    } else if ui.memory(|m| m.focused().is_none()) {
        // Enter takes the focus away, also if the answer was not accepted.
        resp.request_focus();
    }
}

/// The row of buttons at the end of a question, the usual answer on the right.
/// In a narrow window they take a second row.
pub(super) fn buttons<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let layout = egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true);
    // Its own height, or it would keep that of a question before this one.
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), layout, add).inner
}

/// Two or three choices next to each other, of which one is on.
pub(super) fn choice<T: PartialEq + Copy>(ui: &mut Ui, t: &super::theme::Theme, now: &mut T, all: &[(T, &str)]) {
    let w = (ui.available_width() - 6.0) / all.len() as f32;
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    ui.painter().rect_filled(r, 8, t.hover);
    for (k, (v, name)) in all.iter().enumerate() {
        let c = Rect::from_min_size(r.min + vec2(3.0 + w * k as f32, 3.0), vec2(w, 26.0));
        let q = ui.interact(c, ui.scope_id().with(name), Sense::click());
        let on = *now == *v;
        q.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, *name));
        if on {
            ui.painter().rect_filled(c, 6, t.accent);
        }
        super::theme::text(
            ui.painter(),
            c.center(),
            Align2::CENTER_CENTER,
            name,
            bold(12.5),
            if on { t.ink_on(t.accent) } else { t.text },
        );
        if q.clicked() {
            *now = *v;
        }
    }
}

/// The form for new names. Gives them back, and what is wrong with them.
fn rename_many(ui: &mut Ui, t: &super::theme::Theme, m: &mut Many) -> (Vec<String>, Option<String>) {
    let p = &mut m.plan;
    choice(
        ui,
        t,
        &mut p.rule,
        &[(Rule::Replace, "Replace text"), (Rule::Add, "Add text"), (Rule::Number, "Number them")],
    );
    ui.add_space(2.0);
    let two = |ui: &mut Ui, a: (&str, &mut String, &str), b: (&str, &mut String, &str)| {
        ui.columns(2, |c| {
            for (k, (ui, (label, s, hint))) in c.iter_mut().zip([a, b]).enumerate() {
                let name = ui.label(RichText::new(label).color(t.dim).size(12.0)).id;
                let resp = field(ui, t, s, hint, label).labelled_by(name);
                if k == 0 {
                    focus_new(ui, &resp, s);
                }
            }
        });
    };
    match p.rule {
        Rule::Replace => {
            two(ui, ("Find", &mut p.find, "Text in the names"), ("Replace with", &mut p.with, "Nothing: takes it out"))
        }
        Rule::Add => two(ui, ("Before the name", &mut p.before, ""), ("After the name", &mut p.after, "")),
        Rule::Number => two(ui, ("Name", &mut p.base, "Holiday"), ("First number", &mut p.start, "1")),
    }
    let new = p.names(&m.names);
    let mut seen = std::collections::HashMap::new();
    for n in &new {
        *seen.entry(n.as_str()).or_insert(0) += 1;
    }
    let bad = if new.iter().any(|n| n.is_empty() || n.contains('/') || n == "." || n == "..") {
        Some("A name cannot be empty or contain a slash.".to_string())
    } else if let Some((n, _)) = seen.iter().find(|s| *s.1 > 1) {
        Some(format!("Two items would both be called “{n}”."))
    } else if new.iter().zip(&m.names).all(|(a, b)| *a == b.0) {
        Some("Nothing changes yet.".into())
    } else {
        None
    };
    ui.add_space(4.0);
    egui::Frame::NONE.fill(t.page).corner_radius(8).inner_margin(10).show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::ScrollArea::vertical().max_height(230.0).auto_shrink([false, true]).show_rows(
            ui,
            19.0,
            new.len(),
            |ui, rows| {
                for k in rows {
                    let (r, line) = ui.allocate_exact_size(vec2(ui.available_width(), 19.0), Sense::hover());
                    let half = r.width() / 2.0;
                    let changed = new[k] != m.names[k].0;
                    // It is only painted, so screen readers are told.
                    let words = match changed {
                        true => format!("{} becomes {}", m.names[k].0, new[k]),
                        false => format!("{} stays as it is", m.names[k].0),
                    };
                    line.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &words));
                    elided(ui.painter(), pos2(r.min.x, r.center().y), half - 24.0, &m.names[k].0, font(12.5), t.dim);
                    super::theme::text(
                        ui.painter(),
                        pos2(r.min.x + half - 11.0, r.center().y),
                        Align2::CENTER_CENTER,
                        ph::ARROW_RIGHT,
                        font(11.0),
                        t.faint,
                    );
                    elided(
                        ui.painter(),
                        pos2(r.min.x + half + 4.0, r.center().y),
                        half - 6.0,
                        &new[k],
                        font(12.5),
                        if changed { t.text } else { t.dim },
                    );
                }
            },
        );
    });
    ui.label(RichText::new(bad.as_deref().unwrap_or(" ")).color(t.dim).size(12.0));
    (new, bad)
}

/// The form for a new archive. Gives back what to make.
fn compress(ui: &mut Ui, t: &super::theme::Theme, m: &mut Packing, enter: bool, keep: &mut bool) -> Option<Making> {
    let label = |ui: &mut Ui, s: &str| drop(ui.label(RichText::new(s).color(t.dim).size(12.0)));
    label(ui, "Name");
    ui.horizontal(|ui| {
        ui.scope(|ui| {
            ui.set_width((ui.available_width() - 150.0).max(60.0));
            let r = field(ui, t, &mut m.name, "Archive", "archive-name");
            focus_new(ui, &r, &m.name);
        });
        let list =
            egui::ComboBox::from_id_salt("format").selected_text(m.format.ending()).width(110.0).show_ui(ui, |ui| {
                for f in Format::ALL {
                    ui.selectable_value(&mut m.format, f, f.ending()).on_hover_text(f.about());
                }
            });
        super::theme::named_list(&list.response, "Kind of archive", m.format.ending());
    });
    ui.add(egui::Label::new(RichText::new(m.format.about()).color(t.dim).size(12.0)).wrap());
    if m.format.compresses() {
        choice(ui, t, &mut m.level, &[(Level::Fast, "Fast"), (Level::Normal, "Normal"), (Level::Small, "Small, slow")]);
    }
    if m.format.takes_password() {
        label(ui, "Password, if it should be locked");
        let id = ui.make_persistent_id("new-password");
        egui::Frame::NONE
            .fill(t.hover)
            .stroke(egui::Stroke::new(1.0, t.line))
            .corner_radius(7)
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.add(
                    TextEdit::singleline(&mut m.password)
                        .id(id)
                        .password(!m.show)
                        .frame(egui::Frame::NONE)
                        .hint_text("None")
                        .desired_width(f32::INFINITY)
                        .margin(vec2(0.0, 0.0)),
                );
            });
        tick_box(ui, t, &mut m.show, "Show what I type");
        if !m.password.is_empty() {
            let note = if m.format == Format::Zip {
                "In a ZIP the names of the files can still be read without the password. A 7z hides them too."
            } else {
                "The names of the files are hidden as well."
            };
            ui.add(
                egui::Label::new(
                    RichText::new(format!("{note} Without the password nobody can open it, not even you."))
                        .color(t.dim)
                        .size(12.0),
                )
                .wrap(),
            );
        }
    }
    let bad = valid_name(m.name.trim()).err();
    ui.label(RichText::new(bad.unwrap_or(" ")).color(t.dim).size(12.0));
    let mut out = None;
    buttons(ui, |ui| {
        let go = ui.add_enabled_ui(bad.is_none(), |ui| primary(ui, t, "Compress", false).clicked()).inner;
        if bad.is_none() && (go || enter) {
            out = Some(m.making());
            *keep = false;
        }
        if secondary(ui, "Cancel").clicked() {
            *keep = false;
        }
    });
    out
}

impl App {
    /// A list of installed programs to choose from, with a search field.
    pub(super) fn choose_program(
        &mut self,
        ui: &mut Ui,
        find: &mut String,
        chosen: &str,
        height: f32,
    ) -> Option<Program> {
        let t = self.t;
        let first = field(ui, t, find, "Search your apps", "find-app");
        focus_new(ui, &first, find);
        let mut out = None;
        egui::Frame::NONE.fill(t.page).corner_radius(8).inner_margin(6).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_height(height);
            let Some(all) = self.wanted_programs() else {
                ui.label(RichText::new("Looking for your apps…").color(t.dim));
                return;
            };
            let needle = crate::core::listing::Needle::new(find);
            let shown: Vec<Program> = all.iter().filter(|a| needle.matches(&a.name)).cloned().collect();
            if shown.is_empty() {
                ui.label(RichText::new("No app with that name.").color(t.dim));
            }
            ui.spacing_mut().item_spacing.y = 1.0;
            egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, 30.0, shown.len(), |ui, rows| {
                for a in &shown[rows] {
                    let (r, q) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
                    q.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, a.id == chosen, &a.name));
                    if a.id == chosen {
                        ui.painter().rect_filled(r, 6, t.accent_soft);
                    } else if q.hovered() {
                        ui.painter().rect_filled(r, 6, t.hover);
                    }
                    let at = Rect::from_center_size(pos2(r.min.x + 19.0, r.center().y), vec2(22.0, 22.0));
                    let p = ui.painter().clone();
                    if a.icon.is_empty()
                        || !self.sys.paint(&p, at, &format!("name:{}", a.icon), || vec![a.icon.clone()], 1.0)
                    {
                        super::theme::text(&p, at.center(), Align2::CENTER_CENTER, ph::CUBE, font(16.0), t.dim);
                    }
                    elided(&p, pos2(r.min.x + 40.0, r.center().y), r.width() - 66.0, &a.name, font(13.0), t.text);
                    if a.id == chosen {
                        super::theme::text(
                            &p,
                            pos2(r.max.x - 15.0, r.center().y),
                            Align2::CENTER_CENTER,
                            ph::CHECK,
                            font(13.0),
                            t.accent,
                        );
                    }
                    if q.clicked() {
                        out = Some(a.clone());
                    }
                }
            });
        });
        out
    }

    fn edit_action(&mut self, ui: &mut Ui, ed: &mut Editor) {
        let t = self.t;
        let label = |ui: &mut Ui, s: &str| {
            ui.add_space(2.0);
            ui.label(RichText::new(s).color(t.dim).size(12.0));
        };
        choice(ui, t, &mut ed.command, &[(false, "Open in an app"), (true, "Run a command")]);
        if ed.command {
            label(ui, "Command");
            let r = field(ui, t, &mut ed.a.exec, "for example: zip -r archive.zip %f", "command");
            ui.horizontal(|ui| {
                ui.label(RichText::new("Insert").color(t.dim).size(12.0));
                for (token, name, tip) in [
                    ("%F", "Selected files", "%F: everything that is selected, with full paths"),
                    ("%f", "File name", "%f: the name of the first selected file"),
                    ("%e", "Name without ending", "%e: the name of the first selected file, without its ending"),
                    ("%P", "This folder", "%P: the full path of the folder you are in"),
                ] {
                    if ui.add(egui::Button::new(RichText::new(name).size(12.0))).on_hover_text(tip).clicked() {
                        // Where the cursor was, or at the end.
                        let at = TextEdit::load_state(ui.ctx(), r.id)
                            .and_then(|s| s.cursor.char_range())
                            .map_or(usize::MAX, |c| c.primary.index.into());
                        let at = ed.a.exec.char_indices().nth(at).map_or(ed.a.exec.len(), |c| c.0);
                        ed.a.exec.insert_str(at, token);
                    }
                }
            });
            tick_box(ui, t, &mut ed.a.terminal, "Show it in a terminal window");
        } else {
            let chosen = ed.a.app.clone();
            if let Some(a) = self.choose_program(ui, &mut ed.find, &chosen, 190.0) {
                if !ed.named {
                    ed.a.name = format!("Open in {}", a.name);
                }
                (ed.a.app, ed.a.icon) = (a.id, a.icon);
            }
        }
        label(ui, "Name in the menu");
        if field(
            ui,
            t,
            &mut ed.a.name,
            if ed.command { "What the menu should say" } else { "Open in …" },
            "action-name",
        )
        .changed()
        {
            ed.named = !ed.a.name.is_empty();
        }
        label(ui, "Show it when I right-click");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            tick_box(ui, t, &mut ed.a.on_files, "Files");
            tick_box(ui, t, &mut ed.a.on_folders, "Folders");
            tick_box(ui, t, &mut ed.a.on_space, "The empty space of a folder");
        });
        if ed.a.on_files {
            ui.horizontal(|ui| {
                let now = if ed.a.kind.is_empty() { "All kinds of files" } else { &ed.a.kind };
                let list = egui::ComboBox::from_id_salt("kind").selected_text(now.to_string()).width(170.0).show_ui(
                    ui,
                    |ui| {
                        ui.selectable_value(&mut ed.a.kind, String::new(), "All kinds of files");
                        for (k, _) in KINDS {
                            ui.selectable_value(&mut ed.a.kind, k.to_string(), k);
                        }
                    },
                );
                super::theme::named_list(
                    &list.response,
                    "Kind of files",
                    if ed.a.kind.is_empty() { "All kinds of files" } else { &ed.a.kind },
                );
                field(ui, t, &mut ed.endings, "Only these endings, such as: jpg png", "endings");
            });
        }
    }

    /// True if one was chosen to be changed.
    fn list_actions(&mut self, ui: &mut Ui, acts: &mut Vec<Action>) -> bool {
        let t = self.t;
        let mine: Vec<Custom> = self.custom.iter().filter(|a| a.ours).cloned().collect();
        let mut leave = false;
        if mine.is_empty() {
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "You have not added any yet. An action can open files in an app you choose, or run a command.",
                    )
                    .color(t.dim),
                )
                .wrap(),
            );
        }
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for a in mine {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
                ui.painter().rect_filled(r, 8, t.hover);
                let at = Rect::from_center_size(pos2(r.min.x + 22.0, r.center().y), vec2(24.0, 24.0));
                let p = ui.painter().clone();
                if a.icon.is_empty()
                    || !self.sys.paint(&p, at, &format!("name:{}", a.icon), || vec![a.icon.clone()], 1.0)
                {
                    super::theme::text(&p, at.center(), Align2::CENTER_CENTER, ph::LIGHTNING, font(17.0), t.dim);
                }
                let w = r.width() - 130.0;
                elided(&p, pos2(r.min.x + 44.0, r.min.y + 14.0), w, &a.name, bold(13.0), t.text);
                let on: Vec<&str> = [(a.on_files, "files"), (a.on_folders, "folders"), (a.on_space, "empty space")]
                    .iter()
                    .filter(|o| o.0)
                    .map(|o| o.1)
                    .collect();
                let what = if a.app.is_empty() { a.exec.clone() } else { "opens the app".into() };
                elided(
                    &p,
                    pos2(r.min.x + 44.0, r.min.y + 30.0),
                    w,
                    &format!("{}  ·  {what}", on.join(", ")),
                    font(11.5),
                    t.dim,
                );
                for (k, (glyph, tip)) in [(ph::TRASH, "Remove"), (ph::PENCIL_SIMPLE, "Change")].into_iter().enumerate()
                {
                    let b =
                        Rect::from_center_size(pos2(r.max.x - 22.0 - 32.0 * k as f32, r.center().y), vec2(28.0, 28.0));
                    let q = ui.interact(b, ui.scope_id().with((tip, &a.file)), Sense::click()).on_hover_text(tip);
                    super::theme::named(&q, &format!("{tip} {}", a.name));
                    paint_icon_button(ui, t, b, glyph, &q, true, false);
                    if q.clicked() {
                        leave |= k == 1;
                        acts.push(if k == 0 {
                            Action::RemoveAction(a.file.clone())
                        } else {
                            Action::EditAction(Box::new(a.clone()))
                        });
                    }
                }
            }
        });
        leave
    }

    pub(super) fn overlays(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && self.jobs.active() > 0 && !self.quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.quit_after = false;
            // Before any other, as this is what was asked for last.
            if let Some(d) = self.dialog.take().filter(|d| !matches!(d, Dialog::Quit)) {
                self.waiting.push_front(d);
            }
            self.dialog = Some(Dialog::Quit);
        }
        if self.dialog.is_none() && !self.waiting.is_empty() && self.may_come_up(ctx) {
            self.dialog = self.waiting.pop_front();
        }
        self.show_dialog(ctx);
        self.show_question(ctx);
        self.show_jobs(ctx);
        self.show_toast(ctx);
        // What is being dragged follows the pointer.
        let label = egui::DragAndDrop::payload::<super::Dragged>(ctx)
            .map(|d| super::what(&d.items))
            .or_else(|| egui::DragAndDrop::payload::<super::DragPlace>(ctx).map(|d| d.name.clone()));
        if let (Some(s), Some(at)) = (label, ctx.pointer_interact_pos()) {
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("drag")));
            let w = super::theme::width(&p, &s, font(12.5)).min(260.0);
            let r = Rect::from_min_size(at + vec2(14.0, 10.0), vec2(w + 22.0, 27.0));
            p.rect_filled(r, 7, self.t.accent);
            elided(&p, pos2(r.min.x + 11.0, r.center().y), 260.0, &s, font(12.5), self.t.ink_on(self.t.accent));
        }
    }

    fn show_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dialog.take() else { return };
        let t = self.t;
        let mut keep = true;
        // While a list to choose from is open, the keys and the click beside it
        // are for that list.
        let choosing = egui::Popup::is_any_open(ctx);
        let (enter, esc) =
            ctx.input(|i| (!choosing && super::theme::struck(i, Key::Enter), i.key_pressed(Key::Escape)));
        let frame = egui::Frame::NONE
            .fill(t.card)
            .corner_radius(14)
            .inner_margin(22)
            .stroke(egui::Stroke::new(1.0, t.line))
            .shadow(ctx.global_style().visuals.window_shadow);
        let mut acts: Vec<Action> = Vec::new();
        // Each kind remembers its own size.
        let res = egui::Modal::new(egui::Id::unique("dialog").with(std::mem::discriminant(&d))).frame(frame).show(
            ctx,
            |ui| {
                let w: f32 = match d {
                    Dialog::Shortcuts | Dialog::Settings(_) => 580.0,
                    Dialog::Where(_) => 620.0,
                    Dialog::Connect(_) => 460.0,
                    Dialog::Action(_) | Dialog::Actions | Dialog::Rename(_) => 500.0,
                    Dialog::Errors(_) | Dialog::Compress(_) => 460.0,
                    Dialog::Props(_) => 440.0,
                    _ => 400.0,
                };
                ui.set_width(w.min(ctx.content_rect().width() - 76.0));
                ui.spacing_mut().item_spacing.y = 8.0;
                let title = |ui: &mut Ui, s: &str| {
                    ui.add(egui::Label::new(RichText::new(s).font(bold(16.0))).wrap());
                };
                let buttons = |ui: &mut Ui, f: &mut dyn FnMut(&mut Ui)| {
                    ui.add_space(8.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| f(ui));
                };
                match &mut d {
                    Dialog::Delete { what, names: paths } => {
                        let n = super::what(paths);
                        let emptying = what.trash_of.is_some();
                        title(
                            ui,
                            &if emptying { "Empty the Trash?".to_string() } else { format!("Delete {n} for good?") },
                        );
                        ui.add(
                            egui::Label::new(if emptying {
                                format!("{n} will be deleted. This cannot be undone.")
                            } else {
                                "This cannot be undone.".into()
                            })
                            .wrap(),
                        );
                        if paths.len() > 1 {
                            names(ui, paths, t.dim);
                        }
                        buttons(ui, &mut |ui| {
                            // A key that is still held down does not count. All of the
                            // Trash is more than Enter should do.
                            let yes = primary(ui, t, if emptying { "Empty Trash" } else { "Delete" }, true);
                            if yes.clicked() || enter && !emptying {
                                acts.push(Action::Delete(std::mem::take(what)));
                                keep = false;
                            }
                            if secondary(ui, "Cancel").clicked() {
                                keep = false;
                            }
                        });
                    }
                    Dialog::Errors(e) => {
                        let n = e.errors.len() as u64;
                        let head = if !e.worked {
                            "It did not work".into()
                        } else {
                            format!("{} did not work", fmt::plural(n, "item", "items"))
                        };
                        title(ui, &head);
                        ui.add(egui::Label::new(RichText::new(&e.title).color(t.dim)).wrap());
                        egui::Frame::NONE.fill(t.page).corner_radius(8).inner_margin(10).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                                for (p, msg) in e.errors.iter().take(200) {
                                    ui.add(egui::Label::new(RichText::new(fmt::name(p)).font(bold(13.0))).truncate())
                                        .on_hover_text(p.display().to_string());
                                    ui.add(egui::Label::new(RichText::new(msg).color(t.dim)).wrap());
                                }
                                if n > 200 {
                                    ui.label(format!("and {} more", fmt::count(n - 200)));
                                }
                            });
                        });
                        ui.add(egui::Label::new(RichText::new(e.after).size(12.5)).wrap());
                        buttons(ui, &mut |ui| {
                            if primary(ui, t, "OK", false).clicked() || enter {
                                keep = false;
                            }
                            if let Some(id) = e.again
                                && secondary(ui, "Try again").clicked()
                            {
                                acts.push(Action::TryAgain(id));
                                keep = false;
                            }
                            if !e.delete.is_empty() && secondary(ui, "Delete for good…").clicked() {
                                acts.push(Action::AskDelete(e.delete.clone()));
                                keep = false;
                            }
                            if secondary(ui, "Copy details").clicked() {
                                let all: Vec<String> =
                                    e.errors.iter().map(|(p, m)| format!("{}: {m}", p.display())).collect();
                                acts.push(Action::CopyText(format!("{}\n{}\n{}", e.title, all.join("\n"), e.after)));
                            }
                        });
                    }
                    Dialog::Ending { path, name, old, new } => {
                        let to = if new.is_empty() {
                            "Remove the ending".to_string()
                        } else {
                            format!("Change it to {new}")
                        };
                        title(
                            ui,
                            &if new.is_empty() {
                                format!("Remove the ending {old}?")
                            } else {
                                format!("Change the ending from {old} to {new}?")
                            },
                        );
                        ui.add(
                            egui::Label::new(
                                "The ending says which app opens the file. Changing it does not change what is inside.",
                            )
                            .wrap(),
                        );
                        buttons(ui, &mut |ui| {
                            if primary(ui, t, &format!("Keep {old}"), false).clicked() || enter {
                                let stem = name.strip_suffix(new.as_str()).unwrap_or(name);
                                acts.push(Action::FinishRename(path.clone(), format!("{stem}{old}"), true));
                                keep = false;
                            }
                            if secondary(ui, &to).clicked() {
                                acts.push(Action::FinishRename(path.clone(), name.clone(), true));
                                keep = false;
                            }
                            if secondary(ui, "Cancel").clicked() {
                                keep = false;
                            }
                        });
                    }
                    Dialog::Compress(m) => {
                        title(ui, &format!("Compress {}", super::what(&m.items)));
                        if let Some(making) = compress(ui, t, m, enter, &mut keep) {
                            acts.push(Action::Compress(Box::new(making)));
                        }
                    }
                    Dialog::Connect(c) => {
                        title(ui, "Connect to a server");
                        keep &= self.ask_server(ui, c, enter);
                    }
                    Dialog::Unlock(l) => {
                        title(ui, &format!("Unlock “{}”", l.name));
                        keep &= self.ask_drive_password(ui, l, enter);
                    }
                    Dialog::Where(w) => {
                        title(ui, &w.title());
                        let (act, close) = self.choose_folder(ui, w, enter);
                        acts.extend(act);
                        keep &= !close;
                    }
                    Dialog::Shortcuts => {
                        title(ui, "Keyboard shortcuts");
                        let two = ui.available_width() > 500.0;
                        let tall = (ctx.content_rect().height() - 190.0).max(120.0);
                        egui::ScrollArea::vertical().max_height(tall).min_scrolled_height(tall).show(ui, |ui| {
                            egui::Grid::new("keys").num_columns(if two { 4 } else { 2 }).spacing([16.0, 9.0]).show(
                                ui,
                                |ui| {
                                    for (i, (k, v)) in KEYS.iter().enumerate() {
                                        ui.label(RichText::new(*k).font(bold(12.5)));
                                        ui.label(RichText::new(*v).color(t.dim).size(12.5));
                                        if i % 2 == 1 || !two {
                                            ui.end_row();
                                        }
                                    }
                                },
                            );
                        });
                        buttons(ui, &mut |ui| {
                            if primary(ui, t, "Close", false).clicked() || enter {
                                keep = false;
                            }
                        });
                    }
                    Dialog::Quit => {
                        title(
                            ui,
                            &format!(
                                "{} still running",
                                fmt::plural(self.jobs.active() as u64, "file job is", "file jobs are")
                            ),
                        );
                        ui.add(
                            egui::Label::new(
                                "If you stop now, what is unfinished is removed again. What is done stays done.",
                            )
                            .wrap(),
                        );
                        buttons(ui, &mut |ui| {
                            if primary(ui, t, "Keep going", false).clicked() || enter {
                                keep = false;
                            }
                            if secondary(ui, "Quit when done").clicked() {
                                self.quit_after = true;
                                keep = false;
                            }
                            if secondary(ui, "Stop and quit").clicked() {
                                self.quitting = true;
                                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                                keep = false;
                            }
                        });
                    }
                    Dialog::Action(ed) => {
                        title(
                            ui,
                            if ed.a.file.as_os_str().is_empty() {
                                "Add to the right-click menu"
                            } else {
                                "Change this action"
                            },
                        );
                        self.edit_action(ui, ed);
                        let ready = ed.ready();
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(egui::Button::new(RichText::new("All my actions…").color(t.dim)).frame(false))
                                .clicked()
                            {
                                acts.push(Action::ManageActions);
                                keep = false;
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let save = ui.add_enabled_ui(ready, |ui| primary(ui, t, "Save", false).clicked()).inner;
                                if ready && (save || enter) {
                                    acts.push(Action::SaveAction(Box::new(ed.finished())));
                                    keep = false;
                                }
                                if secondary(ui, "Cancel").clicked() {
                                    keep = false;
                                }
                            });
                        });
                    }
                    Dialog::Actions => {
                        title(ui, "Right-click actions");
                        if self.list_actions(ui, &mut acts) {
                            keep = false;
                        }
                        ui.add_space(4.0);
                        let theirs = self.custom.iter().filter(|a| !a.ours).count();
                        let mut nemo = self.cfg.nemo_actions;
                        let label = if nemo {
                            format!("Also show the ones made for Nemo ({theirs} found)")
                        } else {
                            "Also show the ones made for Nemo".into()
                        };
                        if tick_box(ui, t, &mut nemo, &label).clicked() {
                            acts.push(Action::NemoActions(nemo));
                        }
                        buttons(ui, &mut |ui| {
                            if primary(ui, t, "Add…", false).clicked() {
                                acts.push(Action::NewAction { space: true });
                                keep = false;
                            }
                            if secondary(ui, "Close").clicked() {
                                keep = false;
                            }
                        });
                    }
                    Dialog::OtherApp { paths, find } => {
                        title(ui, &format!("Open {} with", super::what(paths)));
                        if let Some(a) = self.choose_program(ui, find, "", 300.0) {
                            acts.push(Action::OpenWith(a, paths.clone()));
                            keep = false;
                        }
                        buttons(ui, &mut |ui| {
                            if secondary(ui, "Cancel").clicked() {
                                keep = false;
                            }
                        });
                    }
                    Dialog::Rename(m) => {
                        title(ui, &format!("Rename {} items", m.items.len()));
                        let (new, bad) = rename_many(ui, t, m);
                        let ready = bad.is_none();
                        buttons(ui, &mut |ui| {
                            let go = ui.add_enabled_ui(ready, |ui| primary(ui, t, "Rename", false).clicked()).inner;
                            if ready && (go || enter) {
                                acts.push(Action::RenameMany(
                                    m.items.iter().cloned().zip(new.iter().cloned()).collect(),
                                ));
                                keep = false;
                            }
                            if secondary(ui, "Cancel").clicked() {
                                keep = false;
                            }
                        });
                    }
                    Dialog::Settings(part) => {
                        title(ui, "Settings");
                        self.settings(ui, part, &mut acts);
                        buttons(ui, &mut |ui| {
                            if primary(ui, t, "Done", false).clicked() || enter {
                                keep = false;
                            }
                        });
                    }
                    Dialog::Props(p) => {
                        self.properties(ui, p, &mut acts);
                        buttons(ui, &mut |ui| {
                            if primary(ui, t, "Done", false).clicked() || enter {
                                keep = false;
                            }
                        });
                    }
                    Dialog::Label { uri, name } => {
                        title(ui, "Name of the bookmark");
                        ui.label(RichText::new("The folder itself keeps its name.").color(t.dim));
                        let resp = field(ui, t, name, "Same as the folder", "label");
                        focus_new(ui, &resp, name);
                        buttons(ui, &mut |ui| {
                            if primary(ui, t, "Save", false).clicked() || enter {
                                acts.push(Action::SetLabel(uri.clone(), name.trim().to_string()));
                                keep = false;
                            }
                            if secondary(ui, "Cancel").clicked() {
                                keep = false;
                            }
                        });
                    }
                }
            },
        );
        if keep && (choosing || (!esc && !res.should_close())) {
            self.dialog = Some(d);
        }
        self.actions.append(&mut acts);
    }

    fn show_toast(&mut self, ctx: &egui::Context) {
        let Some(m) = &self.toast else { return };
        let now = Instant::now();
        if now >= m.until {
            self.toast = None;
            return;
        }
        ctx.request_repaint_after(m.until - now);
        let t = self.t;
        let screen = ctx.content_rect();
        let (fill, ink) = if t.dark {
            (egui::Color32::from_rgb(0xe9, 0xeb, 0xee), egui::Color32::from_rgb(0x19, 0x19, 0x19))
        } else {
            (egui::Color32::from_rgb(0x2a, 0x2c, 0x30), egui::Color32::WHITE)
        };
        let mut undo = false;
        let mut gone = false;
        egui::Area::new(egui::Id::unique("toast"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -44.0))
            .show(ctx, |ui| {
                egui::Frame::NONE.fill(fill).corner_radius(10).inner_margin(egui::Margin::symmetric(16, 10)).show(
                    ui,
                    |ui| {
                        ui.set_max_width((screen.width() * 0.7).min(620.0));
                        ui.horizontal(|ui| {
                            if m.error {
                                ui.label(RichText::new(ph::WARNING_CIRCLE).color(ink).size(16.0));
                            }
                            let said = ui.add(egui::Label::new(RichText::new(&m.text).color(ink)).wrap());
                            // Read out by a screen reader without going there.
                            ctx.accesskit_node_builder(said.id, |n| n.set_live(egui::accesskit::Live::Polite));
                            if m.undo {
                                ui.add_space(6.0);
                                let blue = if t.dark { super::theme::LIGHT.accent } else { super::theme::DARK.accent };
                                undo = ui
                                    .add(
                                        egui::Button::new(RichText::new("Undo").font(bold(13.0)).color(blue))
                                            .frame(false),
                                    )
                                    .clicked();
                            }
                            let x = ui.add(egui::Button::new(RichText::new(ph::X).color(ink)).frame(false));
                            x.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close this message"));
                            gone = x.clicked();
                        });
                    },
                );
            });
        if undo {
            self.actions.push(Action::Undo);
        }
        if undo || gone {
            self.toast = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_only_about_real_endings() {
        let t = |a: &str, b: &str| other_ending(a, b);
        assert_eq!(t("a.jpg", "a.png"), Some((".jpg".into(), ".png".into())));
        assert_eq!(t("a.jpg", "a"), Some((".jpg".into(), String::new())));
        for (a, b) in [
            ("a.jpg", "b.JPG"),
            (".bashrc", ".profile"),
            ("a", "a.txt"),
            ("Notes from 1.5 to be done", "x"),
            ("a.", "b"),
            ("a.b", "c.b"),
        ] {
            assert_eq!(t(a, b), None, "{a} {b}");
        }
    }

    #[test]
    fn an_archive_gets_one_ending() {
        let mut p = Packing::new(vec!["/x/Photos".into()], Format::TarGz).unwrap();
        assert_eq!(p.making().to, PathBuf::from("/x/Photos.tar.gz"));
        let mut p = Packing::new(vec!["/x/a.txt".into(), "/x/b".into()], Format::Zip).unwrap();
        assert_eq!(p.name, "x");
        p.name = " mine.ZIP ".into();
        p.password = "secret".into();
        let m = p.making();
        assert_eq!((m.to, m.password.is_some()), (PathBuf::from("/x/mine.ZIP"), true));
        assert!(!format!("{:?}", m.password).contains("secret"));
        assert!(Packing::new(vec!["/".into()], Format::Zip).is_none());
    }
}
