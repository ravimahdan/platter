//! Finds and draws icons of the desktop's icon theme.
//! <https://specifications.freedesktop.org/icon-theme-spec/latest/>

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::desktop::data_folders;

struct Sub {
    path: String,
    /// In real pixels: the size on paper times its scale.
    size: u32,
    /// Drawn to look right at any size.
    any: bool,
}

struct Theme {
    roots: Vec<PathBuf>,
    subs: Vec<Sub>,
}

/// An icon theme, with the ones it is based on.
pub struct IconTheme {
    pub name: String,
    chain: Vec<Theme>,
}

type Sections = Vec<(String, HashMap<String, String>)>;

/// `[section]` and `key=value`, as in desktop files.
pub fn sections(text: &str) -> Sections {
    let mut out: Sections = Vec::new();
    for l in text.lines().map(str::trim) {
        if let Some(n) = l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            out.push((n.to_string(), HashMap::new()));
        } else if !l.starts_with('#')
            && let (Some((k, v)), Some(s)) = (l.split_once('='), out.last_mut())
        {
            s.1.entry(k.trim().to_string()).or_insert_with(|| v.trim().to_string());
        }
    }
    out
}

fn index(name: &str) -> Option<(Vec<PathBuf>, Sections)> {
    if name.is_empty() || name.contains('/') || name.starts_with('.') {
        return None;
    }
    let roots: Vec<PathBuf> = data_folders("icons").into_iter().map(|d| d.join(name)).filter(|d| d.is_dir()).collect();
    let text = roots.iter().find_map(|r| std::fs::read_to_string(r.join("index.theme")).ok())?;
    Some((roots, sections(&text)))
}

impl IconTheme {
    /// Find a theme by the name of its folder.
    pub fn open(name: &str) -> Option<Self> {
        let mut chain = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        let mut todo = vec![name.to_string()];
        while !todo.is_empty() && chain.len() < 12 {
            let n = todo.remove(0);
            if seen.contains(&n) {
                continue;
            }
            seen.push(n.clone());
            let Some((roots, parts)) = index(&n) else { continue };
            let main = parts.iter().find(|s| s.0 == "Icon Theme").map(|s| &s.1);
            // Parents come after everything already waiting, "hicolor" last.
            if let Some(p) = main.and_then(|m| m.get("Inherits")) {
                todo.extend(p.split(',').map(|s| s.trim().to_string()).filter(|s| s != "hicolor"));
            }
            let subs = parts
                .iter()
                .filter(|s| s.1.contains_key("Size") && !s.0.contains("symbolic"))
                .map(|(path, k)| {
                    let n = |key: &str, or: u32| k.get(key).and_then(|v| v.parse().ok()).unwrap_or(or);
                    Sub {
                        path: path.clone(),
                        size: n("Size", 48) * n("Scale", 1),
                        any: k.get("Type").is_some_and(|t| t == "Scalable"),
                    }
                })
                .collect();
            chain.push(Theme { roots, subs });
        }
        if chain.is_empty() {
            return None;
        }
        if let Some((roots, _)) = index("hicolor") {
            let subs = [
                ("48x48", 48, false),
                ("64x64", 64, false),
                ("128x128", 128, false),
                ("256x256", 256, false),
                ("32x32", 32, false),
                ("scalable", 128, true),
            ];
            chain.push(Theme {
                roots,
                subs: subs.iter().map(|s| Sub { path: format!("{}/apps", s.0), size: s.1, any: s.2 }).collect(),
            });
        }
        Some(Self { name: name.into(), chain })
    }

    /// The file for the first of these names that the theme or one of its
    /// parents has, in the size closest to `px`.
    pub fn find(&self, names: &[String], px: u32) -> Option<PathBuf> {
        if let Some(p) = names.iter().map(Path::new).find(|p| p.is_absolute() && p.is_file()) {
            return Some(p.to_path_buf());
        }
        for t in &self.chain {
            let mut subs: Vec<&Sub> = t.subs.iter().collect();
            // Making a larger one smaller looks better than the reverse.
            subs.sort_by_key(|s| {
                if s.any {
                    0
                } else if s.size >= px {
                    s.size - px
                } else {
                    (px - s.size) * 3
                }
            });
            for n in names.iter().filter(|n| !n.contains('/')) {
                for s in &subs {
                    for r in &t.roots {
                        for ext in ["png", "svg"] {
                            let f = r.join(&s.path).join(format!("{n}.{ext}"));
                            if f.is_file() {
                                return Some(f);
                            }
                        }
                    }
                }
            }
        }
        None
    }
}

