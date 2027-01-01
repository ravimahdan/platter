//! Settings, kept as `key = value` lines in `~/.config/platter/settings`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::archive::Format;
use super::dates::Dates;
use super::desktop::Rgb;
use super::listing::SortKey;
use super::{files, themes};

/// How a folder is shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    List,
    Icons,
    Columns,
    /// Small icons with the name beside them, several to a line.
    Compact,
    /// Larger ones, with the kind and the size as well.
    Tiles,
}

impl View {
    /// Several to a line, one line below the other?
    pub fn is_grid(self) -> bool {
        matches!(self, Self::Icons | Self::Compact | Self::Tiles)
    }

    /// What it is called in the settings.
    pub fn id(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Icons => "icons",
            Self::Columns => "columns",
            Self::Compact => "compact",
            Self::Tiles => "tiles",
        }
    }
}

/// Light, dark, or as the desktop is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    System,
    Light,
    Dark,
    /// One of `themes::ALL`, by its id.
    Named(&'static str),
    /// The user's own colours.
    Custom,
}

/// Where the pictures of files and folders come from.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Icons {
    Desktop,
    Own,
    Theme(String),
}

/// Steps for the size of the whole app.
pub const APP_SIZES: [f32; 11] = [0.7, 0.8, 0.9, 1.0, 1.1, 1.2, 1.3, 1.5, 1.7, 2.0, 2.5];
/// The smallest window that is still of use.
pub const SMALLEST: (f32, f32) = (480.0, 360.0);

/// Heights of a row that can be chosen.
pub const LIST_SIZES: std::ops::RangeInclusive<f32> = 16.0..=96.0;
/// Sizes of an icon that can be chosen.
pub const ICON_SIZES: std::ops::RangeInclusive<f32> = 32.0..=256.0;
/// And of tiles.
pub const TILE_SIZES: std::ops::RangeInclusive<f32> = 32.0..=128.0;

/// Everything that is remembered between two starts.
#[derive(Clone, PartialEq, Debug)]
pub struct Config {
    /// The usual view, with the order and the sizes below. A folder can have its own:
    /// `core/views.rs`.
    pub view: View,
    /// Remember how each folder is shown. Otherwise all are shown in the same way.
    pub folder_views: bool,
    pub look: Look,
    pub sort: SortKey,
    pub descending: bool,
    pub hidden: bool,
    pub preview: bool,
    pub folder_sizes: bool,
    /// Size of the icons in a list, which sets the height of a row.
    pub list_size: f32,
    pub icon_size: f32,
    pub tile_size: f32,
    /// Its size when it does not fill the screen.
    pub window: (f32, f32),
    /// It filled the screen when it was closed.
    pub maximised: bool,
    /// Which part of the width of the window the sidebar gets.
    pub side: f32,
    pub side_shown: bool,
    /// Size of the whole app, 1 being the usual one.
    pub app_size: f32,
    /// Instead of the accent colour of the theme.
    pub accent: Option<Rgb>,
    /// Folders have the accent colour, whatever icon theme they come from.
    pub tint: bool,
    pub dates: Dates,
    /// The user's own theme: window, lists, text.
    pub colours: [Rgb; 3],
    /// Our own title bar and round corners, or what the desktop puts around
    /// its other windows.
    pub own_frame: bool,
    /// Say what a file is when the pointer rests on it.
    pub tips: bool,
    pub pinned: Vec<PathBuf>,
    pub icons: Icons,
    /// The columns of the list after the name, and how wide they are.
    pub columns: Vec<(SortKey, f32)>,
    /// Parts of the sidebar that are folded away.
    pub closed: BTreeSet<String>,
    /// The tree of folders in the sidebar.
    pub tree: bool,
    /// Show actions made for Nemo too.
    pub nemo_actions: bool,
    /// Open the folders of last time again.
    pub reopen: bool,
    /// Begin in Home instead of the overview, also in a new tab.
    pub home_first: bool,
    /// The icon of the app has the colours of the desktop.
    pub icon_follows: bool,
    /// The kind of archive made last.
    pub archive: Format,
    pub tabs: Vec<PathBuf>,
    /// Lines this version does not know. A newer one may have written them.
    pub other: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            view: View::List,
            folder_views: true,
            look: Look::System,
            sort: SortKey::Name,
            descending: false,
            hidden: false,
            preview: false,
            folder_sizes: false,
            list_size: 18.0,
            icon_size: 96.0,
            tile_size: 48.0,
            window: (1240.0, 800.0),
            maximised: false,
            side: 0.18,
            side_shown: true,
            app_size: 1.0,
            accent: None,
            tint: true,
            dates: Dates::default(),
            colours: [[0x24, 0x27, 0x2e], [0x1b, 0x1d, 0x23], [0xec, 0xee, 0xf2]],
            own_frame: true,
            tips: true,
            pinned: Vec::new(),
            icons: Icons::Desktop,
            columns: [SortKey::Size, SortKey::Kind, SortKey::Modified].map(|k| (k, k.width())).into(),
            closed: BTreeSet::new(),
            tree: false,
            nemo_actions: true,
            reopen: false,
            home_first: false,
            icon_follows: false,
            archive: Format::Zip,
            tabs: Vec::new(),
            other: Vec::new(),
        }
    }
}

