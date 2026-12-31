//! Everything about a file or a folder in one window: what it is, who may use
//! it, which app opens it, and its icon.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Align2, Rect, RichText, Sense, Ui, pos2, vec2};
use egui_phosphor::regular as ph;

use super::dialogs::{choice, field};
use super::theme::{bold, elided, font, level, meter, secondary, text, tick_box};
use super::{Action, App, Msg, Sender, thread};
use crate::core::apps::{self, App as Program};
use crate::core::drives::Usage;
use crate::core::identity::Identity;
use crate::core::kinds::{Class, classify, describe};
use crate::core::perms::{self, Who};
use crate::core::sync::lock;
use crate::core::{custom_icon, drives, fmt, icontheme, scan, users};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    General,
    Access,
    Open,
    Icon,
}

pub struct Meta {
    /// Which one was looked at.
    id: Identity,
    dir: bool,
    mode: u32,
    uid: u32,
    gid: u32,
    size: u64,
    /// Read, written, made.
    times: [i64; 3],
    link: Option<(String, bool)>,
}

/// What everything inside adds up to, growing while a thread counts.
#[derive(Default)]
struct Total {
    progress: scan::Progress,
    folders: AtomicU64,
    done: AtomicBool,
}

pub struct Props {
    id: u64,
    pub items: Vec<PathBuf>,
    page: Page,
    meta: Option<Meta>,
    /// Counts how often it was looked at, as an answer may come late.
    looked: u64,
    total: Arc<Total>,
    room: Option<(PathBuf, Usage)>,
    apps: Option<Apps>,
    all_apps: bool,
    icons: Option<Icons>,
    asked: bool,
    find: String,
}

/// Colours of the folder with their pictures, and the names of all icons.
type Icons = (Vec<(String, PathBuf)>, Vec<String>);

struct Apps {
    mime: String,
    now: Option<String>,
    list: Vec<Program>,
}

/// Answers from threads.
pub enum Found {
    /// What it is, and how much room there is on its drive.
    Facts(u64, Option<Meta>, Option<(PathBuf, Usage)>),
    Apps {
        mime: String,
        now: Option<String>,
        list: Vec<Program>,
    },
    Icons(Vec<(String, PathBuf)>, Vec<String>),
    Picture(PathBuf),
}

impl Drop for Props {
    fn drop(&mut self) {
        self.total.progress.cancel.store(true, Relaxed);
    }
}

fn folders(d: &scan::Dir) -> u64 {
    d.dirs.iter().map(|d| 1 + folders(d)).sum()
}

/// What an item is, and how much room there is on its drive.
fn look(one: &Path) -> (Option<Meta>, Option<(PathBuf, Usage)>) {
    let meta = || {
        let l = std::fs::symlink_metadata(one).ok()?;
        let target = std::fs::metadata(one);
        let link = l.is_symlink().then(|| {
            (std::fs::read_link(one).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(), target.is_err())
        });
        // Rights belong to what a link points to; a link has none itself.
        let m = target.unwrap_or(l);
        let made = m
            .created()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs() as i64);
        Some(Meta {
            id: Identity::of(&m),
            dir: m.is_dir(),
            mode: m.mode() & 0o7777,
            uid: m.uid(),
            gid: m.gid(),
            size: m.len(),
            times: [m.atime(), m.mtime(), made],
            link,
        })
    };
    let room = drives::mount_of(one).and_then(|m| Some((m.point.clone(), drives::usage(&m.point)?)));
    (meta(), room)
}