/// Themes with icons for files and folders. Many others only have cursors.
pub fn installed() -> Vec<String> {
    let mut out: Vec<String> = data_folders("icons")
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|d| d.flatten())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !matches!(n.as_str(), "hicolor" | "default" | "locolor"))
        .filter(|n| {
            index(n).is_some_and(|(_, s)| {
                let shown = s
                    .iter()
                    .find(|s| s.0 == "Icon Theme")
                    .is_some_and(|m| m.1.get("Hidden").is_none_or(|h| h != "true"));
                shown && s.iter().any(|s| s.1.get("Context").is_some_and(|c| c.eq_ignore_ascii_case("places")))
            })
        })
        .collect();
    out.sort_by_key(|n| n.to_lowercase());
    out.dedup();
    out
}

/// The picture of a plain folder that belongs to this theme alone, the largest
/// one it has.
pub fn own_folder(root: &Path) -> Option<PathBuf> {
    let size = |p: &Path| {
        p.components()
            .filter_map(|c| c.as_os_str().to_str()?.split(['x', '@']).next()?.parse::<u32>().ok())
            .max()
            .unwrap_or(0)
    };
    let subs = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    // Both "places/48" and "48x48/places" are common.
    let mut dirs = vec![root.join("places")];
    dirs.extend(subs(&root.join("places")));
    dirs.extend(subs(root).into_iter().map(|d| d.join("places")));
    dirs.iter()
        .flat_map(|d| [d.join("folder.svg"), d.join("folder.png")])
        .filter(|f| f.is_file())
        .max_by_key(|f| size(f.strip_prefix(root).unwrap_or(f)))
}

/// Names of icons this theme has, for choosing one. Folders come first.
pub fn names(theme: &str) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    let Some((roots, parts)) = index(theme) else { return Vec::new() };
    for (path, keys) in parts.iter().filter(|s| s.1.contains_key("Size") && !s.0.contains("symbolic")) {
        if !keys.get("Context").is_some_and(|c| {
            ["places", "devices", "categories", "applications", "apps", "emblems", "mimetypes"]
                .contains(&c.to_lowercase().as_str())
        }) {
            continue;
        }
        for e in roots.iter().filter_map(|r| std::fs::read_dir(r.join(path)).ok()).flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if let Some(n) =
                n.strip_suffix(".svg").or_else(|| n.strip_suffix(".png")).filter(|n| !n.contains("symbolic"))
            {
                seen.insert((!n.starts_with("folder") as u8 + !n.starts_with("user-") as u8, n.to_string()));
            }
        }
    }
    let mut v: Vec<(u8, String)> = seen.into_iter().collect();
    v.sort_by_key(|n| (n.0 == 2, !n.1.starts_with("folder")));
    v.into_iter().map(|n| n.1).collect()
}

/// Pixels of an icon, `px` high: width, height and RGBA.
pub fn render(file: &Path, px: u32) -> Option<(u32, u32, Vec<u8>)> {
    if file.extension().is_some_and(|e| e == "svg" || e == "svgz") {
        return svg(file, px);
    }
    let img = image::ImageReader::open(file).ok()?.with_guessed_format().ok()?.decode().ok()?;
    let img = if img.height() > px + 1 { img.resize(px, px, image::imageops::FilterType::CatmullRom) } else { img }
        .into_rgba8();
    Some((img.width(), img.height(), img.into_raw()))
}

/// Draw an SVG file this many pixels wide.
pub fn svg(file: &Path, px: u32) -> Option<(u32, u32, Vec<u8>)> {
    if std::fs::metadata(file).ok()?.len() > 20_000_000 {
        return None;
    }
    svg_from(&std::fs::read(file).ok()?, px)
}

