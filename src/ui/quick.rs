//! Quick look: the whole file, in a window over the others, on the space bar.
//!
//! Every kind of file is shown as what it is: documents page by page, text of
//! any length, video and music that play, archives as a list. Folders have
//! nothing to show here that the list does not say already.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, Ui, Vec2, pos2, vec2};
use egui_phosphor::regular as ph;

use super::theme::{BACK, Theme, bold, elided, font, icon_button_at, primary, secondary, solid, text};
use super::{Action, App, Msg, Sender, thread};
use crate::core::archive::list::{self as contents, Contents, Item};
use crate::core::kinds::{Class, classify, describe, extension};
use crate::core::listing::Entry;
use crate::core::media::{self, Info, Player, Wish};
use crate::core::sync::lock;
use crate::core::textfile::{EVERY, Row, TextFile};
use crate::core::thumbs::Pixels;
use crate::core::{fmt, pages, sync};

/// Pages kept ready for scrolling back. One takes about 5 MB.
const KEEP: usize = 14;
const BETWEEN: f32 = 12.0;

/// What threads find out.
pub enum Sight {
    Pages(Result<(PathBuf, Vec<(f32, f32)>), String>),
    Page { page: usize, width: u32, image: Option<Pixels> },
    Text(Option<Arc<TextFile>>),
    Media(Option<Info>),
    Cover(Pixels),
    Listed(Result<(), String>),
    Font(Option<Pixels>),
}

pub struct Quick {
    id: u64,
    path: PathBuf,
    mtime: i64,
    body: Body,
    /// Uses the whole window.
    big: bool,
    zoom: f32,
    pan: Vec2,
    /// Asked for with the keys: pages up or down, or right to an end.
    go: Go,
    since: Instant,
    /// Tab led to something in it, which gets the keys.
    pub(super) focus: bool,
    /// It has done what it was open for.
    over: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Go {
    Stay,
    By(f32),
    Start,
    End,
}

enum Body {
    /// Drawn from the previews, as they are ready first.
    Picture,
    Waiting(&'static str),
    Pages(Pages),
    Text(Text),
    Media(Box<Media>),
    List(Packed),
    Font(TextureHandle),
    Nothing(String),
}

/// An archive, and what is chosen in it.
struct Packed {
    all: Arc<Contents>,
    /// How far it is scrolled.
    at: f32,
    /// Names from the list. A folder stands for all that is in it.
    chosen: HashSet<String>,
    /// Where a range with Shift begins.
    from: usize,
    /// How many files that is, how large they are, and for how long a list.
    sum: Option<(usize, u64, u64)>,
}

impl Packed {
    fn new(all: Arc<Contents>) -> Self {
        Self { all, at: 0.0, chosen: HashSet::new(), from: 0, sum: None }
    }

    /// Itself, or a folder it is in.
    fn has(&self, name: &str) -> bool {
        !self.chosen.is_empty()
            && (self.chosen.contains(name) || name.match_indices('/').any(|(i, _)| self.chosen.contains(&name[..i])))
    }

    fn click(&mut self, k: usize, all: &[Item], m: egui::Modifiers) {
        let name = &all[k].name;
        if m.shift {
            if !m.command {
                self.chosen.clear();
            }
            let from = self.from.min(all.len() - 1);
            self.chosen.extend(all[from.min(k)..=from.max(k)].iter().map(|i| i.name.clone()));
        } else {
            self.from = k;
            if !m.command {
                self.chosen.clear();
                self.chosen.insert(name.clone());
            } else if !self.chosen.remove(name) {
                self.chosen.insert(name.clone());
            }
        }
        self.sum = None;
    }

    /// In the order of the list, and nothing twice.
    fn names(&self, all: &[Item]) -> Vec<String> {
        let mut left = self.chosen.clone();
        all.iter().filter(|i| left.remove(&i.name)).map(|i| i.name.clone()).collect()
    }

    fn sum(&mut self, all: &[Item]) -> (u64, u64) {
        match self.sum {
            Some((n, files, size)) if n == all.len() => (files, size),
            _ => {
                let of = all.iter().filter(|i| !i.dir && self.has(&i.name));
                let (files, size) = of.fold((0, 0u64), |(n, s), i| (n + 1, s.saturating_add(i.size)));
                self.sum = Some((all.len(), files, size));
                (files, size)
            }
        }
    }
}

// -------------------------------------------------------------------- pages

type Wanted = Arc<(Mutex<(Vec<(usize, u32)>, bool)>, Condvar)>;

struct Pages {
    sizes: Vec<(f32, f32)>,
    widest: f32,
    ready: HashMap<usize, (u32, Option<TextureHandle>)>,
    wanted: Wanted,
    /// Being drawn right now.
    busy: Vec<(usize, u32)>,
    /// The width on the screen, and since when. While the window changes its
    /// size, nothing is drawn again.
    width: (u32, Instant),
    now: usize,
    /// How far it is scrolled, and the size of the pages then.
    offset: Vec2,
    scale: f32,
}

impl Drop for Pages {
    fn drop(&mut self) {
        lock(&self.wanted.0).1 = true;
        self.wanted.1.notify_all();
    }
}

impl Pages {
    fn new(id: u64, pdf: PathBuf, sizes: Vec<(f32, f32)>, out: &Sender) -> Self {
        let wanted: Wanted = Default::default();
        for i in 0..3 {
            let (w, out, pdf) = (wanted.clone(), out.clone(), pdf.clone());
            thread(&format!("page-{i}"), move || {
                loop {
                    // The outer answer is whether the window has been closed.
                    let Some((page, width)) = sync::next(&w, |g| if g.1 { Some(None) } else { g.0.pop().map(Some) })
                    else {
                        return;
                    };
                    let image = pages::draw(&pdf, page, width);
                    out.send(Msg::Look(id, Sight::Page { page, width, image }));
                }
            });
        }
        let widest = sizes.iter().map(|s| s.0).fold(1.0, f32::max);
        Self {
            sizes,
            widest,
            ready: HashMap::new(),
            wanted,
            busy: Vec::new(),
            width: (0, Instant::now()),
            now: 0,
            offset: Vec2::ZERO,
            scale: 0.0,
        }
    }