impl Props {
    pub(super) fn new(items: Vec<PathBuf>, id: u64, slow: bool, out: &Sender) -> Self {
        let mut p = Self {
            id,
            items,
            page: Page::General,
            meta: None,
            looked: 0,
            total: Default::default(),
            room: None,
            apps: None,
            all_apps: false,
            icons: None,
            asked: false,
            find: String::new(),
        };
        p.refresh(out);
        let (total, items, ctx) = (p.total.clone(), p.items.clone(), out.ctx.clone());
        thread("properties", move || {
            for i in &items {
                let Ok(m) = std::fs::symlink_metadata(i) else { continue };
                if m.is_dir() {
                    if let Ok(d) = scan::scan(i, slow, &total.progress) {
                        total.folders.fetch_add(folders(&d) + u64::from(items.len() > 1), Relaxed);
                    }
                } else {
                    total.progress.files.fetch_add(1, Relaxed);
                    total.progress.bytes.fetch_add(m.blocks() * 512, Relaxed);
                }
            }
            total.done.store(true, Relaxed);
            ctx.request_repaint();
        });
        if let [one] = &p.items[..] {
            let (one, out) = (one.clone(), out.clone());
            thread("apps", move || {
                if one.is_dir() {
                    return;
                }
                let mime = apps::mime(&one).unwrap_or_else(|| "text/plain".into());
                let (now, list) = (apps::default_app(&mime), apps::apps_for(&one));
                out.send(Msg::Props(id, Found::Apps { mime, now, list }));
            });
        }
        p
    }

    /// Look at it, in a thread: its drive may not answer. Mostly it does at once,
    /// and then the window has it from the beginning.
    pub(super) fn refresh(&mut self, out: &Sender) {
        let [one] = &self.items[..] else { return };
        self.looked += 1;
        let (id, turn, one, out) = (self.id, self.looked, one.clone(), out.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        // Whether nobody waits here any more, and the answer if somebody does.
        let here: Arc<Mutex<(bool, Option<Found>)>> = Arc::default();
        let there = here.clone();
        thread("look", move || {
            let (meta, room) = look(&one);
            let f = Found::Facts(turn, meta, room);
            let mut place = lock(&there);
            if place.0 {
                drop(place);
                out.send(Msg::Props(id, f));
            } else {
                place.1 = Some(f);
                let _ = tx.send(());
            }
        });
        let _ = rx.recv_timeout(std::time::Duration::from_millis(40));
        let found = {
            let mut place = lock(&here);
            place.0 = true;
            place.1.take()
        };
        if let Some(f) = found {
            self.accept(id, f);
        }
    }

    pub fn accept(&mut self, id: u64, f: Found) -> Option<PathBuf> {
        if id != self.id {
            return None;
        }
        match f {
            Found::Facts(turn, meta, room) => {
                if turn == self.looked {
                    (self.meta, self.room) = (meta, room);
                }
            }
            Found::Apps { mime, now, list } => self.apps = Some(Apps { mime, now, list }),
            Found::Icons(c, n) => self.icons = Some((c, n)),
            Found::Picture(p) => return Some(p),
        }
        None
    }

    fn class(&self) -> Class {
        match (&self.meta, &self.items[..]) {
            (Some(m), _) if m.dir => Class::Folder,
            (_, [one]) => classify(one.file_name().unwrap_or_default().as_encoded_bytes()),
            _ => Class::Other,
        }
    }
}

fn line(ui: &mut Ui, dim: egui::Color32, name: &str, value: &str) {
    if value.is_empty() {
        return;
    }
    ui.horizontal_top(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(96.0, 18.0), Sense::hover());
        text(ui.painter(), pos2(r.max.x, r.min.y + 1.0), Align2::RIGHT_TOP, name, font(12.5), dim);
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(value).size(12.5)).wrap().selectable(true));
    });
}

impl App {
    pub(super) fn properties(&mut self, ui: &mut Ui, p: &mut Props, acts: &mut Vec<Action>) {
        let t = self.t;
        let one = if let [one] = &p.items[..] { Some(one.clone()) } else { None };
        let class = p.class();
        let mode = p.meta.as_ref().map_or(0, |m| m.mode);

        // What it is, at the top of every page.
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::hover());
        let icon = Rect::from_min_size(r.min, vec2(56.0, 56.0));
        let painter = ui.painter().clone();
        let (name, kind) = match &one {
            Some(f) => {
                self.path_icon(&painter, icon, f, class, mode);
                let raw = f.file_name().unwrap_or(f.as_os_str()).to_string_lossy().into_owned();
                let kind = describe(&raw, class);
                (
                    self.name_of(f),
                    if p.meta.as_ref().is_some_and(|m| m.link.is_some()) {
                        format!("Link to {}", if class == Class::Folder { "a folder".into() } else { kind })
                    } else {
                        kind
                    },
                )
            }
            None => {
                text(&painter, icon.center(), Align2::CENTER_CENTER, ph::FILES, font(44.0), t.dim);
                (fmt::plural(p.items.len() as u64, "item", "items"), super::what(&p.items[..1]) + " and others")
            }
        };
        elided(&painter, pos2(icon.max.x + 16.0, r.min.y + 19.0), r.width() - 76.0, &name, bold(16.0), t.text);
        elided(&painter, pos2(icon.max.x + 16.0, r.min.y + 41.0), r.width() - 76.0, &kind, font(12.5), t.dim);