/// The same for one that has been read already.
pub fn svg_from(data: &[u8], px: u32) -> Option<(u32, u32, Vec<u8>)> {
    use resvg::{tiny_skia, usvg};
    // A picture must not pull in other files from the disk.
    let mut with = usvg::Resolvers::default();
    with.image_href.resolve_string = Box::new(|_, _, _| None);
    // Finding every font takes a moment, and icons have no text.
    static FONTS: std::sync::OnceLock<usvg::FontdbResolver> = std::sync::OnceLock::new();
    if data.starts_with(&[0x1f, 0x8b]) || memchr::memmem::find(data, b"<text").is_some() {
        with.font = FONTS.get_or_init(usvg::FontdbResolver::system);
    }
    let tree = usvg::Tree::from_data(data, &usvg::Options::default(), &with).ok()?;
    let s = tree.size();
    let k = px as f32 / s.width().max(s.height());
    let (w, h) = (((s.width() * k).round() as u32).max(1), ((s.height() * k).round() as u32).max(1));
    let mut map = tiny_skia::Pixmap::new(w, h)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut map.as_mut());
    let px = map.pixels().iter().flat_map(|p| {
        let c = p.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    });
    Some((w, h, px.collect()))
}

/// Names to look for, best first, for a file with this name.
pub fn names_for(file: &Path, program: bool) -> Vec<String> {
    let Some(mime) = super::apps::mime(file) else {
        let n = if program { "application-x-executable" } else { "text-x-generic" };
        return vec![n.into()];
    };
    let mut v = vec![mime.replace('/', "-")];
    // Icons are often filed under another name for the same type.
    let more: &[&str] = match mime.as_str() {
        "application/zip"
        | "application/gzip"
        | "application/x-tar"
        | "application/x-compressed-tar"
        | "application/vnd.rar"
        | "application/x-7z-compressed"
        | "application/x-xz-compressed-tar"
        | "application/zstd" => &["package-x-generic", "application-x-archive"],
        "application/vnd.debian.binary-package" => &["application-x-deb", "package-x-generic"],
        "application/vnd.efi.iso" | "application/x-iso9660-image" | "application/x-raw-disk-image" => {
            &["application-x-cd-image", "media-optical"]
        }
        "text/markdown" => &["text-x-markdown", "text-x-generic"],
        "text/csv" => &["x-office-spreadsheet"],
        m if m.contains("word") || m.contains("opendocument.text") || m.contains("rtf") => &["x-office-document"],
        m if m.contains("sheet") || m.contains("excel") => &["x-office-spreadsheet"],
        m if m.contains("presentation") || m.contains("powerpoint") => &["x-office-presentation"],
        m if m.starts_with("text/x-")
            || m.contains("script")
            || m.contains("json")
            || m.contains("yaml")
            || m.contains("toml") =>
        {
            &["text-x-script", "text-x-generic"]
        }
        _ => &[],
    };
    v.extend(more.iter().map(|s| s.to_string()));
    let major = mime.split('/').next().unwrap_or_default();
    if matches!(major, "audio" | "font" | "image" | "text" | "video") {
        v.push(format!("{major}-x-generic"));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_svg() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.svg");
        std::fs::write(&f, r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="8"><rect width="16" height="8" fill="#ff0000"/></svg>"##).unwrap();
        let (w, h, px) = render(&f, 32).unwrap();
        assert_eq!((w, h, &px[..4]), (32, 16, &[255, 0, 0, 255][..]));
        std::fs::write(&f, "not a picture").unwrap();
        assert!(render(&f, 32).is_none());
    }

    #[test]
    fn finds_the_closest_size() {
        let d = tempfile::tempdir().unwrap();
        for s in ["16", "48", "96"] {
            std::fs::create_dir_all(d.path().join(s)).unwrap();
            std::fs::write(d.path().join(s).join("folder.png"), "").unwrap();
        }
        let sub = |n: u32| Sub { path: n.to_string(), size: n, any: false };
        let t = IconTheme {
            name: "x".into(),
            chain: vec![Theme { roots: vec![d.path().into()], subs: vec![sub(16), sub(48), sub(96)] }],
        };
        let find = |px| {
            t.find(&["missing".into(), "folder".into()], px)
                .map(|p| p.parent().unwrap().file_name().unwrap().to_string_lossy().into_owned())
        };
        assert_eq!([find(16), find(20), find(50), find(300)], ["16", "16", "48", "96"].map(|s| Some(s.to_string())));
        assert_eq!(t.find(&["../secret".into()], 16), None);
    }
}
