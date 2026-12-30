//! Icons of the desktop's theme. Found and drawn by threads and then kept, so
//! that a folder is never held up by them.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};

use eframe::egui::{self, Color32, Painter, Rect, TextureHandle, pos2, vec2};

use super::{Msg, Sender};
use crate::core::desktop::Rgb;
use crate::core::icontheme::{self, IconTheme};
use crate::core::thumbs::Pixels;
use crate::core::{sync, tint};

pub struct Drawn {
    pub generation: u64,
    pub key: Box<str>,
    pub px: u32,
    pub image: Option<Pixels>,
    /// Which colour for folders it was drawn with.
    tint: u64,
}

struct Slot {
    px: u32,
    /// Stays while the same icon is made in another colour, so that nothing
    /// flickers.
    image: Option<TextureHandle>,
    waiting: bool,
    tint: u64,
}

struct Job {
    key: Box<str>,
    names: Vec<String>,
    px: u32,
    folder: bool,
}

#[derive(Default)]
struct Shared {
    jobs: Vec<Job>,
    generation: u64,
    name: String,
    /// The colour of folders, and how often it has changed.
    tint: (Option<Rgb>, u64),
    /// Opened by the first thread that needs it.
    theme: Option<Option<Arc<IconTheme>>>,
}

pub struct SysIcons {
    shared: Arc<(Mutex<Shared>, Condvar)>,
    have: HashMap<Box<str>, Vec<Slot>>,
    generation: u64,
    tint: (Option<Rgb>, u64),
    count: usize,
}

/// Sizes a texture is made in. Small ones are exact, so they stay sharp.
fn step(px: u32) -> u32 {
    const STEPS: [u32; 13] = [56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 512];
    if px <= 48 { px.max(8) } else { STEPS.into_iter().find(|s| *s >= px).unwrap_or(512) }
}

impl SysIcons {
    pub(super) fn start(out: &Sender) -> Self {
        let shared: Arc<(Mutex<Shared>, Condvar)> = Default::default();
        for i in 0..3 {
            let (s, out) = (shared.clone(), out.clone());
            let _ = sync::spawn(&format!("icons-{i}"), move || {
                loop {
                    let (job, theme, generation, colour) = sync::next(&s, |g| {
                        let job = g.jobs.pop()?;
                        let theme = g.theme.get_or_insert_with(|| IconTheme::open(&g.name).map(Arc::new)).clone();
                        Some((job, theme, g.generation, g.tint))
                    });
                    let mut image =
                        sync::shielded("icon", || icontheme::render(&theme?.find(&job.names, job.px)?, job.px))
                            .flatten();
                    if let (true, Some(c), Some((_, _, px))) = (job.folder, colour.0, &mut image) {
                        tint::tint(px, c);
                    }
                    out.send(Msg::Icon(Drawn { generation, key: job.key, px: job.px, image, tint: colour.1 }));
                }
            });
        }
        Self { shared, have: HashMap::new(), generation: 0, tint: (None, 0), count: 0 }
    }

    /// Use another theme, or another colour for folders, from now on.
    pub fn set(&mut self, name: &str, tint: Option<Rgb>) {
        let mut g = sync::lock(&self.shared.0);
        if self.tint.0 != tint {
            self.tint = (tint, self.tint.1 + 1);
            g.tint = self.tint;
        }
        if g.generation > 0 && g.name == name {
            return;
        }
        g.name = name.into();
        g.theme = None;
        g.jobs.clear();
        g.generation += 1;
        self.generation = g.generation;
        self.have.clear();
        self.count = 0;
    }

    pub fn accept(&mut self, ctx: &egui::Context, d: Drawn) {
        if d.generation != self.generation {
            return;
        }
        let image = d.image.map(|(w, h, px)| {
            let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px);
            ctx.load_texture("icon", img, egui::TextureOptions::LINEAR)
        });
        if let Some(slot) = self.have.get_mut(&*d.key).and_then(|v| v.iter_mut().find(|s| s.px == d.px)) {
            *slot = Slot { px: d.px, image, waiting: false, tint: d.tint };
        }
    }

    /// Paint an icon, asking for it first if need be. False if the theme has
    /// none, and something else should be drawn instead.
    pub fn paint(&mut self, p: &Painter, r: Rect, key: &str, names: impl FnOnce() -> Vec<String>, fade: f32) -> bool {
        self.draw(p, r, key, names, fade, false)
    }

    /// The same for the icon of a folder, which can have a colour of its own.
    pub fn paint_folder(
        &mut self,
        p: &Painter,
        r: Rect,
        key: &str,
        names: impl FnOnce() -> Vec<String>,
        fade: f32,
    ) -> bool {
        self.draw(p, r, key, names, fade, true)
    }

    fn draw(
        &mut self,
        p: &Painter,
        r: Rect,
        key: &str,
        names: impl FnOnce() -> Vec<String>,
        fade: f32,
        folder: bool,
    ) -> bool {
        let scale = p.pixels_per_point();
        let px = step((r.height() * scale).round() as u32);
        if self.count > 900 {
            // Weeks of zooming around: start over instead of growing for ever.
            self.have.clear();
            self.count = 0;
        }
        if !self.have.contains_key(key) {
            self.have.insert(key.into(), Vec::new());
        }
        let Some(slots) = self.have.get_mut(key) else { return false };
        let at = slots.iter().position(|s| s.px == px).unwrap_or_else(|| {
            slots.push(Slot { px, image: None, waiting: false, tint: u64::MAX });
            self.count += 1;
            slots.len() - 1
        });
        let slot = &mut slots[at];
        if !slot.waiting && (slot.tint == u64::MAX || (folder && slot.tint != self.tint.1)) {
            slot.waiting = true;
            sync::lock(&self.shared.0).jobs.push(Job { key: key.into(), names: names(), px, folder });
            self.shared.1.notify_one();
        }
        let tex = match &slots[at] {
            Slot { image: Some(t), .. } => t,
            Slot { waiting: false, .. } => return false,
            // While zooming, the last size does until the right one is there.
            _ => match slots.iter().filter_map(|s| Some((s.px.abs_diff(px), s.image.as_ref()?))).min_by_key(|s| s.0) {
                Some((_, t)) => t,
                None => return true,
            },
        };
        let s = tex.resolution_vec2();
        let k = r.height() / s.x.max(s.y);
        let mut q = Rect::from_center_size(r.center(), s * k);
        if px <= 48 {
            // On whole pixels, or the lines would blur.
            q = Rect::from_min_size(
                pos2((q.min.x * scale).round() / scale, (q.min.y * scale).round() / scale),
                vec2(s.x, s.y) * k,
            );
        }
        p.image(tex.id(), q, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE.gamma_multiply(fade));
        true
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sizes() {
        assert_eq!([4, 18, 27, 48, 49, 100, 256, 900].map(super::step), [8, 18, 27, 48, 56, 112, 256, 512]);
    }
}