fn number(v: &str, or: f32, range: std::ops::RangeInclusive<f32>) -> f32 {
    v.parse::<f32>().ok().filter(|v| v.is_finite()).unwrap_or(or).clamp(*range.start(), *range.end())
}

fn file() -> PathBuf {
    super::places::config_dir().join("platter/settings")
}

impl Config {
    /// The settings of last time, and what was wrong with them.
    pub fn load() -> (Self, Option<String>) {
        Self::load_from(&file())
    }

    fn load_from(file: &Path) -> (Self, Option<String>) {
        let bad = match files::read(file) {
            Ok(text) => {
                let c = Self::parse(&text);
                // Half of it zeros after a crash, or not ours at all.
                let ours = text.lines().filter(|l| l.contains(" = ")).count() > c.other.len();
                if text.trim().is_empty() || (ours && !text.contains('\0')) {
                    return (c, None);
                }
                "The settings file is damaged".to_string()
            }
            Err(e) => format!("The settings could not be read ({e})"),
        };
        let kept = match files::set_aside(file) {
            Ok(p) => format!("It was kept as “{}”.", super::fmt::name(&p)),
            Err(_) => "It will be replaced when a setting is changed.".into(),
        };
        (Self::default(), Some(format!("{bad}, so the usual ones are used. {kept}")))
    }