    fn accept(&mut self, ctx: &egui::Context, page: usize, width: u32, image: Option<Pixels>) {
        self.busy.retain(|b| *b != (page, width));
        let tex = image.map(|(w, h, px)| {
            ctx.load_texture(
                "page",
                egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px),
                egui::TextureOptions::LINEAR,
            )
        });
        self.ready.insert(page, (width, tex));
        if self.ready.len() > KEEP {
            let now = self.now;
            if let Some(far) = self.ready.keys().copied().max_by_key(|p| p.abs_diff(now)) {
                self.ready.remove(&far);
            }
        }
    }

    fn show(&mut self, ui: &mut Ui, t: &Theme, r: Rect, zoom: f32, go: Go, first: Option<&TextureHandle>) {
        ui.painter().rect_filled(r, 8, t.page);
        // A page of text is easiest to read at about this width. Slides fit
        // into the window as a whole.
        let tallest = self.sizes.iter().map(|s| s.1 / s.0).fold(0.0, f32::max);
        let fit = if tallest < 0.9 {
            (r.width() - 32.0).min((r.height() - 24.0) / tallest)
        } else {
            (r.width() - 32.0).min(860.0)
        };
        let k = fit.max(80.0) * zoom / self.widest;
        let scale = ui.ctx().pixels_per_point();
        let px = (fit * zoom * scale).round() as u32;
        if self.width.0 != px {
            self.width = (px, if self.width.0 == 0 { Instant::now() - Duration::from_secs(1) } else { Instant::now() });
        }
        let settled = self.width.1.elapsed() > Duration::from_millis(140);
        if !settled {
            ui.ctx().request_repaint_after(Duration::from_millis(150));
        }
        let mut tops = Vec::with_capacity(self.sizes.len() + 1);
        let mut y = BETWEEN;
        for s in &self.sizes {
            tops.push(y);
            y += s.1 * k + BETWEEN;
        }
        let (tall, wide) = (y, (self.widest * k + 32.0).max(r.width()));
        let mut area = egui::ScrollArea::both().id_salt("pages").auto_shrink(false);
        match go {
            Go::Start => area = area.vertical_scroll_offset(0.0),
            Go::End => area = area.vertical_scroll_offset(tall),
            Go::By(n) => area = area.vertical_scroll_offset((self.offset.y + n * r.height() * 0.9).max(0.0)),
            // Not where the file before this one was left.
            Go::Stay if self.scale == 0.0 => area = area.scroll_offset(Vec2::ZERO),
            // What is in the middle stays there when the pages grow.
            Go::Stay if self.scale != k => {
                let half = r.size() / 2.0;
                let y = (self.offset.y + half.y) * k / self.scale - half.y;
                // Sideways, it was in the middle if it was not wider before.
                let x = if self.widest * self.scale + 32.0 <= r.width() {
                    (wide - r.width()) / 2.0
                } else {
                    (self.offset.x + half.x) * k / self.scale - half.x
                };
                area = area.scroll_offset(vec2(x, y).max(Vec2::ZERO));
            }
            Go::Stay => {}
        }
        self.scale = k;
        let mut need: Vec<usize> = Vec::new();
        ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
            let out = area.show_viewport(ui, |ui, view| {
                ui.set_min_size(vec2(wide, tall));
                let top = ui.max_rect().min;
                let from = tops.partition_point(|t| *t <= view.min.y).saturating_sub(1);
                let mid = view.center().y;
                self.now = tops.partition_point(|t| *t <= mid).saturating_sub(1);
                let mut last = from;
                for (i, y) in tops.iter().enumerate().skip(from).take_while(|(_, y)| **y <= view.max.y) {
                    last = i;
                    let size = vec2(self.sizes[i].0 * k, self.sizes[i].1 * k);
                    let page = Rect::from_min_size(pos2(top.x + (wide - size.x) / 2.0, top.y + y), size);
                    let p = ui.painter();
                    p.rect_filled(page, 2, Color32::WHITE);
                    match self.ready.get(&i) {
                        Some((_, Some(tex))) => picture(p, page, tex),
                        Some((_, None)) => drop(text(
                            p,
                            page.center(),
                            Align2::CENTER_CENTER,
                            "This page cannot be shown",
                            font(13.0),
                            Color32::GRAY,
                        )),
                        None => match first.filter(|_| i == 0) {
                            Some(tex) => picture(p, page, tex),
                            None => drop(text(
                                p,
                                page.center(),
                                Align2::CENTER_CENTER,
                                i + 1,
                                font(22.0),
                                Color32::from_gray(205),
                            )),
                        },
                    }
                    p.rect_stroke(page, 2, Stroke::new(1.0, t.line), StrokeKind::Outside);
                    need.push(i);
                }
                // Then the ones that come next, before anyone scrolls there.
                need.extend([last + 1, last + 2].into_iter().filter(|i| *i < self.sizes.len()));
                need.extend(from.checked_sub(1));
            });
            self.offset = out.state.clamped_offset();
        });
        if !settled {
            return;
        }
        let width = |i: usize| ((self.sizes[i].0 * k * scale).round() as u32).clamp(16, 5000);
        let mut jobs: Vec<(usize, u32)> = need
            .into_iter()
            .map(|i| (i, width(i)))
            .filter(|j| self.ready.get(&j.0).is_none_or(|h| h.0 != j.1))
            .collect();
        // The newest wish counts, and the page in view comes off the end first.
        jobs.reverse();
        let mut g = lock(&self.wanted.0);
        self.busy.retain(|b| !g.0.contains(b));
        jobs.retain(|j| !self.busy.contains(j));
        self.busy.extend(&jobs);
        if g.0 != jobs {
            g.0 = jobs;
            drop(g);
            self.wanted.1.notify_all();
        }
    }
}

fn picture(p: &egui::Painter, r: Rect, tex: &TextureHandle) {
    p.image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
}

// --------------------------------------------------------------------- text

struct Text {
    file: Arc<TextFile>,
    /// The first row in view, and how much of it is above the edge.
    top: u64,
    off: f32,
    blocks: HashMap<u64, Arc<Vec<Row>>>,
    numbers: bool,
}

impl Drop for Text {
    fn drop(&mut self) {
        self.file.stop.store(true, Relaxed);
    }
}

impl Text {
    fn row(&mut self, i: u64, rows: u64) -> Option<Row> {
        let n = i / EVERY;
        let full = |b: &Vec<Row>| b.len() as u64 == EVERY || (n * EVERY + b.len() as u64) >= rows;
        if !self.blocks.get(&n).is_some_and(|b| full(b)) {
            if self.blocks.len() > 24 {
                self.blocks.clear();
            }
            self.blocks.insert(n, Arc::new(self.file.block(n)));
        }
        self.blocks[&n].get((i % EVERY) as usize).cloned()
    }

