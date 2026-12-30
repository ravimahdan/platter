//! A look at a file without opening it, for the pane on the right and as the
//! first thing quick look has to show.
//!
//! Large photos and videos take a moment to unpack, so three things hide that
//! wait: work starts when a file is selected, not when the space bar is pressed;
//! the files before and after it are made ready too; and until the large
//! version is there, the small copy from the cache or the camera is shown.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Rect, Ui, pos2, vec2};

use super::theme::{bold, font, left_line, text};
use super::{App, Loc, Msg, Sender, Thumb, is_media};
use crate::core::kinds::{Class, describe};
use crate::core::listing::Entry;
use crate::core::thumbs::Pixels;
use crate::core::{fmt, listing, sync, thumbs, users};

/// How many stay ready. A large picture takes about 10 MB.
const KEEP: usize = 7;
/// Moving past a file with the arrow keys is not yet interest in it.
const REST: Duration = Duration::from_millis(110);

pub enum Loaded {
    /// Shown until the real one is there.
    Small(Pixels),
    Picture(Pixels),
    Text(String),
    Folder(u64, u64),
    Nothing,
}

enum Content {
    Waiting,
    Picture(egui::TextureHandle),
    Text(String),
    Folder(u64, u64),
    Nothing,
}

pub struct Preview {
    pub mtime: i64,
    content: Content,
    small: Option<egui::TextureHandle>,
    since: Instant,
    used: u64,
}

impl Preview {
    pub fn texture(&self) -> Option<&egui::TextureHandle> {
        if let Content::Picture(t) = &self.content { Some(t) } else { None }
    }

    /// It was looked at, and there is nothing to show.
    pub fn nothing(&self) -> bool {
        matches!(self.content, Content::Nothing) && self.small.is_none()
    }

    /// The size of the picture, if there is one.
    pub fn picture(&self) -> Option<egui::Vec2> {
        self.texture().or(self.small.as_ref()).map(|t| t.resolution_vec2())
    }

    pub fn accept(&mut self, ctx: &egui::Context, l: Loaded) {
        let texture = |(w, h, px): Pixels| {
            let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px);
            ctx.load_texture("preview", img, egui::TextureOptions::LINEAR)
        };
        self.content = match l {
            Loaded::Small(px) => {
                if matches!(self.content, Content::Waiting) {
                    self.small = Some(texture(px));
                }
                return;
            }
            Loaded::Picture(px) => Content::Picture(texture(px)),
            Loaded::Text(s) => Content::Text(s),
            Loaded::Folder(d, f) => Content::Folder(d, f),
            Loaded::Nothing => Content::Nothing,
        };
        self.small = None;
    }
}

struct Job {
    path: PathBuf,
    mtime: i64,
    class: Class,
}

type Queue = Arc<(Mutex<Vec<Job>>, Condvar)>;

/// Two threads for the real thing, and one that only looks for small copies, so
/// that those never wait behind a large file.
pub struct Loader {
    large: Queue,
    small: Queue,
}

impl Loader {
    pub(super) fn start(out: &Sender) -> Self {
        let l = Self { large: Default::default(), small: Default::default() };
        for (name, q) in [("preview-1", &l.large), ("preview-2", &l.large), ("preview-small", &l.small)] {
            let (q, out, quick) = (q.clone(), out.clone(), name == "preview-small");
            let _ = sync::spawn(name, move || {
                loop {
                    // The newest first: that is what is being looked at.
                    let job = sync::next(&q, Vec::pop);
                    let loaded = sync::shielded("preview", || {
                        if quick {
                            thumbs::quick(&job.path).map(Loaded::Small)
                        } else {
                            Some(load(&job.path, job.class))
                        }
                    });
                    let failed = if quick { None } else { Some(Loaded::Nothing) };
                    if let Some(loaded) = loaded.unwrap_or(failed) {
                        out.send(Msg::Preview { path: job.path, mtime: job.mtime, loaded });
                    }
                }
            });
        }
        l
    }