        if one.is_some() {
            let dir = class == Class::Folder;
            let all = [
                (Page::General, "General"),
                (Page::Access, "Permissions"),
                (Page::Open, "Open with"),
                (Page::Icon, "Icon"),
            ];
            let shown: Vec<(Page, &str)> = all.into_iter().filter(|a| a.0 != Page::Open || !dir).collect();
            choice(ui, t, &mut p.page, &shown);
        }
        ui.add_space(6.0);
        let tall = (ui.ctx().content_rect().height() - 300.0).clamp(140.0, 330.0);
        ui.allocate_ui(vec2(ui.available_width(), tall), |ui| {
            ui.set_min_height(tall);
            egui::ScrollArea::vertical().id_salt((p.id, p.page as u8)).max_height(tall).auto_shrink(false).show(
                ui,
                |ui| {
                    ui.spacing_mut().item_spacing.y = 7.0;
                    match (p.page, &one) {
                        (Page::Access, Some(f)) => self.props_access(ui, p, f, acts),
                        (Page::Open, Some(f)) => self.props_open(ui, p, f, acts),
                        (Page::Icon, Some(f)) => self.props_icon(ui, p, f, acts),
                        _ => self.props_general(ui, p, one.as_deref()),
                    }
                },
            );
        });
    }

    /// The icon of any path: its own, that of a usual folder, or by its kind.
    pub(super) fn path_icon(&mut self, p: &egui::Painter, r: Rect, path: &Path, class: Class, mode: u32) {
        let own = path.parent().and_then(|d| self.marked.get(d)).and_then(|m| m.get(path.file_name()?)).cloned();
        if let Some(i) = own
            && self.sys.paint(p, r, &format!("mark:{i}"), || vec![i.clone()], 1.0)
        {
            return;
        }
        if let Some(k) = self.places.iter().find(|q| q.path == path).map(|q| q.kind)
            && self.place_icon(p, r, k, 1.0)
        {
            return;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.name_icon(p, r, class, &name, mode as u16, 1.0);
    }

    fn props_general(&mut self, ui: &mut Ui, p: &Props, one: Option<&Path>) {
        let t = self.t;
        let n = |a: &AtomicU64| a.load(Relaxed);
        let (g, done) = (&p.total.progress, p.total.done.load(Relaxed));
        if !done {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        let more = if done { "" } else { "  (counting…)" };
        let dir = p.meta.as_ref().is_none_or(|m| m.dir);
        if dir {
            let folders = if done {
                format!(", {}", fmt::plural(n(&p.total.folders), "folder", "folders"))
            } else {
                String::new()
            };
            line(ui, t.dim, "Contains", &format!("{}{folders}{more}", fmt::plural(n(&g.files), "file", "files")));
            line(ui, t.dim, "Size", &format!("{} on the drive{more}", fmt::bytes(n(&g.bytes))));
            if n(&g.unreadable) > 0 {
                line(
                    ui,
                    t.dim,
                    "",
                    &format!(
                        "{} could not be opened and are not counted.",
                        fmt::plural(n(&g.unreadable), "folder", "folders")
                    ),
                );
            }
        } else if let Some(m) = &p.meta {
            line(ui, t.dim, "Size", &format!("{}  ({} bytes)", fmt::bytes(m.size), fmt::count(m.size)));
        }
        if let Some(d) = one.and_then(Path::parent) {
            line(ui, t.dim, "In", &d.to_string_lossy());
        }
        if let Some(m) = &p.meta {
            if let Some((to, broken)) = &m.link {
                line(ui, t.dim, "Links to", &if *broken { format!("{to}, which is gone") } else { to.clone() });
            }
            ui.add_space(4.0);
            for (k, name) in [(2, "Created"), (1, "Changed"), (0, "Opened")] {
                line(ui, t.dim, name, &if m.times[k] == 0 { String::new() } else { fmt::date(m.times[k], fmt::now()) });
            }
        }
        if let Some((at, u)) = &p.room {
            ui.add_space(4.0);
            line(ui, t.dim, "Drive", &self.name_of(at));
            line(ui, t.dim, "Free on it", &format!("{} of {}", fmt::bytes(u.free), fmt::bytes(u.total)));
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 10.0), Sense::hover());
            let bar = Rect::from_min_max(pos2(r.min.x + 108.0, r.min.y), pos2(r.max.x - 14.0, r.min.y + 7.0));
            meter(ui.painter(), bar, u.fraction(), t.meter(level(u.fraction())));
        }
    }

    fn props_access(&mut self, ui: &mut Ui, p: &mut Props, f: &Path, acts: &mut Vec<Action>) {
        let t = self.t;
        let Some(m) = &p.meta else {
            ui.label("This can no longer be read.");
            return;
        };
        let me = rustix::process::geteuid().as_raw();
        let mine = m.uid == me || self.is_root;
        let owner = users::user(m.uid);
        let row = |ui: &mut Ui, name: &str, add: &mut dyn FnMut(&mut Ui)| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(96.0, 28.0), Sense::hover());
                text(ui.painter(), pos2(r.max.x, r.center().y), Align2::RIGHT_CENTER, name, font(12.5), t.dim);
                ui.add_space(4.0);
                add(ui);
            });
        };
        let mut mode = m.mode;
        row(ui, "Owner", &mut |ui| {
            let named = |uid: u32, n: &str| if uid == me { format!("{n} (you)") } else { n.to_string() };
            let mut people = users::people();
            for uid in [me, m.uid] {
                if !people.iter().any(|p| p.0 == uid) {
                    people.insert(0, (uid, users::user(uid)));
                }
            }
            let now = named(m.uid, &owner);
            let list = egui::ComboBox::from_id_salt("owner").selected_text(&now).width(230.0).show_ui(ui, |ui| {
                for (uid, n) in &people {
                    if ui.selectable_label(*uid == m.uid, named(*uid, n)).clicked() && *uid != m.uid {
                        acts.push(Action::SetOwner(f.into(), m.id, *uid));
                    }
                }
                if !self.is_root {
                    ui.label(RichText::new("Your password is asked for each time.").color(t.dim).size(11.5));
                }
            });
            super::theme::named_list(&list.response, "Owner", &now);
        });
        ui.add_enabled_ui(mine, |ui| {
            for (who, name) in [(Who::Owner, "may"), (Who::Group, "may"), (Who::Others, "Everyone else")] {
                if who == Who::Group {
                    let mut groups = users::mine();
                    if !groups.iter().any(|g| g.0 == m.gid) {
                        groups.insert(0, (m.gid, users::group(m.gid)));
                    }
                    row(ui, "Group", &mut |ui| {
                        let list = egui::ComboBox::from_id_salt("group")
                            .selected_text(&*users::group(m.gid))
                            .width(230.0)
                            .show_ui(ui, |ui| {
                                for (gid, n) in &groups {
                                    if ui.selectable_label(*gid == m.gid, &**n).clicked() && *gid != m.gid {
                                        acts.push(Action::SetGroup(f.into(), *gid));
                                    }
                                }
                            });
                        super::theme::named_list(&list.response, "Group", &users::group(m.gid));
                    });
                }
                let now = perms::access(mode, who, m.dir);
                row(ui, name, &mut |ui| {
                    let list = egui::ComboBox::from_id_salt(name.to_string() + &format!("{who:?}"))
                        .selected_text(perms::words(now, m.dir))
                        .width(230.0)
                        .show_ui(ui, |ui| {
                            for &a in perms::choices(m.dir) {
                                if ui.selectable_label(a == now, perms::words(a, m.dir)).clicked() {
                                    mode = perms::with(mode, who, a, m.dir);
                                }
                            }
                        });
                    let whose = match who {
                        Who::Owner => "The owner may",
                        Who::Group => "The group may",
                        Who::Others => "Everyone else may",
                    };
                    super::theme::named_list(&list.response, whose, perms::words(now, m.dir));
                });
            }
            if !m.dir {
                row(ui, "Program", &mut |ui| {
                    let mut on = perms::runs(mode);
                    if tick_box(ui, t, &mut on, "May be run as a program").clicked() {
                        mode = perms::with_run(mode, on);
                    }
                });
            }
        });
        row(ui, "In short", &mut |ui| {
            drop(ui.label(
                RichText::new(format!("{}  ({:03o})", fmt::permissions(mode), mode & 0o7777)).monospace().color(t.dim),
            ))
        });
        if mode != m.mode {
            acts.push(Action::SetMode(f.into(), mode));
        }
        if !mine {
            let who = if m.uid == 0 { "the system (root)".into() } else { owner.to_string() };
            ui.add(
                egui::Label::new(
                    RichText::new(format!("Only the owner can change this, and that is {who}."))
                        .color(t.dim)
                        .size(12.0),
                )
                .wrap(),
            );
        } else if m.dir {
            row(ui, "", &mut |ui| {
                let tip =
                    "Files and folders inside get the same rights. Programs stay programs. Can be undone with Ctrl+Z.";
                if secondary(ui, "Use for everything inside").on_hover_text(tip).clicked() {
                    acts.push(Action::Spread(f.into()));
                }
            });
        }
    }

    fn props_open(&mut self, ui: &mut Ui, p: &mut Props, f: &Path, acts: &mut Vec<Action>) {
        let t = self.t;
        let Some(a) = &mut p.apps else {
            ui.label(RichText::new("Looking for apps…").color(t.dim));
            return;
        };
        let ending = f
            .extension()
            .map(|e| format!("all .{} files", e.to_string_lossy().to_lowercase()))
            .unwrap_or_else(|| "all files like this".into());
        ui.add(
            egui::Label::new(
                RichText::new(format!("The app you choose opens {ending} from now on, in every program."))
                    .color(t.dim)
                    .size(12.0),
            )
            .wrap(),
        );
        let mut new = None;
        if p.all_apps {
            let now = a.now.clone().unwrap_or_default();
            new = self.choose_program(ui, &mut p.find, &now, 200.0);
        } else {
            for q in &a.list {
                let on = a.now.as_deref() == Some(&q.id);
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 12.0, 32.0), Sense::click());
                if on || resp.hovered() || resp.has_focus() {
                    ui.painter().rect_filled(r, 7, if on { t.accent_soft } else { t.hover });
                }
                let at = Rect::from_center_size(pos2(r.min.x + 20.0, r.center().y), vec2(22.0, 22.0));
                let painter = ui.painter().clone();
                if q.icon.is_empty()
                    || !self.sys.paint(&painter, at, &format!("name:{}", q.icon), || vec![q.icon.clone()], 1.0)
                {
                    text(&painter, at.center(), Align2::CENTER_CENTER, ph::CUBE, font(16.0), t.dim);
                }
                elided(&painter, pos2(r.min.x + 42.0, r.center().y), r.width() - 74.0, &q.name, font(13.0), t.text);
                if on {
                    text(
                        &painter,
                        pos2(r.max.x - 16.0, r.center().y),
                        Align2::CENTER_CENTER,
                        ph::CHECK,
                        bold(14.0),
                        t.accent,
                    );
                }
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &q.name));
                if resp.clicked() {
                    new = Some(q.clone());
                }
            }
            if a.list.is_empty() {
                ui.label("No app says it can open this.");
            }
            if secondary(ui, "Another app…").clicked() {
                p.all_apps = true;
            }
        }
        if let Some(q) = new {
            a.now = Some(q.id.clone());
            if !a.list.iter().any(|o| o.id == q.id) {
                a.list.insert(0, q.clone());
            }
            p.all_apps = false;
            acts.push(Action::DefaultApp(a.mime.clone(), q));
        }
    }

    fn props_icon(&mut self, ui: &mut Ui, p: &mut Props, f: &Path, acts: &mut Vec<Action>) {
        let t = self.t;
        let theme = match &self.cfg.icons {
            crate::core::config::Icons::Theme(n) => n.clone(),
            _ => self.desktop.icons.clone(),
        };
        if !std::mem::replace(&mut p.asked, true) {
            let (id, out, theme) = (p.id, self.out.clone(), theme);
            thread("icon-names", move || {
                out.send(Msg::Props(id, Found::Icons(custom_icon::colours(&theme), icontheme::names(&theme))))
            });
        }
        ui.horizontal(|ui| {
            if secondary(ui, "Choose a picture…").clicked() {
                let (id, out, from) = (p.id, self.out.clone(), f.to_path_buf());
                thread("picture", move || match apps::pick_picture(&from) {
                    Ok(Some(q)) => out.send(Msg::Props(id, Found::Picture(q))),
                    Ok(None) => {}
                    Err(e) => out.send(Msg::Failed(e)),
                });
            }
            let own = f
                .parent()
                .and_then(|d| self.marked.get(d))
                .is_some_and(|m| f.file_name().is_some_and(|n| m.contains_key(n)));
            ui.add_enabled_ui(own, |ui| {
                if secondary(ui, "Usual icon").clicked() {
                    acts.push(Action::SetIcon(f.into(), None));
                }
            });
        });
        let Some((colours, names)) = &p.icons else {
            ui.label(RichText::new("Looking for icons…").color(t.dim));
            return;
        };
        let painter = ui.painter().clone();
        let mut cell = |s: &mut Self, ui: &mut Ui, icon: &str, tip: &str, size: f32| {
            let (r, q) = ui.allocate_exact_size(vec2(size + 14.0, size + 12.0), Sense::click());
            if q.hovered() || q.has_focus() {
                ui.painter().rect_filled(r, 8, t.accent_soft);
            }
            s.sys.paint(
                &painter.with_clip_rect(ui.clip_rect()),
                Rect::from_center_size(r.center(), vec2(size, size)),
                &format!("mark:{icon}"),
                || vec![icon.to_string()],
                1.0,
            );
            q.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
            if q.on_hover_text(tip).clicked() {
                acts.push(Action::SetIcon(f.into(), Some(icon.to_string())));
            }
        };
        if p.meta.as_ref().is_some_and(|m| m.dir) && colours.len() > 1 {
            ui.label(RichText::new("Colour").font(bold(12.5)));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                for (name, file) in colours {
                    cell(self, ui, &file.to_string_lossy(), name, 36.0);
                }
            });
        }
        ui.label(RichText::new("Or another icon").font(bold(12.5)));
        field(ui, t, &mut p.find, "Search, for example: music", "icon-find");
        let find = p.find.trim().to_lowercase();
        let shown: Vec<&String> = names.iter().filter(|n| n.contains(&find)).collect();
        if shown.is_empty() {
            ui.label(RichText::new("No icon with that name.").color(t.dim));
        }
        let per = ((ui.available_width() - 12.0) / 50.0).floor().max(1.0) as usize;
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let rows = shown.len().div_ceil(per);
        // Only what is in view is drawn, as a theme has thousands.
        let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), rows as f32 * 48.0), Sense::hover());
        let view = ui.clip_rect();
        let from = ((view.min.y - all.min.y) / 48.0).floor().max(0.0) as usize;
        for row in from..rows {
            let y = all.min.y + row as f32 * 48.0;
            if y > view.max.y {
                break;
            }
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(Rect::from_min_size(pos2(all.min.x, y), vec2(all.width(), 48.0)))
                    .id_salt(row)
                    .layout(egui::Layout::left_to_right(egui::Align::Min)),
                |ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    for n in shown.iter().skip(row * per).take(per) {
                        cell(self, ui, n, n, 36.0);
                    }
                },
            );
        }
    }
}
