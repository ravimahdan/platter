//! Colour themes that come with Platter, for those who want it to look
//! different from the rest of the desktop.

use super::desktop::{Palette, Rgb};

/// A colour theme.
pub struct Named {
    /// How it is written in the settings file.
    pub id: &'static str,
    pub name: &'static str,
    pub palette: Palette,
}

const fn hex(v: u32) -> Rgb {
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

const fn theme(id: &'static str, name: &'static str, base: u32, window: u32, text: u32, accent: u32) -> Named {
    Named {
        id,
        name,
        palette: Palette { base: hex(base), window: hex(window), text: hex(text), accent: hex(accent), border: None },
    }
}

/// Those on offer.
pub static ALL: [Named; 14] = [
    theme("snow", "Snow", 0xffffff, 0xf2f2f7, 0x1d1d1f, 0x007aff),
    theme("graphite", "Graphite", 0x1e1e20, 0x2a2a2d, 0xf2f2f4, 0x0a84ff),
    theme("midnight", "Midnight", 0x000000, 0x101013, 0xededf0, 0x4c9dff),
    theme("sepia", "Sepia", 0xfbf5e9, 0xf1e7d3, 0x3b2f22, 0xb0601f),
    theme("nord", "Nord", 0x2e3440, 0x3b4252, 0xeceff4, 0x88c0d0),
    theme("dracula", "Dracula", 0x282a36, 0x21222c, 0xf8f8f2, 0xbd93f9),
    theme("solarized-light", "Solarized Light", 0xfdf6e3, 0xeee8d5, 0x073642, 0x268bd2),
    theme("solarized-dark", "Solarized Dark", 0x002b36, 0x073642, 0xeee8d5, 0x2aa198),
    theme("gruvbox", "Gruvbox", 0x282828, 0x1d2021, 0xebdbb2, 0xfe8019),
    theme("latte", "Catppuccin Latte", 0xeff1f5, 0xe6e9ef, 0x3b3e54, 0x8839ef),
    theme("mocha", "Catppuccin Mocha", 0x1e1e2e, 0x181825, 0xcdd6f4, 0xcba6f7),
    theme("tokyo", "Tokyo Night", 0x1a1b26, 0x16161e, 0xc0caf5, 0x7aa2f7),
    theme("rose", "Rosé Pine", 0x191724, 0x1f1d2e, 0xe0def4, 0xebbcba),
    theme("forest", "Forest", 0x2d353b, 0x232a2e, 0xd3c6aa, 0xa7c080),
];

/// Colours offered for the accent on its own.
pub static ACCENTS: [(&str, Rgb); 8] = [
    ("Blue", hex(0x0a7aff)),
    ("Purple", hex(0xa04fd0)),
    ("Pink", hex(0xe8488a)),
    ("Red", hex(0xe0443e)),
    ("Orange", hex(0xf08020)),
    ("Yellow", hex(0xe5ac00)),
    ("Green", hex(0x4caf50)),
    ("Grey", hex(0x8c8c90)),
];

/// The theme with this name in the settings.
pub fn find(id: &str) -> Option<&'static Named> {
    ALL.iter().find(|t| t.id == id)
}

/// `#rrggbb`.
pub fn to_hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// The other way round, also without the `#`.
pub fn from_hex(s: &str) -> Option<Rgb> {
    let h = s.trim().strip_prefix('#')?;
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    u32::from_str_radix(h, 16).ok().map(hex)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_as_text() {
        assert_eq!(from_hex(&to_hex([1, 171, 255])), Some([1, 171, 255]));
        assert_eq!([from_hex("#12"), from_hex("123456"), from_hex("#12345é"), from_hex("#zzzzzz")], [None; 4]);
        assert!(find("nord").is_some() && find("x").is_none());
    }
}