    fn show(&mut self, ui: &mut Ui, t: &Theme, r: Rect, zoom: f32, go: Go) {
        let state = self.file.state();
        if !state.done {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        ui.painter().rect_filled(r, 8, t.page);
        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
        let f = egui::FontId::monospace(12.5 * zoom);
        let digit = super::theme::width(&p, "0", f.clone());
        let gutter = if self.numbers { digit * (state.lines.max(100).ilog10() + 1) as f32 + 26.0 } else { 14.0 };
        let wide = r.width() - gutter - 24.0;
        let rows = state.rows;
        let galley = |s: &mut Self, i: u64| {
            let row = s.row(i, rows);
            let mut job = egui::text::LayoutJob::simple(
                row.as_ref().map_or(String::new(), |r| r.text.clone()),
                f.clone(),
                t.text,
                wide.max(40.0),
            );
            job.wrap.break_anywhere = false;
            (p.layout_job(job), row.and_then(|r| r.line))
        };
        if rows == 0 {
            let say = if state.done { "This file is empty" } else { "Reading…" };
            text(&p, r.center(), Align2::CENTER_CENTER, say, font(13.0), t.dim);
            return;
        }

        // Where to: the wheel, the keys, or the bar at the side.
        let bar = Rect::from_min_max(pos2(r.max.x - 14.0, r.min.y + 6.0), pos2(r.max.x - 2.0, r.max.y - 6.0));
        let q = ui.interact(bar, ui.scope_id().with("text-bar"), BACK);
        let mut by = if ui.rect_contains_pointer(r) {
            -ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y))
        } else {
            0.0
        };
        match go {
            Go::Stay => {}
            Go::By(pages) => by += pages * r.height() * 0.9,
            Go::Start => (self.top, self.off) = (0, 0.0),
            Go::End => (self.top, self.off) = (rows - 1, 0.0),
        }
        if let Some(at) = q.interact_pointer_pos().filter(|_| q.dragged() || q.is_pointer_button_down_on()) {
            let k = ((at.y - bar.min.y) / bar.height()).clamp(0.0, 1.0) as f64;
            (self.top, self.off) = ((k * rows as f64) as u64, 0.0);
        }
        self.top = self.top.min(rows - 1);
        self.off += by;
        while self.off < 0.0 && self.top > 0 {
            self.top -= 1;
            self.off += galley(self, self.top).0.size().y;
        }
        self.off = self.off.max(0.0);
        loop {
            let h = galley(self, self.top).0.size().y;
            if self.off < h || self.top + 1 >= rows {
                break;
            }
            self.off -= h;
            self.top += 1;
        }
        // The last row stays at the bottom instead of being pulled up.
        let tall = r.height() - 20.0;
        let (mut below, mut i) = (-self.off, self.top);
        while below < tall && i < rows {
            below += galley(self, i).0.size().y;
            i += 1;
        }
        let mut gap = tall - below;
        while gap > 0.0 && (self.top > 0 || self.off > 0.0) {
            if self.off >= gap {
                self.off -= gap;
                break;
            }
            gap -= self.off;
            self.off = 0.0;
            if self.top == 0 {
                break;
            }
            self.top -= 1;
            self.off = galley(self, self.top).0.size().y;
        }

        let mut y = r.min.y + 10.0 - self.off;
        let mut i = self.top;
        while y < r.max.y && i < rows {
            let (g, line) = galley(self, i);
            if self.numbers
                && let Some(n) = line
            {
                text(&p, pos2(r.min.x + gutter - 14.0, y), Align2::RIGHT_TOP, n, f.clone(), t.faint);
            }
            let h = g.size().y;
            p.galley(pos2(r.min.x + gutter, y), g, t.text);
            y += h;
            i += 1;
        }
        let shown = (i - self.top) as f64;
        if shown < rows as f64 || self.top > 0 {
            let h = (bar.height() as f64 * shown / rows as f64).max(28.0) as f32;
            let k = (self.top as f64 / (rows as f64 - shown).max(1.0)).min(1.0) as f32;
            let at = Rect::from_min_size(pos2(bar.max.x - 8.0, bar.min.y + (bar.height() - h) * k), vec2(6.0, h));
            p.rect_filled(at, 3, if q.hovered() || q.dragged() { t.dim } else { t.faint.gamma_multiply(0.6) });
        }
    }
}

// -------------------------------------------------------------------- media

struct Media {
    path: PathBuf,
    info: Option<Info>,
    player: Option<Player>,
    picture: Option<TextureHandle>,
    /// Where it stands while nothing plays.
    at: f64,
    /// Only one picture is wanted, after jumping while it stood still.
    still: bool,
    /// Where the pointer has pulled the bar to.
    pulled: Option<f64>,
    moving: bool,
    width: u32,
}

impl Media {
    fn play(&mut self, from: f64, still: bool, ctx: &egui::Context) {
        let Some(i) = &self.info else { return };
        self.player = None;
        let ctx = ctx.clone();
        let wish = Wish { from, width: self.width, sound: !still, again: self.moving };
        self.player = Player::start(&self.path, i, wish, move || ctx.request_repaint());
        (self.at, self.still) = (from, still);
    }

    fn pause(&mut self) {
        if let Some(p) = self.player.take() {
            self.at = p.at();
        }
    }

    /// Take over the next picture, and notice the end.
    fn step(&mut self, ctx: &egui::Context) {
        let length = self.info.as_ref().map_or(0.0, |i| i.length);
        let Some(p) = &mut self.player else { return };
        if let Some((w, h, px)) = p.frame() {
            let img = egui::ColorImage::from_rgb([w, h], &px);
            match &mut self.picture {
                Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                None => self.picture = Some(ctx.load_texture("video", img, egui::TextureOptions::LINEAR)),
            }
            if self.still {
                self.player = None;
                return;
            }
        }
        let video = self.info.as_ref().is_some_and(|i| i.video.is_some());
        if p.over() || (!video && length > 0.0 && p.at() >= length) {
            self.player = None;
            self.at = 0.0;
        } else {
            ctx.request_repaint_after(p.wait());
        }
    }

