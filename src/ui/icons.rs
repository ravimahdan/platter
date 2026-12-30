//! Icons for files, folders and drives. Drawn as shapes, so they are sharp at
//! any size and never have to be loaded.

use eframe::egui::{Align2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};
use egui_phosphor::regular as ph;

use super::theme::{Theme, bold, font, solid, text};
use crate::core::drives::Form;
use crate::core::kinds::{Class, extension};
use crate::core::places::Kind;

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub fn class_color(c: Class) -> Color32 {
    match c {
        Class::Folder => rgb(0x519ced),
        Class::Image => rgb(0x00a888),
        Class::Video => rgb(0x8a6cf0),
        Class::Audio => rgb(0xe24d8b),
        Class::Pdf => rgb(0xe0494a),
        Class::Document | Class::Text => rgb(0x3f86d8),
        Class::Sheet => rgb(0x1a9e4b),
        Class::Slides => rgb(0xe76624),
        Class::Code => rgb(0x5a7fa8),
        Class::Archive => rgb(0xc08a1e),
        Class::DiskImage => rgb(0x7d828a),
        Class::Font => rgb(0x7d828a),
        Class::Model => rgb(0xb05bd0),
        Class::Data => rgb(0x5f8a8b),
        Class::Program => rgb(0x6b7078),
        Class::Other => rgb(0x8b9099),
    }
}

pub fn class_glyph(c: Class) -> &'static str {
    match c {
        Class::Folder => ph::FOLDER,
        Class::Image => ph::IMAGE,
        Class::Video => ph::FILM_STRIP,
        Class::Audio => ph::MUSIC_NOTES,
        Class::Pdf => ph::FILE_PDF,
        Class::Document | Class::Text => ph::FILE_TEXT,
        Class::Sheet => ph::TABLE,
        Class::Slides => ph::PRESENTATION,
        Class::Code => ph::CODE,
        Class::Archive => ph::FILE_ZIP,
        Class::DiskImage => ph::DISC,
        Class::Font => ph::TEXT_AA,
        Class::Model => ph::BRAIN,
        Class::Data => ph::DATABASE,
        Class::Program => ph::CUBE,
        Class::Other => ph::FILE,
    }
}

/// A folder filling the width of `r`, in any colour.
pub fn folder(p: &Painter, r: Rect, colour: Color32) {
    let w = r.width();
    let h = w * 0.78;
    let r = Rect::from_center_size(r.center(), vec2(w, h));
    let round = |k: f32| CornerRadius::same((w * k).max(1.0) as u8);
    let (back, front) = (colour.lerp_to_gamma(Color32::BLACK, 0.12), colour.lerp_to_gamma(Color32::WHITE, 0.28));
    // The tab, the back, then the front lying over both.
    p.rect_filled(Rect::from_min_size(r.min, vec2(w * 0.44, h * 0.4)), round(0.07), back);
    p.rect_filled(Rect::from_min_max(pos2(r.min.x, r.min.y + h * 0.13), r.max), round(0.07), back);
    p.rect_filled(Rect::from_min_max(pos2(r.min.x, r.min.y + h * 0.27), r.max), round(0.07), front);
}

/// A sheet of paper with a folded corner.
fn page(p: &Painter, r: Rect, t: &Theme, class: Class, name: &str) {
    let h = r.height();
    let w = h * 0.77;
    let r = Rect::from_center_size(r.center(), vec2(w, h));
    let fold = w * 0.27;
    let (paper, edge) = if t.dark { (rgb(0x35383d), rgb(0x4a4e55)) } else { (rgb(0xfbfbfc), rgb(0xcfd3d9)) };
    let outline =
        vec![r.min, pos2(r.max.x - fold, r.min.y), pos2(r.max.x, r.min.y + fold), r.max, pos2(r.min.x, r.max.y)];
    p.add(Shape::convex_polygon(outline, paper, Stroke::new(1.0, edge)));
    p.add(Shape::convex_polygon(
        vec![pos2(r.max.x - fold, r.min.y), pos2(r.max.x, r.min.y + fold), pos2(r.max.x - fold, r.min.y + fold)],
        edge,
        Stroke::NONE,
    ));
    let c = class_color(class);
    let ext = extension(name.as_bytes()).filter(|e| e.len() <= 5 && e.is_ascii());
    let up = if ext.is_some() && h > 60.0 { h * 0.07 } else { 0.0 };
    text(p, r.center() - vec2(0.0, up), Align2::CENTER_CENTER, class_glyph(class), solid(h * 0.36), c);
    if let Some(e) = ext
        && h > 60.0
    {
        let s = String::from_utf8_lossy(e).to_uppercase();
        text(
            p,
            pos2(r.center().x, r.max.y - h * 0.15),
            Align2::CENTER_CENTER,
            s,
            bold((h * 0.11).clamp(9.0, 16.0)),
            t.dim,
        );
    }
}