    fn ask(&self, path: &Path, e: &Entry) {
        let queues = [Some(&self.large), is_media(e.class).then_some(&self.small)];
        for q in queues.into_iter().flatten() {
            sync::lock(&q.0).push(Job { path: path.into(), mtime: e.mtime, class: e.class });
            q.1.notify_one();
        }
    }

    /// Drop what has not been started. Returns it.
    fn clear(&self) -> Vec<PathBuf> {
        sync::lock(&self.small.0).clear();
        std::mem::take(&mut *sync::lock(&self.large.0)).into_iter().map(|j| j.path).collect()
    }
}

fn load(path: &Path, class: Class) -> Loaded {
    match class {
        Class::Folder => listing::count(path).map_or(Loaded::Nothing, |(d, f)| Loaded::Folder(d, f)),
        Class::Image | Class::Video | Class::Pdf => thumbs::large(path).map_or(Loaded::Nothing, Loaded::Picture),
        Class::Audio | Class::Archive | Class::DiskImage | Class::Font | Class::Model => Loaded::Nothing,
        _ => head(path).map_or(Loaded::Nothing, Loaded::Text),
    }
}

/// The start of a file, if it is text.
fn head(path: &Path) -> Option<String> {
    use std::io::Read;
    if !std::fs::metadata(path).ok()?.is_file() {
        return None; // Reading a pipe would wait for ever.
    }
    let mut buf = Vec::new();
    std::fs::File::open(path).ok()?.take(48 * 1024).read_to_end(&mut buf).ok()?;
    if buf.is_empty() || buf.contains(&0) {
        return None;
    }
    let s = match std::str::from_utf8(&buf) {
        Ok(s) => s,
        // Cut in the middle of a character at the very end.
        Err(e) if e.valid_up_to() + 4 > buf.len() => std::str::from_utf8(&buf[..e.valid_up_to()]).ok()?,
        Err(_) => return None,
    };
    let mut out = String::new();
    for line in s.lines().take(300) {
        out.extend(line.chars().take(400).map(|c| if c == '\t' { ' ' } else { c }));
        out.push('\n');
    }
    Some(out)
}

impl App {
    /// The selected file, with its preview asked for.
    pub(super) fn want_preview(&mut self) -> Option<(PathBuf, Entry)> {
        let tab = self.tab();
        let i = tab.cursor.filter(|i| tab.selected.contains(i))?;
        let e = tab.listing.entries.get(i as usize)?.clone();
        let path = tab.listing.path_of(i as usize);
        // The one looked at now, then its neighbours, the next one first.
        let mut near: Vec<u32> = Vec::new();
        if let Some(r) = tab.row_of(i) {
            near.extend(tab.rows.get(r + 1).into_iter().chain(r.checked_sub(1).and_then(|r| tab.rows.get(r))));
        }
        near.retain(|&i| is_media(tab.listing.entries[i as usize].class));
        let near: Vec<(PathBuf, Entry)> = near
            .into_iter()
            .map(|i| (tab.listing.path_of(i as usize), tab.listing.entries[i as usize].clone()))
            .collect();
        let fresh = |s: &Self, p: &Path, e: &Entry| s.previews.get(p).is_some_and(|v| v.mtime == e.mtime);
        if !fresh(self, &path, &e) || near.iter().any(|(p, e)| !fresh(self, p, e)) {
            self.ask_previews(std::iter::once((path.clone(), e.clone())).chain(near).collect());
        }
        let frame = self.frame;
        if let Some(v) = self.previews.get_mut(&path) {
            v.used = frame;
        }
        Some((path, e))
    }