    fn bar(&mut self, ui: &mut Ui, t: &Theme, r: Rect) {
        let Some(i) = &self.info else { return };
        let length = i.length;
        let playing = self.player.is_some() && !self.still;
        let now = self.pulled.unwrap_or_else(|| self.player.as_ref().filter(|_| playing).map_or(self.at, |p| p.at()));
        let now = if length > 0.0 { now.min(length) } else { now };
        let b = Rect::from_center_size(pos2(r.min.x + 18.0, r.center().y), vec2(34.0, 34.0));
        let q = ui.interact(b, ui.scope_id().with("play"), Sense::click());
        let word = if playing { "Pause" } else { "Play" };
        ui.painter().circle_filled(b.center(), 16.0, if q.hovered() { t.track } else { t.hover });
        text(
            ui.painter(),
            b.center(),
            Align2::CENTER_CENTER,
            if playing { ph::PAUSE } else { ph::PLAY },
            solid(15.0),
            t.text,
        );
        q.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, word));
        if q.on_hover_text(word).clicked() {
            if playing { self.pause() } else { self.play(self.at, false, ui.ctx()) }
        }
        let clock = |s: f64| {
            let s = s.max(0.0) as u64;
            if length >= 3600.0 {
                format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
            } else {
                format!("{}:{:02}", s / 60, s % 60)
            }
        };
        let w = if length >= 3600.0 { 62.0 } else { 46.0 };
        let y = r.center().y;
        text(ui.painter(), pos2(b.max.x + 10.0 + w / 2.0, y), Align2::CENTER_CENTER, clock(now), font(12.5), t.dim);
        if length <= 0.0 {
            return;
        }
        text(ui.painter(), pos2(r.max.x - w / 2.0 - 2.0, y), Align2::CENTER_CENTER, clock(length), font(12.5), t.dim);
        let track = Rect::from_min_max(pos2(b.max.x + 18.0 + w, y - 2.5), pos2(r.max.x - w - 12.0, y + 2.5));
        let q = ui.interact(track.expand2(vec2(6.0, 12.0)), ui.scope_id().with("place"), Sense::click_and_drag());
        if let Some(p) =
            q.interact_pointer_pos().filter(|_| q.is_pointer_button_down_on() || q.dragged() || q.clicked())
        {
            self.pulled = Some(((p.x - track.min.x) / track.width()).clamp(0.0, 1.0) as f64 * length);
        }
        if (q.drag_stopped() || q.clicked())
            && let Some(at) = self.pulled.take()
        {
            // Never quite to the end, or there would be nothing to show.
            self.play(at.min((length - 0.2).max(0.0)), !playing, ui.ctx());
        }
        let x = track.min.x + track.width() * (now / length).clamp(0.0, 1.0) as f32;
        ui.painter().rect_filled(track, 2.5, t.track);
        ui.painter().rect_filled(track.with_max_x(x), 2.5, t.accent);
        ui.painter().circle(pos2(x, y), 6.5, t.accent, Stroke::new(2.0, t.card));
        q.widget_info(|| egui::WidgetInfo::slider(true, now, "Place in the file"));
    }
}

// ------------------------------------------------------------------ opening

enum Way {
    Picture,
    Pdf,
    Office,
    Media,
    List,
    Font,
    Text,
    Nothing,
}

/// The best way to show a file with this name.
fn way(name: &str, class: Class) -> Way {
    let ext = extension(name.as_bytes()).map(|e| String::from_utf8_lossy(e).to_lowercase()).unwrap_or_default();
    match (class, ext.as_str()) {
        (Class::Image, "gif") => Way::Media,
        (Class::Image, _) => Way::Picture,
        (Class::Pdf, _) => Way::Pdf,
        (_, "doc" | "docx" | "odt" | "rtf" | "xls" | "xlsx" | "xlsm" | "ods" | "ppt" | "pptx" | "odp") => Way::Office,
        (_, "epub") => Way::List,
        (Class::Document, "mobi" | "azw3" | "pages" | "djvu")
        | (Class::Sheet, "numbers")
        | (Class::Slides, "key")
        | (Class::Audio, "mid" | "midi") => Way::Nothing,
        (Class::Video | Class::Audio, _) => Way::Media,
        (Class::Archive | Class::DiskImage, _) => Way::List,
        (Class::Font, _) => Way::Font,
        (Class::Model, _) => Way::Nothing,
        _ => Way::Text,
    }
}

const NONE: &str = "There is nothing to show for this kind of file.";

/// Why a file is not shown. Not being allowed to read it explains anything.
fn why(path: &Path, else_say: &str) -> Body {
    let locked = matches!(
        rustix::fs::access(path, rustix::fs::Access::READ_OK),
        Err(rustix::io::Errno::ACCESS | rustix::io::Errno::PERM)
    );
    Body::Nothing(if locked { "You do not have permission to read this file.".into() } else { else_say.into() })
}

impl App {
    /// Open quick look, or close it.
    pub(super) fn toggle_quick(&mut self) {
        if self.quick.take().is_some() {
            return;
        }
        let tab = self.tab();
        // For files only: a folder shows what is in it by being opened.
        let Some(i) = tab.cursor.filter(|i| tab.selected.contains(i)) else { return };
        let e = tab.listing.entries[i as usize].clone();
        if !e.is_dir() {
            let path = tab.listing.path_of(i as usize);
            self.quick = Some(Box::new(self.look_at(path, &e, None)));
        }
    }

    /// The next or the last file, passing over folders.
    pub(super) fn quick_step(&mut self, by: isize) {
        let tab = self.tab_mut();
        let Some(mut r) = tab.cursor.and_then(|c| tab.row_of(c)) else { return };
        while let Some(n) = r.checked_add_signed(by).filter(|n| *n < tab.rows.len()) {
            r = n;
            let i = tab.rows[r];
            if !tab.listing.entries[i as usize].is_dir() {
                tab.select_only(i);
                tab.reveal = true;
                return;
            }
        }
    }

    pub(super) fn quick_go(&mut self, go: Go) {
        if let Some(q) = &mut self.quick {
            // Two presses may come between two frames.
            q.go = match (q.go, go) {
                (Go::By(a), Go::By(b)) => Go::By(a + b),
                _ => go,
            };
        }
    }

    /// Everything in the archive.
    pub(super) fn quick_all(&mut self) {
        if let Some(Body::List(x)) = self.quick.as_mut().map(|q| &mut q.body) {
            x.chosen = lock(&x.all.items).iter().map(|i| i.name.clone()).collect();
            x.sum = None;
        }
    }

