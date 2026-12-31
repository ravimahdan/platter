//! The icon of Platter itself, in the colours of the desktop.
//!
//! The panel and the menu do not ask the window for its icon, but look for a file
//! with its name. The one that is installed belongs to the package, so ours goes
//! into `~/.icons`, where desktops look before they look in the system. Every
//! file says that it is from here, and only such files are replaced or removed.

use std::fs::{self, File};
use std::io;
use std::path::Path;

use super::desktop::{Desktop, Rgb};
use super::{files, icontheme, themes};

/// The usual one.
pub const USUAL: &str = include_str!("../../assets/platter.svg");

/// What a PNG of ours has in it.
const OURS: (&str, &str) = ("Software", "Platter app icon");
const SIZES: [u32; 9] = [16, 22, 24, 32, 48, 64, 128, 256, 512];

fn mix(a: Rgb, b: Rgb, k: f32) -> Rgb {
    std::array::from_fn(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * k).round() as u8)
}

/// The icon as SVG: a plate on the accent colour, or on a dark ground if the
/// desktop is dark.
pub fn picture(d: &Desktop) -> String {
    const WHITE: Rgb = [255; 3];
    const BLACK: Rgb = [0; 3];
    let (accent, ground) = d.palette.map_or(([0x2f, 0x7f, 0xdc], [0x2b, 0x2e, 0x36]), |p| (p.accent, p.window));
    let (top, bottom, plate, slice) = if d.dark {
        (mix(ground, WHITE, 0.16), mix(ground, BLACK, 0.12), mix(accent, WHITE, 0.82), accent)
    } else {
        (mix(accent, WHITE, 0.14), mix(accent, BLACK, 0.24), mix(accent, WHITE, 0.92), mix(accent, WHITE, 0.5))
    };
    let mut s = USUAL.to_string();
    for (usual, now) in
        [("#4a9bf2", top), ("#1d63c4", bottom), ("#eef5fe", plate), ("#9dc8f7", slice), ("#1f69cb", bottom)]
    {
        s = s.replace(usual, &themes::to_hex(now));
    }
    s
}

fn ours(file: &Path) -> bool {
    let read = || png::Decoder::new(io::BufReader::new(File::open(file).ok()?)).read_info().ok();
    read().is_some_and(|r| r.info().uncompressed_latin1_text.iter().any(|t| (&*t.keyword, &*t.text) == OURS))
}

fn png_of(svg: &str, px: u32) -> io::Result<Vec<u8>> {
    let (w, h, rgba) = icontheme::svg_from(svg.as_bytes(), px).ok_or(io::ErrorKind::InvalidData)?;
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.add_text_chunk(OURS.0.into(), OURS.1.into())?;
    let mut e = e.write_header()?;
    e.write_image_data(&rgba)?;
    e.finish()?;
    Ok(out)
}

/// Put this icon into an icon theme, or take ours away again. What somebody else
/// has put there stays.
pub fn put(theme: &Path, svg: Option<&str>) -> io::Result<()> {
    let mut touched = false;
    for px in SIZES {
        let file = theme.join(format!("{px}x{px}/apps/{}.png", crate::APP_ID));
        let there = fs::symlink_metadata(&file).is_ok();
        if there && !ours(&file) {
            continue;
        }
        match svg {
            Some(s) => {
                let new = png_of(s, px)?;
                if there && fs::read(&file).is_ok_and(|old| old == new) {
                    continue;
                }
                files::write(&file, &new)?;
            }
            None if there => fs::remove_file(&file)?,
            None => continue,
        }
        touched = true;
    }
    if touched {
        // Desktops look at the date of this folder to notice a new icon.
        File::open(theme)?.set_modified(std::time::SystemTime::now())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::desktop::Palette;

    fn desktop(dark: bool, accent: Rgb) -> Desktop {
        let palette = Palette { base: [30; 3], window: [40; 3], text: [230; 3], accent, border: None };
        Desktop { dark, palette: Some(palette), ..Default::default() }
    }

    #[test]
    fn it_has_the_colours_of_the_desktop() {
        let green = [0x35, 0xa8, 0x54];
        let all = [picture(&desktop(true, green)), picture(&desktop(false, green)), picture(&Desktop::default())];
        assert!(all[0].contains("#35a854") && all[0] != all[1]);
        for s in &all {
            // All of the usual colours were found and replaced.
            for c in ["#4a9bf2", "#1d63c4", "#eef5fe", "#9dc8f7", "#1f69cb"] {
                assert!(USUAL.contains(c) && !s.contains(c), "{c}");
            }
            let (w, h, px) = icontheme::svg_from(s.as_bytes(), 64).unwrap();
            assert!((w, h) == (64, 64) && px.chunks(4).any(|p| p[3] == 255));
        }
    }

    #[test]
    fn only_our_own_files_are_replaced_and_removed() {
        let d = tempfile::tempdir().unwrap();
        let at = |px: u32| d.path().join(format!("{px}x{px}/apps/{}.png", crate::APP_ID));
        fs::create_dir_all(at(48).parent().unwrap()).unwrap();
        fs::write(at(48), "somebody else's").unwrap();
        // Nothing to take away yet, and nothing is made for that.
        put(d.path(), None).unwrap();
        assert!(!d.path().join("64x64").exists());

        put(d.path(), Some(&picture(&desktop(true, [200, 60, 60])))).unwrap();
        let red = fs::read(at(64)).unwrap();
        assert!(ours(&at(64)) && ours(&at(512)));
        put(d.path(), Some(&picture(&desktop(true, [60, 60, 200])))).unwrap();
        assert_ne!(fs::read(at(64)).unwrap(), red);
        put(d.path(), None).unwrap();
        assert!(SIZES.iter().all(|&px| at(px).exists() == (px == 48)));
        assert_eq!(fs::read(at(48)).unwrap(), b"somebody else's");
    }
}