/// The icon for a file or folder, in a square.
pub fn entry(p: &Painter, r: Rect, t: &Theme, class: Class, name: &str, folders: Color32) {
    if class == Class::Folder {
        folder(p, r, folders);
    } else if r.height() < 32.0 {
        text(p, r.center(), Align2::CENTER_CENTER, class_glyph(class), solid(r.height() * 0.98), class_color(class));
    } else {
        page(p, r, t, class, name);
    }
}

/// A small arrow in the corner that marks a link.
pub fn link_badge(p: &Painter, r: Rect, t: &Theme, broken: bool) {
    let s = (r.width() * 0.3).clamp(8.0, 18.0);
    let c = pos2(r.min.x + s * 0.5, r.max.y - s * 0.5);
    p.circle_filled(c, s * 0.62, t.bg);
    let (g, col) = if broken { (ph::X, t.crit) } else { (ph::LINK_SIMPLE, t.dim) };
    text(p, c, Align2::CENTER_CENTER, g, font(s), col);
}

pub fn place_glyph(k: Kind) -> &'static str {
    match k {
        Kind::Home => ph::HOUSE,
        Kind::Desktop => ph::DESKTOP,
        Kind::Documents => ph::FILE_TEXT,
        Kind::Downloads => ph::DOWNLOAD_SIMPLE,
        Kind::Music => ph::MUSIC_NOTES,
        Kind::Pictures => ph::IMAGE,
        Kind::Videos => ph::FILM_STRIP,
    }
}

/// Names of a place in icon themes, best first.
pub fn place_names(k: Kind) -> Vec<String> {
    let n: &[&str] = match k {
        Kind::Home => &["user-home", "folder-home", "folder"],
        Kind::Desktop => &["user-desktop", "folder-desktop", "folder"],
        Kind::Documents => &["folder-documents", "folder-document", "folder"],
        Kind::Downloads => &["folder-download", "folder-downloads", "folder"],
        Kind::Music => &["folder-music", "folder-sound", "folder"],
        Kind::Pictures => &["folder-pictures", "folder-images", "folder"],
        Kind::Videos => &["folder-videos", "folder-video", "folder"],
    };
    n.iter().map(|s| s.to_string()).collect()
}