    pub(super) fn quick_zoom(&mut self, by: f32) {
        if let Some(q) = &mut self.quick {
            q.zoom = if by == 0.0 {
                1.0
            } else {
                (q.zoom * by).clamp(0.5, if matches!(q.body, Body::Text(_)) { 3.0 } else { 8.0 })
            };
            if q.zoom <= 1.0 {
                q.pan = Vec2::ZERO;
            }
        }
    }

    fn look_at(&mut self, path: PathBuf, e: &Entry, old: Option<&Quick>) -> Quick {
        let id = self.next_id;
        self.next_id += 1;
        let out = self.out.clone();
        let p = path.clone();
        let find = |name: &str, f: Box<dyn FnOnce() -> Sight + Send>| {
            let out = out.clone();
            thread(name, move || out.send(Msg::Look(id, f())));
        };
        let body = match way(&e.name, e.class) {
            Way::Picture => Body::Picture,
            Way::Pdf => {
                find("pages", Box::new(move || Sight::Pages(pages::sizes(&p).map(|s| (p, s)))));
                Body::Waiting("")
            }
            Way::Office => {
                find(
                    "office",
                    Box::new(move || Sight::Pages(pages::office(&p).and_then(|f| pages::sizes(&f).map(|s| (f, s))))),
                );
                Body::Waiting("Preparing the pages… The first time takes a few seconds.")
            }
            Way::Media => {
                find("media", Box::new(move || Sight::Media(media::probe(&p))));
                let moving = e.class == Class::Image;
                Body::Media(Box::new(Media {
                    path: path.clone(),
                    info: None,
                    player: None,
                    picture: None,
                    at: 0.0,
                    still: false,
                    pulled: None,
                    moving,
                    width: 1280,
                }))
            }
            Way::List => {
                let c = Arc::new(Contents::default());
                let (to, ctx) = (c.clone(), self.out.ctx.clone());
                find("archive", Box::new(move || Sight::Listed(contents::read(&p, &to, || ctx.request_repaint()))));
                Body::List(Packed::new(c))
            }
            Way::Font => {
                find("font", Box::new(move || Sight::Font(pages::font(&p))));
                Body::Waiting("")
            }
            Way::Text => {
                find("text", Box::new(move || Sight::Text(TextFile::open(&p).map(Arc::new))));
                Body::Waiting("")
            }
            Way::Nothing => Body::Nothing(NONE.into()),
        };
        Quick {
            id,
            path,
            mtime: e.mtime,
            body,
            big: old.is_some_and(|o| o.big),
            zoom: 1.0,
            pan: Vec2::ZERO,
            go: Go::Stay,
            since: Instant::now(),
            focus: false,
            over: false,
        }
    }