    /// Ask for these, the first one first. Anything else still waiting its turn
    /// is dropped.
    fn ask_previews(&mut self, list: Vec<(PathBuf, Entry)>) {
        for p in self.previewer.clear() {
            self.previews.remove(&p);
        }
        for (path, e) in list.iter().rev() {
            if self.previews.get(path).is_none_or(|v| v.mtime != e.mtime) {
                let v = Preview {
                    mtime: e.mtime,
                    content: Content::Waiting,
                    small: None,
                    since: Instant::now(),
                    used: self.frame,
                };
                self.previews.insert(path.clone(), v);
                self.previewer.ask(path, e);
            }
        }
        while self.previews.len() > KEEP {
            let old = self
                .previews
                .iter()
                .filter(|(p, _)| !list.iter().any(|l| l.0 == **p))
                .min_by_key(|(_, v)| v.used)
                .map(|(p, _)| p.clone());
            match old {
                Some(p) => self.previews.remove(&p),
                None => break,
            };
        }
    }

    /// Start on the selected file before anyone asks to see it.
    pub(super) fn prepare_preview(&mut self, ctx: &egui::Context) {
        let tab = self.tab();
        let one = tab.single().filter(|_| tab.loc.lists() && tab.loc != Loc::Trash).and_then(|i| {
            let e = tab.listing.entries.get(i as usize)?;
            (is_media(e.class) && e.has(listing::META)).then(|| (tab.listing.path_of(i as usize), e.clone()))
        });
        let Some((path, e)) = one else {
            self.resting = None;
            return;
        };
        match &self.resting {
            Some((p, since)) if *p == path => {
                let left = REST.saturating_sub(since.elapsed());
                if !left.is_zero() {
                    ctx.request_repaint_after(left);
                } else if !self.previews.contains_key(&path) && !self.far_away(&path) {
                    self.ask_previews(vec![(path, e)]);
                }
            }
            _ => {
                self.resting = Some((path, Instant::now()));
                ctx.request_repaint_after(REST);
            }
        }
    }

    /// On a server. Nothing is fetched from there without being asked for.
    fn far_away(&self, p: &Path) -> bool {
        self.volume_of(&self.snapshot(), p).is_some_and(|(d, _)| d.bus == crate::core::drives::Bus::Network)
    }