/// A picture of the drive itself. Icon themes mostly have one picture for every
/// disk, so these are always our own: a chip for an SSD, a platter for a hard
/// disk, a case on a cable for anything plugged in, a stick for a USB stick.
pub fn drive(p: &Painter, r: Rect, t: &Theme, form: Form) {
    let (body, edge) = if t.dark { (rgb(0x3a3e44), rgb(0x5c626b)) } else { (rgb(0xe9ecf0), rgb(0xb4bac3)) };
    let mark = if t.dark { rgb(0x9aa1ab) } else { rgb(0x7f8691) };
    let s = r.width();
    let r = Rect::from_center_size(r.center(), vec2(s, s));
    let small = s < 26.0;
    let k = Stroke::new((s / if small { 18.0 } else { 34.0 }).max(1.0), edge);
    let round = |v: f32| CornerRadius::same((s * v).round() as u8);
    let shell = |q: Rect, v: f32| {
        p.rect(q, round(v), body, k, StrokeKind::Inside);
    };
    let light = |at: Pos2| {
        p.circle_filled(at, s * if small { 0.055 } else { 0.035 }, t.accent);
    };
    let bolt = |c: Pos2, h: f32, col: Color32| {
        let q = |x: f32, y: f32| c + vec2(x * h, y * h);
        p.add(Shape::convex_polygon(vec![q(0.10, -0.5), q(-0.28, 0.08), q(0.02, 0.08)], col, Stroke::NONE));
        p.add(Shape::convex_polygon(vec![q(-0.10, 0.5), q(0.28, -0.08), q(-0.02, -0.08)], col, Stroke::NONE));
    };
    // A plug on a short cable below the case.
    let cable = |from: Pos2| {
        let w = (s * 0.06).max(1.2);
        let end = pos2(from.x, r.max.y - s * 0.13);
        p.line_segment([from, end], Stroke::new(w, t.accent));
        p.rect_filled(
            Rect::from_center_size(end + vec2(0.0, s * 0.045), vec2(s * 0.24, s * 0.17)),
            round(0.04),
            t.accent,
        );
    };
    match form {
        Form::Network | Form::Disc => {
            if form == Form::Disc {
                p.circle(r.center(), s * 0.46, body, k);
                p.circle(r.center(), s * 0.14, t.bg, k);
            } else {
                text(p, r.center(), Align2::CENTER_CENTER, ph::NETWORK, font(s * 0.92), mark);
            }
        }
        Form::Card => {
            let b = Rect::from_center_size(r.center(), vec2(s * 0.68, s * 0.92));
            let cut = s * 0.2;
            p.add(Shape::convex_polygon(
                vec![
                    pos2(b.min.x, b.min.y),
                    pos2(b.max.x - cut, b.min.y),
                    pos2(b.max.x, b.min.y + cut),
                    b.max,
                    pos2(b.min.x, b.max.y),
                ],
                body,
                k,
            ));
            for i in 0..3 {
                let x = b.min.x + s * (0.13 + 0.14 * i as f32);
                p.line_segment(
                    [pos2(x, b.min.y + s * 0.1), pos2(x, b.min.y + s * 0.28)],
                    Stroke::new((s * 0.06).max(1.0), rgb(0xd9a93a)),
                );
            }
        }
        Form::Stick => {
            let b = Rect::from_center_size(r.center() + vec2(0.0, s * 0.13), vec2(s * 0.46, s * 0.7));
            shell(Rect::from_center_size(pos2(b.center().x, b.min.y - s * 0.1), vec2(s * 0.3, s * 0.27)), 0.03);
            p.rect(b, round(0.1), t.accent, Stroke::NONE, StrokeKind::Inside);
            p.circle_filled(pos2(b.center().x, b.max.y - s * 0.14), s * 0.06, body);
        }
        Form::HardDisk | Form::ExternalDisk => {
            let out = form == Form::ExternalDisk;
            let b = if out {
                Rect::from_min_size(pos2(r.center().x - s * 0.35, r.min.y + s * 0.01), vec2(s * 0.7, s * 0.74))
            } else {
                Rect::from_center_size(r.center(), vec2(s * 0.8, s * 0.96))
            };
            if out {
                cable(pos2(b.center().x, b.max.y));
            }
            shell(b, if out { 0.14 } else { 0.1 });
            let c = b.center() - vec2(0.0, if out { 0.0 } else { s * 0.1 });
            let disc = s * if out { 0.23 } else { 0.29 };
            p.circle(c, disc, if t.dark { rgb(0x4b5058) } else { rgb(0xf8f9fa) }, k);
            p.circle_filled(c, disc * 0.27, mark);
            if !out {
                // The arm, resting on the platter.
                let pivot = pos2(b.max.x - s * 0.16, b.max.y - s * 0.16);
                p.line_segment([pivot, c + vec2(s * 0.08, s * 0.12)], Stroke::new(s * 0.05, mark));
                p.circle_filled(pivot, s * 0.05, mark);
                light(pos2(b.min.x + s * 0.15, b.max.y - s * 0.13));
            }
        }
        Form::ExternalSsd => {
            let b = Rect::from_min_size(pos2(r.center().x - s * 0.33, r.min.y + s * 0.05), vec2(s * 0.66, s * 0.66));
            cable(pos2(b.center().x, b.max.y));
            shell(b, 0.16);
            bolt(b.center(), s * 0.42, mark);
        }
        Form::Ssd => {
            let b = Rect::from_center_size(r.center(), vec2(s * 0.98, s * 0.52));
            shell(b, 0.05);
            for i in 0..3 {
                let x = b.min.x + s * (0.13 + 0.23 * i as f32);
                let w = if i == 2 { 0.13 } else { 0.19 };
                p.rect_filled(
                    Rect::from_min_size(pos2(x, b.min.y + s * 0.13), vec2(s * w, s * 0.26)),
                    round(0.02),
                    mark,
                );
            }
            for i in 0..4 {
                let y = b.min.y + s * (0.11 + 0.09 * i as f32);
                p.line_segment(
                    [pos2(b.max.x - s * 0.07, y), pos2(b.max.x - s * 0.02, y)],
                    Stroke::new(s * 0.03, rgb(0xd9a93a)),
                );
            }
        }
    }
}