    pub(super) fn quick_accept(&mut self, id: u64, s: Sight) {
        let (out, ctx) = (self.out.clone(), self.out.ctx.clone());
        let Some(q) = self.quick.as_mut().filter(|q| q.id == id) else { return };
        let texture = |(w, h, px): Pixels| {
            ctx.load_texture(
                "look",
                egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px),
                egui::TextureOptions::LINEAR,
            )
        };
        match s {
            Sight::Pages(Ok((pdf, sizes))) => q.body = Body::Pages(Pages::new(id, pdf, sizes, &out)),
            // The first page may still be there as a picture.
            Sight::Pages(Err(_)) if self.previews.get(&q.path).is_some_and(|v| v.picture().is_some()) => {
                q.body = Body::Picture
            }
            Sight::Pages(Err(e)) => q.body = why(&q.path, &e),
            Sight::Page { page, width, image } => {
                if let Body::Pages(p) = &mut q.body {
                    p.accept(&ctx, page, width, image);
                }
            }
            Sight::Text(Some(file)) => {
                let numbers = classify(q.path.file_name().unwrap_or_default().as_encoded_bytes()) == Class::Code;
                q.body = Body::Text(Text { file: file.clone(), top: 0, off: 0.0, blocks: HashMap::new(), numbers });
                thread("text", move || file.scan(|| ctx.request_repaint()));
            }
            Sight::Text(None) => q.body = why(&q.path, NONE),
            Sight::Font(None) => q.body = why(&q.path, "This font cannot be read. It may be damaged."),
            Sight::Font(Some(px)) => q.body = Body::Font(texture(px)),
            Sight::Media(info) => {
                let Body::Media(m) = &mut q.body else { return };
                match info {
                    // A GIF that does not move is just a picture.
                    Some(i) if !m.moving || i.length > 0.15 => {
                        if i.cover {
                            let (p, out) = (q.path.clone(), out.clone());
                            thread("cover", move || {
                                if let Some(px) = media::cover(&p) {
                                    out.send(Msg::Look(id, Sight::Cover(px)));
                                }
                            });
                        }
                        m.info = Some(i);
                        m.play(0.0, false, &ctx);
                    }
                    _ if m.moving => q.body = Body::Picture,
                    None if self.previews.get(&q.path).is_some_and(|v| v.picture().is_some()) => q.body = Body::Picture,
                    _ if crate::core::places::program("ffprobe") => {
                        q.body = why(&q.path, "This file cannot be played. It may be damaged.")
                    }
                    _ => q.body = Body::Nothing("Install “ffmpeg” to play this here.".into()),
                }
            }
            Sight::Cover(px) => {
                if let Body::Media(m) = &mut q.body {
                    m.picture = Some(texture(px));
                }
            }
            Sight::Listed(Err(e)) => q.body = why(&q.path, &e),
            Sight::Listed(Ok(())) => {}
        }
    }

    // ------------------------------------------------------------- painting

    pub(super) fn quick_look(&mut self, ctx: &egui::Context) {
        let Some((path, e)) = self.want_preview().filter(|w| !w.1.is_dir()) else {
            self.quick = None;
            return;
        };
        let Some(mut q) = self.quick.take() else { return };
        if q.path != path || q.mtime != e.mtime {
            let same = q.path == path;
            let mut new = self.look_at(path, &e, Some(&q));
            // A log that grows stays where it is.
            if same && let (Body::Text(a), Body::Waiting(_)) = (&q.body, &new.body) {
                let (top, off, numbers) = (a.top, a.off, a.numbers);
                if let Some(f) = TextFile::open(&new.path).map(Arc::new) {
                    new.id = 0;
                    new.zoom = q.zoom;
                    new.body = Body::Text(Text { file: f.clone(), top, off, blocks: HashMap::new(), numbers });
                    let ctx = ctx.clone();
                    thread("text", move || f.scan(|| ctx.request_repaint()));
                }
            }
            *q = new;
        }
        if matches!(q.body, Body::Picture) && self.previews.get(&q.path).is_some_and(|v| v.nothing()) {
            q.body =
                why(&q.path, "This picture cannot be read. It may be damaged, or of a kind that is not known here.");
        }
        let t = self.t;
        let screen = ctx.content_rect();
        let id = egui::Id::unique("quick");
        let mut close = false;
        egui::Area::new(id).order(egui::Order::Middle).fixed_pos(screen.min).constrain(false).show(ctx, |ui| {
            let back = ui.allocate_rect(screen, BACK);
            ui.painter().rect_filled(screen, 0, Color32::from_black_alpha(if t.dark { 150 } else { 110 }));
            let card = self.quick_card(&q, screen);
            ui.interact(card, id.with("card"), BACK);
            ui.painter().add(ctx.global_style().visuals.window_shadow.as_shape(card, 14));
            ui.painter().rect(card, 14, t.card, Stroke::new(1.0, t.line), StrokeKind::Inside);
            let head = card.with_max_y(card.min.y + 48.0);
            let mut x = head.max.x - 27.0;
            let mut button = |ui: &Ui, glyph: &str, tip: &str| {
                let r = Rect::from_center_size(pos2(x, head.center().y), vec2(30.0, 30.0));
                x -= 32.0;
                icon_button_at(ui, t, r, glyph, tip, true, false).clicked()
            };
            close |= button(ui, ph::X, "Close  (Space)");
            let (glyph, tip) =
                if q.big { (ph::CORNERS_IN, "Smaller") } else { (ph::CORNERS_OUT, "Use the whole window") };
            if button(ui, glyph, tip) {
                q.big = !q.big;
            }
            if button(ui, ph::ARROW_SQUARE_OUT, "Open  (Enter)") {
                self.actions.push(Action::OpenSelection);
                close = true;
            }
            let info = self.quick_info(&q, &e);
            let right = x + 8.0;
            let title = Rect::from_min_max(head.min, pos2(right, head.max.y));
            let title = ui.interact(title, id.with("title"), Sense::hover());
            // Not how far it has been read, which changes all the time.
            let more = Some(&info).filter(|i| !i.contains(", read "));
            super::theme::spoken(&title, &more.map_or(e.name.to_string(), |i| format!("{}, {i}", e.name)));
            let n = if card.width() > 460.0 {
                text(ui.painter(), pos2(right, head.center().y), Align2::RIGHT_CENTER, info, font(12.5), t.dim).min.x
            } else {
                right
            };
            elided(
                ui.painter(),
                pos2(head.min.x + 20.0, head.center().y),
                n - head.min.x - 34.0,
                &e.name,
                bold(14.0),
                t.text,
            );
            let body = Rect::from_min_max(pos2(card.min.x + 14.0, head.max.y), card.max - vec2(14.0, 14.0));
            self.quick_body(ui, body, &mut q, &e);
            close |= q.over;
            close |= back.clicked() && back.interact_pointer_pos().is_some_and(|p| !card.contains(p));
        });
        q.go = Go::Stay;
        if !close {
            self.quick = Some(q);
        }
    }

    /// As large as what it shows needs, and no larger than the window.
    fn quick_card(&self, q: &Quick, screen: Rect) -> Rect {
        let most = screen.shrink2(vec2(
            if q.big { 8.0 } else { (screen.width() * 0.05).min(60.0) },
            if q.big { 8.0 } else { (screen.height() * 0.05).min(44.0) },
        ));
        if q.big {
            return most;
        }
        // Room around the picture: the edges, the title, the player's buttons.
        let around = |size: Vec2, extra: f32| {
            let rim = vec2(28.0, 62.0 + extra);
            let k = ((most.width() - rim.x) / size.x).min((most.height() - rim.y) / size.y).min(1.6);
            size * k + rim
        };
        let size = match &q.body {
            Body::Picture => match self.previews.get(&q.path).and_then(|v| v.picture()) {
                Some(s) => around(s, 0.0),
                None => vec2(760.0, 560.0),
            },
            Body::Font(tex) => around(tex.resolution_vec2(), 0.0),
            Body::Media(m) => match (&m.info, &m.picture) {
                (Some(i), Some(p)) if i.video.is_some() => {
                    around(p.resolution_vec2(), if m.moving { 0.0 } else { 46.0 })
                }
                (Some(i), _) if i.video.is_none() => vec2(480.0, 470.0),
                _ => match self.previews.get(&q.path).and_then(|v| v.picture()) {
                    Some(s) => around(s, 46.0),
                    None => vec2(760.0, 520.0),
                },
            },
            Body::Pages(p) if p.sizes.iter().all(|s| s.1 < s.0 * 0.9) => {
                let s = p.sizes[0];
                around(vec2(s.0, s.1) * 3.0, if p.sizes.len() > 1 { 60.0 } else { 24.0 }) + vec2(32.0, 0.0)
            }
            Body::Pages(_) => vec2(920.0, 4000.0),
            Body::Text(_) => vec2(980.0, 4000.0),
            Body::List(..) => vec2(760.0, 760.0),
            Body::Waiting(_) => vec2(920.0, 4000.0),
            Body::Nothing(_) => vec2(480.0, 360.0),
        };
        let size = vec2(size.x.max(360.0).min(most.width()), size.y.max(240.0).min(most.height()));
        Rect::from_center_size(screen.center(), size)
    }

    /// The line at the right of the title.
    fn quick_info(&self, q: &Quick, e: &Entry) -> String {
        let size = fmt::bytes(e.size);
        match &q.body {
            Body::Pages(p) if p.sizes.len() > 1 => format!("Page {} of {}  ·  {size}", p.now + 1, p.sizes.len()),
            Body::Text(x) => {
                let s = x.file.state();
                let far = if s.done {
                    String::new()
                } else {
                    format!(", read {:.0} %", s.seen as f64 / x.file.len.max(1) as f64 * 100.0)
                };
                format!("{}{far}  ·  {size}", fmt::plural(s.lines, "line", "lines"))
            }
            Body::List(x) => {
                let all = lock(&x.all.items);
                let n = all.iter().filter(|i| !i.dir).count() as u64;
                format!(
                    "{}, {} unpacked",
                    fmt::plural(n, "file", "files"),
                    fmt::bytes(all.iter().map(|i| i.size).sum())
                )
            }
            _ => format!("{size}  ·  {}", fmt::date(e.mtime, fmt::now())),
        }
    }

    fn quick_body(&mut self, ui: &mut Ui, r: Rect, q: &mut Quick, e: &Entry) {
        let t = self.t;
        let go = q.go;
        match &mut q.body {
            Body::Picture => {
                if q.zoom > 1.0 {
                    let d = ui
                        .interact(r, ui.scope_id().with("pan"), Sense::drag())
                        .on_hover_cursor(egui::CursorIcon::Grab);
                    let most = r.size() * (q.zoom - 1.0) / 2.0;
                    q.pan = (q.pan + d.drag_delta()).clamp(-most, most);
                }
                let at = Rect::from_center_size(r.center() + q.pan, r.size() * q.zoom);
                ui.scope(|ui| {
                    ui.set_clip_rect(r);
                    self.show_content(ui, at, &q.path, e, 12.5, 1.6 * q.zoom);
                });
            }
            Body::Waiting(say) => {
                if self.previews.get(&q.path).is_some_and(|v| v.picture().is_some()) {
                    return self.show_content(ui, r, &q.path, e, 12.5, 1.6);
                }
                // A little late is not worth a word.
                if q.since.elapsed() > Duration::from_millis(200) {
                    let c = r.center();
                    waiting(ui, t, c - vec2(0.0, 26.0));
                    text(
                        ui.painter(),
                        c + vec2(0.0, 14.0),
                        Align2::CENTER_CENTER,
                        if say.is_empty() { "Loading…" } else { say },
                        font(13.0),
                        t.dim,
                    );
                }
                ui.ctx().request_repaint_after(Duration::from_millis(60));
            }
            Body::Pages(p) => {
                let first = self.previews.get(&q.path).and_then(|v| v.texture());
                p.show(ui, t, r, q.zoom, go, first);
            }
            Body::Text(x) => x.show(ui, t, r, q.zoom, go),
            Body::Font(tex) => {
                let s = tex.resolution_vec2();
                let k = (r.width() / s.x).min(r.height() / s.y);
                picture(ui.painter(), Rect::from_center_size(r.center(), s * k), tex);
            }
            Body::Media(m) => {
                m.width = ((r.width() * ui.ctx().pixels_per_point()) as u32).clamp(320, 1600);
                m.step(ui.ctx());
                let bar = r.with_min_y(r.max.y - 40.0);
                let pic = if m.moving { r } else { r.with_max_y(bar.min.y - 6.0) };
                let sound = m.info.as_ref().filter(|i| i.video.is_none());
                match (&m.picture, sound) {
                    (Some(tex), None) => {
                        let s = tex.resolution_vec2();
                        let k = (pic.width() / s.x).min(pic.height() / s.y);
                        let at = Rect::from_center_size(pic.center(), s * k);
                        ui.painter().rect_filled(pic, 6, if q.big { Color32::BLACK } else { Color32::TRANSPARENT });
                        picture(ui.painter(), at, tex);
                    }
                    (None, None) => self.show_content(ui, pic, &q.path, e, 12.5, 1.6),
                    (cover, Some(i)) => {
                        let side = (pic.height() - 64.0).min(pic.width()).clamp(60.0, 300.0);
                        let at = Rect::from_center_size(
                            pos2(pic.center().x, pic.min.y + side / 2.0 + 4.0),
                            Vec2::splat(side),
                        );
                        match cover {
                            Some(tex) => {
                                let s = tex.resolution_vec2();
                                let shape = egui::epaint::RectShape::filled(
                                    Rect::from_center_size(at.center(), s * (side / s.x.max(s.y))),
                                    8,
                                    Color32::WHITE,
                                );
                                ui.painter()
                                    .add(shape.with_texture(tex.id(), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))));
                            }
                            None => {
                                let p = ui.painter().clone();
                                self.entry_icon(&p, at.shrink(side * 0.12), q.path.parent(), e, 1.0);
                            }
                        }
                        let mid = |y: f32, s: &str, f, c| {
                            let g =
                                super::theme::layout(ui.painter(), pic.width() - 20.0, 1, s, f, c, egui::Align::LEFT);
                            ui.painter().galley(pos2(pic.center().x - g.size().x / 2.0, y), g, c);
                        };
                        mid(at.max.y + 12.0, if i.title.is_empty() { &e.name } else { &i.title }, bold(15.0), t.text);
                        let by = [i.artist.as_str(), i.album.as_str()]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join("  ·  ");
                        mid(at.max.y + 34.0, &by, font(12.5), t.dim);
                    }
                }
                if !m.moving {
                    m.bar(ui, t, bar);
                }
            }
            Body::List(x) => (q.focus, q.over) = self.quick_list(ui, r, x, go, &q.path),
            Body::Nothing(why) => {
                let side = (r.height() * 0.42).clamp(48.0, 130.0);
                let p = ui.painter().clone();
                let mid = pos2(r.center().x, r.min.y + side / 2.0 + 14.0);
                self.entry_icon(&p, Rect::from_center_size(mid, Vec2::splat(side)), q.path.parent(), e, 1.0);
                let y = mid.y + side / 2.0;
                text(&p, pos2(mid.x, y + 26.0), Align2::CENTER_CENTER, describe(&e.name, e.class), bold(14.0), t.text);
                let g = p.layout(why.clone(), font(12.5), t.dim, r.width() - 40.0);
                p.galley(pos2(mid.x - g.size().x / 2.0, y + 42.0), g, t.dim);
                let b = Rect::from_center_size(pos2(mid.x, r.max.y - 24.0), vec2(120.0, 32.0));
                let open = ui
                    .scope_builder(
                        egui::UiBuilder::new().max_rect(b).layout(egui::Layout::top_down(egui::Align::Center)),
                        |ui| secondary(ui, "Open").clicked(),
                    )
                    .inner;
                if open {
                    self.actions.push(Action::OpenSelection);
                }
            }
        }
    }

    /// What is in an archive, and taking some of it out. Says whether something
    /// here has the keys, and whether that is all that was wanted.
    fn quick_list(&mut self, ui: &mut Ui, r: Rect, x: &mut Packed, go: Go, path: &Path) -> (bool, bool) {
        let t = self.t;
        let c = x.all.clone();
        let all = lock(&c.items);
        // In the Trash nothing is unpacked.
        let can = self.tab().loc != super::Loc::Trash && !all.is_empty();
        let bar = r.with_min_y(r.max.y - 34.0);
        let r = if can { r.with_max_y(bar.min.y - 10.0) } else { r };
        ui.painter().rect_filled(r, 8, t.page);
        let (mut focus, mut over) = (false, false);
        if all.is_empty() {
            let say = if c.done.load(Relaxed) { "There is nothing in it" } else { "Reading…" };
            text(ui.painter(), r.center(), Align2::CENTER_CENTER, say, font(13.0), t.dim);
            return (focus, over);
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink(6.0)), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut area = egui::ScrollArea::vertical().id_salt("archive").auto_shrink(false);
            match go {
                Go::Start => area = area.vertical_scroll_offset(0.0),
                Go::End => area = area.vertical_scroll_offset(all.len() as f32 * 24.0),
                Go::By(n) => area = area.vertical_scroll_offset((x.at + n * r.height() * 0.9).max(0.0)),
                Go::Stay if x.at < 0.0 => area = area.vertical_scroll_offset(0.0),
                Go::Stay => {}
            }
            let out = area.show_rows(ui, 24.0, all.len(), |ui, rows| {
                for k in rows {
                    let i = &all[k];
                    let sense = if can { Sense::click() } else { Sense::hover() };
                    let (line, q) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), sense);
                    if can {
                        if q.clicked() {
                            x.click(k, &all, ui.input(|i| i.modifiers));
                        }
                        if q.gained_focus() {
                            q.scroll_to_me(None);
                        }
                        focus |= q.has_focus();
                    }
                    let on = x.has(&i.name);
                    q.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, can, on, &i.name));
                    let back = match () {
                        () if on => Some(t.accent_soft),
                        () if can && q.hovered() => Some(t.hover),
                        () => (k % 2 == 1).then_some(t.stripe),
                    };
                    if let Some(c) = back {
                        ui.painter().rect_filled(line, 5, c);
                    }
                    if q.has_focus() {
                        ui.painter().rect_stroke(line, 5, Stroke::new(1.5, t.accent), StrokeKind::Inside);
                    }
                    let (dir, name) = i.name.rsplit_once('/').map_or(("", i.name.as_str()), |(d, n)| (d, n));
                    let class = if i.dir { Class::Folder } else { classify(name.as_bytes()) };
                    let p = ui.painter().clone();
                    let y = line.center().y;
                    self.name_icon(
                        &p,
                        Rect::from_center_size(pos2(line.min.x + 17.0, y), vec2(18.0, 18.0)),
                        class,
                        name,
                        0,
                        1.0,
                    );
                    let end = if i.dir {
                        line.max.x - 10.0
                    } else {
                        text(
                            &p,
                            pos2(line.max.x - 12.0, y),
                            Align2::RIGHT_CENTER,
                            fmt::bytes(i.size),
                            font(12.0),
                            t.dim,
                        )
                        .min
                        .x - 12.0
                    };
                    let x = line.min.x + 34.0;
                    let n = elided(&p, pos2(x, y), end - x, name, font(13.0), t.text);
                    if !dir.is_empty() {
                        elided(&p, pos2(n.max.x + 10.0, y), end - n.max.x - 10.0, dir, font(12.0), t.dim);
                    }
                }
            });
            x.at = out.state.clamped_offset().y;
        });
        if can {
            let (files, size) = x.sum(&all);
            let some = !x.chosen.is_empty();
            let mut to = None;
            let row = egui::Layout::right_to_left(egui::Align::Center);
            let left = ui.scope_builder(egui::UiBuilder::new().max_rect(bar).layout(row), |ui| {
                ui.add_enabled_ui(some, |ui| {
                    let here = primary(ui, t, "Extract here", false);
                    let there = secondary(ui, "Extract to…");
                    focus |= here.has_focus() || there.has_focus();
                    if here.clicked() {
                        let tab = self.tab().loc.folder().or_else(|| path.parent());
                        to = Some(tab.map(Path::to_path_buf));
                    } else if there.clicked() {
                        to = Some(None);
                    }
                    there.rect.min.x
                })
                .inner
            });
            let say = if some {
                format!("{} chosen, {}", fmt::plural(files, "file", "files"), fmt::bytes(size))
            } else {
                "Click what you want to extract. Ctrl and Shift choose more.".into()
            };
            let at = pos2(bar.min.x + 6.0, bar.center().y);
            elided(ui.painter(), at, left.inner - at.x - 12.0, &say, font(12.5), t.dim);
            let said = ui.interact(bar.with_max_x(left.inner - 8.0), ui.scope_id().with("chosen"), Sense::hover());
            super::theme::spoken(&said, &say);
            if let Some(to) = to {
                self.actions.push(Action::TakeOut { archive: path.into(), names: x.names(&all), to });
                over = true;
            }
        }
        (focus, over)
    }
}

