//! Documents as pages: PDF files, and Office files by way of LibreOffice.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::thumbs::Pixels;
use super::{places, proc, thumbs};

/// The size of each page in points, turned the way it is shown.
pub fn sizes(pdf: &Path) -> Result<Vec<(f32, f32)>, String> {
    let o = proc::run(Command::new("pdfinfo").args(["-f", "1", "-l", "1000000"]).arg(pdf), proc::LONG);
    let o = o.map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "Install “poppler-utils” to see all pages.".into()
        } else {
            e.to_string()
        }
    })?;
    let v = parse(&o.text());
    if !v.is_empty() {
        return Ok(v);
    }
    Err(if o.err.contains("assword") {
        "This file is protected with a password."
    } else {
        "The pages of this file cannot be read."
    }
    .into())
}

fn parse(text: &str) -> Vec<(f32, f32)> {
    let mut out: Vec<(f32, f32)> = Vec::new();
    for l in text.lines() {
        // `Page    1 size:  595 x 842 pts (A4)`, then `Page    1 rot:   90`
        let mut w = l.split_whitespace();
        if w.next() != Some("Page") || w.next().is_none_or(|n| n.parse::<u32>().is_err()) {
            continue;
        }
        match (w.next(), w.next().and_then(|v| v.parse::<f32>().ok())) {
            (Some("size:"), Some(a)) => {
                let b = w.nth(1).and_then(|v| v.parse::<f32>().ok()).unwrap_or(a);
                let ok = |v: f32| if v.is_finite() && v > 1.0 { v } else { 600.0 };
                out.push((ok(a), ok(b)));
            }
            (Some("rot:"), Some(r)) => {
                if r as i32 % 180 != 0
                    && let Some(s) = out.last_mut()
                {
                    *s = (s.1, s.0);
                }
            }
            _ => {}
        }
    }
    out
}

/// Draw one page, the first being 0, this many pixels wide.
pub fn draw(pdf: &Path, page: usize, width: u32) -> Option<Pixels> {
    let n = (page + 1).to_string();
    let o = proc::run(
        Command::new("pdftoppm")
            .args(["-f", &n, "-l", &n, "-scale-to-x", &width.to_string(), "-scale-to-y", "-1"])
            .arg(pdf),
        proc::LONG,
    )
    .ok()?;
    thumbs::ppm(&o.out)
}

fn folder() -> PathBuf {
    places::cache_dir().join("platter/office")
}

/// Turn an Office file into a PDF. Takes a few seconds the first time; the
/// result is kept, so that it is there at once the next time.
pub fn office(path: &Path) -> Result<PathBuf, String> {
    let m = std::fs::metadata(path).map_err(|e| e.to_string())?;
    let dir = folder();
    let key = md5::compute(format!("{}\n{}\n{}", thumbs::uri(path), m.mtime(), m.len()));
    let kept = dir.join(format!("{key:x}.pdf"));
    if kept.is_file() {
        // Used now, so it is not the first to go.
        let _ = std::fs::File::open(&kept).and_then(|f| f.set_modified(std::time::SystemTime::now()));
        return Ok(kept);
    }
    let work = dir.join(format!("work-{}-{key:x}", std::process::id()));
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    // With settings of its own, as LibreOffice starts only once for each.
    let profile = format!("-env:UserInstallation={}", thumbs::uri(&places::cache_dir().join("platter/office-profile")));
    let mut done = Err("Install LibreOffice to see this file here.".to_string());
    for program in ["soffice", "libreoffice"] {
        let s = proc::run(
            Command::new(program)
                .args([&profile, "--headless", "--norestore", "--convert-to", "pdf", "--outdir"])
                .arg(&work)
                .arg(path),
            proc::LONG * 4,
        );
        match s {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                done = Err(e.to_string());
                break;
            }
            Ok(_) => {}
        }
        let made = std::fs::read_dir(&work)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|e| e == "pdf"));
        done = match made {
            Some(p) => std::fs::rename(p, &kept).map(|()| kept.clone()).map_err(|e| e.to_string()),
            None => Err("LibreOffice could not read this file.".into()),
        };
        break;
    }
    let _ = std::fs::remove_dir_all(&work);
    trim(&dir, 200_000_000);
    done
}

/// Keep the newest ones, up to this many bytes.
fn trim(dir: &Path, most: u64) {
    let mut all: Vec<(std::time::SystemTime, u64, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "pdf"))
        .filter_map(|e| e.metadata().ok().and_then(|m| Some((m.modified().ok()?, m.len(), e.path()))))
        .collect();
    all.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut sum = 0;
    for (_, len, p) in all {
        sum += len;
        if sum > most {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// The letters of a font, in a few sizes.
pub fn font(path: &Path) -> Option<Pixels> {
    use resvg::{tiny_skia, usvg};
    let mut db = usvg::fontdb::Database::new();
    db.load_font_file(path).ok()?;
    let name = db.faces().next()?.families.first()?.0.clone();
    let safe: String = name.replace('&', "&amp;").replace('<', "&lt;").replace(['"', '\''], "");
    let (w, h) = (1400.0f32, 1000.0f32);
    let mut s = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" font-family="{safe}" fill="#1d1d1f"><rect width="100%" height="100%" fill="#ffffff"/>"##
    );
    for (y, size, t) in [
        (150, 96, safe.as_str()),
        (270, 56, "ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
        (350, 56, "abcdefghijklmnopqrstuvwxyz"),
        (430, 56, "0123456789 !?&amp;@#%()[]{}*+-=/"),
        (560, 72, "The quick brown fox jumps over"),
        (650, 48, "The quick brown fox jumps over the lazy dog"),
        (725, 34, "The quick brown fox jumps over the lazy dog"),
        (785, 24, "The quick brown fox jumps over the lazy dog"),
        (835, 18, "The quick brown fox jumps over the lazy dog"),
    ] {
        s.push_str(&format!(r#"<text x="60" y="{y}" font-size="{size}">{t}</text>"#));
    }
    s.push_str("</svg>");
    let resolver = usvg::FontdbResolver::new(move || db);
    let with = usvg::Resolvers { font: &resolver, ..Default::default() };
    let tree = usvg::Tree::from_data(s.as_bytes(), &usvg::Options::default(), &with).ok()?;
    let mut map = tiny_skia::Pixmap::new(w as u32, h as u32)?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut map.as_mut());
    Some((w as u32, h as u32, map.take()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_page_sizes() {
        let t = "Title:  Page 9 size: 1\nPages:           3\nPage    1 size:      595 x 842 pts (A4)\nPage    1 rot:       0\nPage    2 size:      612.5 x 792 pts\nPage    2 rot:       90\nPage    3 size:      0 x nan pts\n";
        assert_eq!(parse(t), [(595.0, 842.0), (792.0, 612.5), (600.0, 600.0)]);
        assert!(parse("Pages: 0").is_empty());
    }

    #[test]
    fn the_oldest_go_first() {
        let d = tempfile::tempdir().unwrap();
        for (k, n) in ["a", "b", "c"].iter().enumerate() {
            let p = d.path().join(format!("{n}.pdf"));
            std::fs::write(&p, [0; 100]).unwrap();
            std::fs::File::open(p)
                .unwrap()
                .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(k as u64))
                .unwrap();
        }
        trim(d.path(), 250);
        assert!(!d.path().join("a.pdf").exists() && d.path().join("b.pdf").exists() && d.path().join("c.pdf").exists());
    }
}