    /// Read the text of a settings file. What makes no sense is passed over.
    pub fn parse(text: &str) -> Self {
        let mut c = Self::default();
        let mut old_side = None;
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            let yes = v == "true";
            match k.trim() {
                "view" => {
                    c.view = match v {
                        "icons" => View::Icons,
                        "columns" => View::Columns,
                        "compact" => View::Compact,
                        "tiles" => View::Tiles,
                        _ => View::List,
                    }
                }
                "folder_views" => c.folder_views = v != "false",
                "look" => {
                    c.look = match v {
                        "light" => Look::Light,
                        "dark" => Look::Dark,
                        "custom" => Look::Custom,
                        _ => themes::find(v).map_or(Look::System, |t| Look::Named(t.id)),
                    }
                }
                "sort" => c.sort = SortKey::from_id(v).unwrap_or(SortKey::Name),
                "descending" => c.descending = yes,
                "hidden" => c.hidden = yes,
                "preview" => c.preview = yes,
                "folder_sizes" => c.folder_sizes = yes,
                "icon_size" => c.icon_size = number(v, 96.0, ICON_SIZES),
                "tile_size" => c.tile_size = number(v, 48.0, TILE_SIZES),
                "tree" => c.tree = yes,
                "list_size" => c.list_size = number(v, 18.0, LIST_SIZES),
                // Used to be a width in pixels.
                "sidebar" => old_side = v.parse::<f32>().ok().filter(|v| v.is_finite()),
                "side" => c.side = number(v, 0.18, 0.08..=0.5),
                "side_shown" => c.side_shown = v != "false",
                "app_size" => c.app_size = number(v, 1.0, APP_SIZES[0]..=APP_SIZES[APP_SIZES.len() - 1]),
                "accent" => c.accent = themes::from_hex(v),
                "folder_accent" => c.tint = v != "false",
                "dates" => c.dates = Dates::parse(v),
                "colours" => {
                    let all: Vec<Rgb> = v.split_whitespace().filter_map(themes::from_hex).collect();
                    c.colours = all.try_into().unwrap_or(c.colours);
                }
                "own_frame" => c.own_frame = v != "false",
                "tips" => c.tips = v != "false",
                "icons" => {
                    c.icons = match v.split_once(' ') {
                        Some(("theme", n)) => Icons::Theme(n.trim().into()),
                        _ if v == "platter" => Icons::Own,
                        _ => Icons::Desktop,
                    }
                }
                "columns" => {
                    c.columns.clear();
                    for (k, w) in v.split_whitespace().filter_map(|p| p.split_once(':')) {
                        if let Some(k) = SortKey::from_id(k)
                            && k != SortKey::Name
                            && !c.columns.iter().any(|o| o.0 == k)
                        {
                            // Used to be the usual width for dates, and is too
                            // narrow for a clock with AM and PM.
                            let w = if k.is_date() && w == "160" { "" } else { w };
                            c.columns.push((k, number(w, k.width(), 44.0..=900.0)));
                        }
                    }
                }
                "closed" => {
                    c.closed.insert(v.to_string());
                }
                "nemo_actions" => c.nemo_actions = yes,
                "reopen" => c.reopen = yes,
                "maximised" => c.maximised = yes,
                "start" => c.home_first = v == "home",
                "app_icon" => c.icon_follows = v == "desktop",
                "archive" => c.archive = Format::ALL.into_iter().find(|f| f.ending() == v).unwrap_or(Format::Zip),
                "tab" => c.tabs.push(super::trash::decode(v)),
                "window" => {
                    if let Some((w, h)) = v.split_once('x')
                        && let (Ok(w), Ok(h)) = (w.parse::<f32>(), h.parse::<f32>())
                        && w.is_finite()
                        && h.is_finite()
                    {
                        c.window = (w.clamp(SMALLEST.0, 8000.0), h.clamp(SMALLEST.1, 8000.0));
                    }
                }
                "pin" => c.pinned.push(super::trash::decode(v)),
                "" => {}
                _ if c.other.len() < 200 => c.other.push(line.to_string()),
                _ => {}
            }
        }
        if let Some(px) = old_side {
            c.side = (px / c.window.0).clamp(0.12, 0.24);
        }
        c
    }

    /// The text of the settings file.
    pub fn text(&self) -> String {
        let look = match self.look {
            Look::System => "system",
            Look::Light => "light",
            Look::Dark => "dark",
            Look::Named(id) => id,
            Look::Custom => "custom",
        };
        let icons = match &self.icons {
            Icons::Desktop => "desktop".to_string(),
            Icons::Own => "platter".into(),
            Icons::Theme(n) => format!("theme {n}"),
        };
        let columns: Vec<String> = self.columns.iter().map(|(k, w)| format!("{}:{}", k.id(), w.round())).collect();
        let mut s = format!(
            "view = {}\nfolder_views = {}\nlook = {look}\nicons = {icons}\nsort = {}\ndescending = {}\nhidden = {}\npreview = {}\nfolder_sizes = {}\nicon_size = {}\nlist_size = {}\ntile_size = {}\ntree = {}\ncolumns = {}\nwindow = {}x{}\nmaximised = {}\nside = {:.4}\nside_shown = {}\napp_size = {}\ncolours = {}\nown_frame = {}\nfolder_accent = {}\ndates = {}\ntips = {}\nnemo_actions = {}\nreopen = {}\nstart = {}\napp_icon = {}\narchive = {}\n",
            self.view.id(),
            self.folder_views,
            self.sort.id(),
            self.descending,
            self.hidden,
            self.preview,
            self.folder_sizes,
            self.icon_size,
            self.list_size,
            self.tile_size,
            self.tree,
            columns.join(" "),
            self.window.0,
            self.window.1,
            self.maximised,
            self.side,
            self.side_shown,
            self.app_size,
            self.colours.map(themes::to_hex).join(" "),
            self.own_frame,
            self.tint,
            self.dates.text(),
            self.tips,
            self.nemo_actions,
            self.reopen,
            if self.home_first { "home" } else { "overview" },
            if self.icon_follows { "desktop" } else { "platter" },
            self.archive.ending()
        );
        if let Some(a) = self.accent {
            s.push_str(&format!("accent = {}\n", themes::to_hex(a)));
        }
        for k in &self.closed {
            s.push_str(&format!("closed = {}\n", k.replace('\n', " ")));
        }
        for p in &self.tabs {
            s.push_str(&format!("tab = {}\n", super::trash::encode(p)));
        }
        for p in &self.pinned {
            s.push_str(&format!("pin = {}\n", super::trash::encode(p)));
        }
        for l in &self.other {
            s.push_str(l);
            s.push('\n');
        }
        s
    }

    /// Write the file, whole or not at all.
    pub fn save(&self) -> std::io::Result<()> {
        files::write(&file(), self.text().as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let c = Config {
            view: View::Tiles,
            folder_views: false,
            tile_size: 64.0,
            tree: true,
            look: Look::Named("nord"),
            side: 0.25,
            side_shown: false,
            app_size: 1.2,
            maximised: true,
            accent: Some([1, 2, 254]),
            colours: [[9, 8, 7], [0; 3], [255; 3]],
            own_frame: false,
            tint: false,
            dates: Dates { weekday: true, ..Dates::parse("iso 24h") },
            tips: false,
            sort: SortKey::Modified,
            descending: true,
            hidden: true,
            pinned: vec!["/a b/100%=x".into(), "/ü".into()],
            list_size: 48.0,
            icons: Icons::Theme("Mint-Y Blue".into()),
            columns: vec![(SortKey::Owner, 120.0), (SortKey::Size, 90.0)],
            closed: ["pinned".to_string(), "dev WD = Black".into()].into(),
            nemo_actions: false,
            reopen: true,
            home_first: true,
            icon_follows: true,
            archive: Format::TarZst,
            tabs: vec!["/x y".into()],
            other: vec!["from_the_future = 1 2 3".into()],
            ..Default::default()
        };
        assert_eq!(Config::parse(&c.text()), c);
    }

    #[test]
    fn a_damaged_file_is_kept_and_said() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("settings");
        assert_eq!(Config::load_from(&f), (Config::default(), None));
        std::fs::write(&f, "hidden = true\nview = icons").unwrap();
        assert!(Config::load_from(&f).0.hidden);
        // One bad byte does not lose the rest.
        std::fs::write(&f, b"hidden = true\ntab = /a\xff\n").unwrap();
        let (c, bad) = Config::load_from(&f);
        assert!(c.hidden && bad.is_none());
        for (i, b) in [&b"\0\0\0\0\0"[..], b"<html>", b"hidden = true\n\0\0\0", &[0xff; 3000]].into_iter().enumerate() {
            std::fs::write(&f, b).unwrap();
            let (c, bad) = Config::load_from(&f);
            assert_eq!(c, Config::default());
            assert!(bad.unwrap().contains("settings"));
            assert!(!f.exists());
            assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), i + 1);
        }
        // Something else that has the name.
        std::fs::create_dir(&f).unwrap();
        assert!(Config::load_from(&f).1.is_some());
    }

    #[test]
    fn nonsense_falls_back() {
        assert_eq!(
            Config::parse(
                "view = 7\nstart = moon\napp_icon = 3\nwindow = NaNx1\nicon_size = inf\nlist_size = x\nicons = ?\n=\nhello"
            ),
            Config::default()
        );
        assert_eq!(Config::parse("look = pink\naccent = red\ncolours = #000000\napp_size = x"), Config::default());
        // The width of the sidebar from an older version.
        assert_eq!(Config::parse("window = 1000x800\nsidebar = 200").side, 0.2);
        assert_eq!(Config::parse("sidebar = 420\nwindow = 700x800").side, 0.24);
        assert_eq!(
            Config::parse("columns = kind:160 modified:160 created:161").columns,
            [(SortKey::Kind, 160.0), (SortKey::Modified, 178.0), (SortKey::Created, 161.0)]
        );
        assert_eq!(
            Config::parse("columns = size:9e9 what:1 name:50 size:80 owner:x").columns,
            [(SortKey::Size, 900.0), (SortKey::Owner, 96.0)]
        );
    }
}