impl Drop for Quick {
    fn drop(&mut self) {
        if let Body::List(x) = &self.body {
            x.all.stop.store(true, Relaxed);
        }
    }
}

/// Three dots that take turns.
fn waiting(ui: &Ui, t: &Theme, at: Pos2) {
    let k = (ui.input(|i| i.time) * 3.0) as usize % 3;
    for i in 0..3 {
        ui.painter().circle_filled(
            at + vec2(14.0 * (i as f32 - 1.0), 0.0),
            4.0,
            if i == k { t.accent } else { t.track },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_file_has_a_way() {
        let w = |n: &str| match way(n, classify(n.as_bytes())) {
            Way::Picture => "picture",
            Way::Pdf | Way::Office => "pages",
            Way::Media => "media",
            Way::List => "list",
            Way::Font => "font",
            Way::Text => "text",
            Way::Nothing => "",
        };
        for (n, want) in [
            ("a.jpg", "picture"),
            ("a.GIF", "media"),
            ("a.pdf", "pages"),
            ("a.DOCX", "pages"),
            ("a.csv", "text"),
            ("a.tex", "text"),
            ("a.pptx", "pages"),
            ("a.mp3", "media"),
            ("a.mkv", "media"),
            ("a.zip", "list"),
            ("a.iso", "list"),
            ("a.ttf", "font"),
            ("a.rs", "text"),
            ("README", "text"),
            ("a.log", "text"),
            ("a.gguf", ""),
        ] {
            assert_eq!(w(n), want, "{n}");
        }
    }
}