    pub(super) fn preview_pane(&mut self, ui: &mut Ui) {
        let t = self.t;
        let r = ui.max_rect();
        left_line(ui.painter(), r, t.line);
        if self.tab().selected.len() > 1 {
            let n = self.tab().selected.len() as u64;
            text(
                ui.painter(),
                r.center(),
                Align2::CENTER_CENTER,
                format!("{} selected", fmt::plural(n, "item", "items")),
                font(13.0),
                t.dim,
            );
            return;
        }
        let Some((path, e)) = self.want_preview() else {
            text(ui.painter(), r.center(), Align2::CENTER_CENTER, "Select an item to see it here", font(13.0), t.dim);
            return;
        };
        egui::Frame::NONE.inner_margin(egui::Margin::same(16)).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt(("preview", &path)).auto_shrink(false).show(ui, |ui| {
                let w = ui.available_width();
                let (pic, _) = ui.allocate_exact_size(vec2(w, (w * 0.8).min(320.0)), egui::Sense::hover());
                self.show_content(ui, pic, &path, &e, 10.0, 1.6);
                ui.add_space(8.0);
                ui.add(egui::Label::new(egui::RichText::new(&*e.name).font(bold(14.0))).wrap());
                ui.add(egui::Label::new(egui::RichText::new(describe(&e.name, e.class)).color(t.dim)));
                ui.add_space(8.0);
                self.facts(ui, &path, &e);
            });
        });
    }

    fn facts(&mut self, ui: &mut Ui, path: &Path, e: &Entry) {
        let t = self.t;
        let link = if e.has(listing::LINK) { self.link_of(path) } else { None };
        let Some(v) = self.previews.get(path) else { return };
        let mut rows: Vec<(&str, String)> = Vec::new();
        match &v.content {
            Content::Folder(d, f) => rows.push((
                "Contains",
                format!("{}, {}", fmt::plural(*d, "folder", "folders"), fmt::plural(*f, "file", "files")),
            )),
            _ if !e.is_dir() => rows.push(("Size", format!("{} ({} bytes)", fmt::bytes(e.size), fmt::count(e.size)))),
            _ => {}
        }
        rows.push(("Modified", fmt::date(e.mtime, fmt::now())));
        if e.btime > 0 {
            rows.push(("Created", fmt::date(e.btime, fmt::now())));
        }
        rows.push(("Access", fmt::permissions(e.mode as u32)));
        rows.push(("Owner", format!("{}, group {}", users::user(e.uid), users::group(e.gid))));
        if let Some(to) = link {
            rows.push(("Links to", to));
        }
        if let Some(p) = path.parent() {
            rows.push(("In", p.to_string_lossy().into_owned()));
        }
        for (k, val) in rows {
            ui.horizontal_top(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(62.0, 17.0), egui::Sense::hover());
                text(ui.painter(), pos2(r.min.x, r.min.y), Align2::LEFT_TOP, k, font(12.0), t.dim);
                ui.add(egui::Label::new(egui::RichText::new(val).size(12.0)).wrap());
            });
        }
    }

    /// `most` is how far a small picture may be enlarged.
    pub(super) fn show_content(&mut self, ui: &mut Ui, r: Rect, path: &Path, e: &Entry, text_size: f32, most: f32) {
        let t = self.t;
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let Some(v) = self.previews.get(path) else { return };
        let waiting = matches!(v.content, Content::Waiting);
        // A little late is not worth a word.
        let late = waiting && v.since.elapsed() > Duration::from_millis(150);
        if waiting && !late {
            ui.ctx().request_repaint_after(Duration::from_millis(160));
        }
        let note = |ui: &Ui, y: f32| {
            let g = ui.painter().layout_no_wrap("Loading the large version…".into(), font(12.0), egui::Color32::WHITE);
            let b = Rect::from_center_size(pos2(r.center().x, y), g.size() + vec2(20.0, 10.0));
            ui.painter().rect_filled(b, 9, egui::Color32::from_black_alpha(150));
            ui.painter().galley(b.min + vec2(10.0, 5.0), g, egui::Color32::WHITE);
        };
        match &v.content {
            Content::Picture(tex) => {
                let s = tex.resolution_vec2();
                let k = (r.width() / s.x).min(r.height() / s.y).min(most);
                let shape =
                    egui::epaint::RectShape::filled(Rect::from_center_size(r.center(), s * k), 6, egui::Color32::WHITE)
                        .with_texture(tex.id(), whole);
                ui.painter().add(shape);
                return;
            }
            Content::Text(s) => {
                ui.painter().rect_filled(r, 8, t.page);
                let inner = r.shrink(10.0);
                ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                    egui::ScrollArea::both().id_salt(("text", path)).auto_shrink(false).show(ui, |ui| {
                        ui.add(
                            egui::Label::new(egui::RichText::new(s).font(egui::FontId::monospace(text_size))).extend(),
                        );
                    });
                });
                return;
            }
            _ => {}
        }
        let small = v.small.as_ref().map(|t| (t.id(), t.resolution_vec2())).or_else(|| match self.thumbs.get(path) {
            Some(Thumb::Ready { tex, size, .. }) if waiting => Some((tex.id(), *size)),
            _ => None,
        });
        if let Some((id, size)) = small.filter(|_| waiting) {
            let k = (r.width() / size.x).min(r.height() / size.y);
            let q = Rect::from_center_size(r.center(), size * k);
            ui.painter().add(egui::epaint::RectShape::filled(q, 6, egui::Color32::WHITE).with_texture(id, whole));
            if late {
                note(ui, q.max.y - 24.0);
            }
            return;
        }
        let s = r.height().min(r.width()).min(170.0);
        let icon = Rect::from_center_size(r.center(), vec2(s, s));
        if late && is_media(e.class) {
            note(ui, icon.max.y + 26.0);
        }
        let p = ui.painter().clone();
        self.entry_icon(&p, icon, path.parent(), e, 1.0);
    }
}
