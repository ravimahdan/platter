//! How the rest of the desktop looks: its colours and its icons.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::proc;

/// Red, green and blue.
pub type Rgb = [u8; 3];

/// The colours of a GTK theme that a file manager needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// Behind lists.
    pub base: Rgb,
    /// Behind everything else.
    pub window: Rgb,
    pub text: Rgb,
    pub accent: Rgb,
    pub border: Option<Rgb>,
}

/// What was found out about the looks of the desktop.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Desktop {
    pub dark: bool,
    pub palette: Option<Palette>,
    pub theme: String,
    pub icons: String,
    /// Its clock counts to 24. `None` if it does not say.
    pub clock_24h: Option<bool>,
    /// The buttons of a title bar, on its left and on its right.
    pub buttons: (Vec<Button>, Vec<Button>),
}

/// A button of a title bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Minimise,
    Maximise,
    Close,
}

/// `menu:minimize,maximize,close`. Always with a way to close the window.
fn buttons(s: &str) -> (Vec<Button>, Vec<Button>) {
    let side = |s: &str| -> Vec<Button> {
        s.split(',')
            .filter_map(|b| match b.trim() {
                "minimize" => Some(Button::Minimise),
                "maximize" => Some(Button::Maximise),
                "close" => Some(Button::Close),
                _ => None,
            })
            .collect()
    };
    let (l, r) = s.split_once(':').unwrap_or(("", s));
    let (l, mut r) = (side(l), side(r));
    if l.is_empty() && r.is_empty() {
        r = vec![Button::Minimise, Button::Maximise, Button::Close];
    }
    (l, r)
}

impl Button {
    /// As the desktops call it.
    fn id(self) -> &'static str {
        match self {
            Self::Minimise => "minimize",
            Self::Maximise => "maximize",
            Self::Close => "close",
        }
    }
}

impl Desktop {
    /// In lines, for a window that cannot ask by itself.
    pub fn text(&self) -> String {
        let side = |v: &[Button]| v.iter().map(|b| b.id()).collect::<Vec<_>>().join(",");
        let line = |s: &str| s.replace(char::is_control, " ");
        let mut s = format!(
            "desktop_dark = {}\ndesktop_theme = {}\ndesktop_icons = {}\ndesktop_buttons = {}:{}\n",
            self.dark,
            line(&self.theme),
            line(&self.icons),
            side(&self.buttons.0),
            side(&self.buttons.1)
        );
        if let Some(p) = &self.palette {
            let all = [Some(p.base), Some(p.window), Some(p.text), Some(p.accent), p.border];
            let all: Vec<String> = all.into_iter().flatten().map(super::themes::to_hex).collect();
            s.push_str(&format!("desktop_palette = {}\n", all.join(" ")));
        }
        if let Some(h) = self.clock_24h {
            s.push_str(&format!("desktop_24h = {h}\n"));
        }
        s
    }

    /// Read these lines. What makes no sense is passed over.
    pub fn parse(text: &str) -> Self {
        let mut d = Self { buttons: buttons(""), ..Default::default() };
        for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
            let v = v.trim();
            match k.trim() {
                "desktop_dark" => d.dark = v == "true",
                "desktop_theme" => d.theme = v.into(),
                "desktop_icons" => d.icons = v.into(),
                "desktop_buttons" => d.buttons = buttons(v),
                "desktop_24h" => d.clock_24h = clock_24h(Some(v)),
                "desktop_palette" => {
                    let all: Vec<Rgb> = v.split_whitespace().filter_map(super::themes::from_hex).collect();
                    if let [base, window, text, accent, ref rest @ ..] = all[..] {
                        d.palette = Some(Palette { base, window, text, accent, border: rest.first().copied() });
                    }
                }
                _ => {}
            }
        }
        d
    }
}

fn setting(schema: &str, key: &str) -> Option<String> {
    let o = proc::run(Command::new("gsettings").args(["get", schema, key]), proc::SHORT).ok()?;
    let s = o.text().trim().trim_matches('\'').to_string();
    (o.ok() && !s.is_empty()).then_some(s)
}

/// May files that are opened be noted? Can be turned off in the privacy settings of
/// the desktop. Starts programs, so not for the main thread.
pub fn remembers_files() -> bool {
    ["org.cinnamon.desktop.privacy", "org.gnome.desktop.privacy"]
        .iter()
        .all(|s| setting(s, "remember-recent-files").as_deref() != Some("false"))
}

/// Ask the desktop. Starts programs, so not for the main thread.
pub fn read() -> Desktop {
    let session = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase();
    let schema = if session.contains("cinnamon") {
        "org.cinnamon.desktop.interface"
    } else if session.contains("mate") {
        "org.mate.interface"
    } else {
        "org.gnome.desktop.interface"
    };
    let wm = if session.contains("cinnamon") {
        "org.cinnamon.desktop.wm.preferences"
    } else if session.contains("mate") {
        "org.mate.Marco.general"
    } else {
        "org.gnome.desktop.wm.preferences"
    };
    // Each question starts a program, so ask them all at once.
    let clock = if session.contains("cinnamon") { "clock-use-24h" } else { "clock-format" };
    let [theme, icons, layout, portal, gnome, clock] = std::thread::scope(|s| {
        [
            (schema, "gtk-theme"),
            (schema, "icon-theme"),
            (wm, "button-layout"),
            ("org.x.apps.portal", "color-scheme"),
            ("org.gnome.desktop.interface", "color-scheme"),
            (schema, clock),
        ]
        .map(|(a, b)| s.spawn(move || setting(a, b)))
        .map(|h| h.join().ok().flatten())
    });
    let (theme, icons) = (theme.unwrap_or_default(), icons.unwrap_or_default());
    let scheme = portal.filter(|s| s != "default").or(gnome).unwrap_or_default();
    let wants_dark = scheme.contains("dark") || (!scheme.contains("light") && theme.to_lowercase().contains("dark"));
    let palette = palette(&theme, wants_dark);
    // What the theme looks like counts for more than what it is called.
    let dark = palette.map_or(wants_dark, |p| light(p.base) < light(p.text));
    Desktop {
        dark,
        palette,
        theme,
        icons,
        clock_24h: clock_24h(clock.as_deref()),
        buttons: buttons(&layout.unwrap_or_default()),
    }
}

fn clock_24h(s: Option<&str>) -> Option<bool> {
    match s? {
        "true" | "24h" => Some(true),
        "false" | "12h" => Some(false),
        _ => None,
    }
}

/// How light a colour looks, from 0 to 1.
pub fn light(c: Rgb) -> f32 {
    let l = |v: u8| (v as f32 / 255.0).powf(2.2);
    0.2126 * l(c[0]) + 0.7152 * l(c[1]) + 0.0722 * l(c[2])
}

/// `share/icons` and `share/themes` folders, the user's own first.
pub fn data_folders(kind: &str) -> Vec<PathBuf> {
    let home = super::places::home();
    let mut v = vec![home.join(format!(".{kind}")), super::places::data_dir().join(kind)];
    v.extend(super::places::system_data_dirs().into_iter().map(|d| d.join(kind)));
    let mut seen = std::collections::HashSet::new();
    v.retain(|p| seen.insert(p.clone()));
    v
}

fn palette(theme: &str, dark: bool) -> Option<Palette> {
    if theme.is_empty() || theme.contains('/') {
        return None;
    }
    let dir = data_folders("themes")
        .into_iter()
        .map(|d| d.join(theme).join("gtk-3.0"))
        .find(|d| d.join("gtk.css").exists())?;
    let alt = dir.join("gtk-dark.css");
    let css = if dark && alt.exists() { alt } else { dir.join("gtk.css") };
    let mut names = HashMap::new();
    collect(&css, &mut names, 0);
    from_names(&names)
}

/// `@define-color name value;`, also from the files this one imports.
fn collect(css: &Path, names: &mut HashMap<String, String>, depth: u8) {
    let Ok(text) = std::fs::read_to_string(css) else { return };
    for part in text.split("@import").skip(1) {
        let file = part
            .split(';')
            .next()
            .unwrap_or("")
            .split(['"', '\'', '(', ')'])
            .map(str::trim)
            .find(|s| s.ends_with(".css"));
        if let Some(f) = file
            && depth < 3
            && !f.contains("://")
        {
            collect(&css.with_file_name(f), names, depth + 1);
        }
    }
    for part in text.split("@define-color").skip(1) {
        if let Some((name, value)) = part.split(';').next().and_then(|d| d.trim().split_once(char::is_whitespace)) {
            names.insert(name.to_string(), value.trim().to_string());
        }
    }
}

fn from_names(names: &HashMap<String, String>) -> Option<Palette> {
    let any = |list: &[&str]| list.iter().find_map(|n| colour(&format!("@{n}"), names, 0));
    let base = any(&["theme_base_color", "view_bg_color", "base_color", "content_view_bg"])?;
    let text = any(&["theme_text_color", "view_fg_color", "text_color", "theme_fg_color", "fg_color"])?;
    // A theme that cannot be read would leave an app that cannot be read.
    let (a, b) = (light(base).max(light(text)), light(base).min(light(text)));
    if (a + 0.05) / (b + 0.05) < 4.0 {
        return None;
    }
    Some(Palette {
        base,
        window: any(&["theme_bg_color", "window_bg_color", "bg_color"]).unwrap_or(base),
        text,
        accent: any(&["theme_selected_bg_color", "accent_bg_color", "selected_bg_color", "accent_color"])?,
        border: any(&["borders", "border_color"]),
    })
}

/// Something between two colours: `k` is the share of the second one.
pub fn mix(a: Rgb, b: Rgb, k: f32) -> Rgb {
    std::array::from_fn(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * k).round().clamp(0.0, 255.0) as u8)
}

fn colour(s: &str, names: &HashMap<String, String>, depth: u8) -> Option<Rgb> {
    if depth > 12 {
        return None;
    }
    let s = s.trim();
    if let Some(n) = s.strip_prefix('@') {
        return colour(names.get(n)?, names, depth + 1);
    }
    if let Some(h) = s.strip_prefix('#') {
        let v = u32::from_str_radix(h.get(..6.min(h.len()))?, 16).ok()?;
        return match h.len() {
            6 | 8 => Some([(v >> 16) as u8, (v >> 8) as u8, v as u8]),
            3 => Some([(v >> 8 & 15) as u8 * 17, (v >> 4 & 15) as u8 * 17, (v & 15) as u8 * 17]),
            _ => None,
        };
    }
    if let Some((f, rest)) = s.split_once('(') {
        let inner = rest.strip_suffix(')')?;
        // Split at commas that are not inside another function.
        let mut args = vec![String::new()];
        let mut deep = 0;
        for c in inner.chars() {
            match c {
                '(' => deep += 1,
                ')' => deep -= 1,
                ',' if deep == 0 => {
                    args.push(String::new());
                    continue;
                }
                _ => {}
            }
            args.last_mut()?.push(c);
        }
        let num = |i: usize| args.get(i)?.trim().parse::<f32>().ok();
        let col = |i: usize| colour(args.get(i)?, names, depth + 1);
        return match f.trim() {
            "rgb" | "rgba" => Some([num(0)? as u8, num(1)? as u8, num(2)? as u8]),
            "alpha" => col(0),
            "mix" => Some(mix(col(0)?, col(1)?, num(2)?)),
            "shade" => {
                let k = num(1)?;
                Some(if k <= 1.0 { mix([0; 3], col(0)?, k) } else { mix(col(0)?, [255; 3], (k - 1.0).min(1.0)) })
            }
            "lighter" => Some(mix(col(0)?, [255; 3], 0.3)),
            "darker" => Some(mix(col(0)?, [0; 3], 0.3)),
            _ => None,
        };
    }
    match s {
        "white" => Some([255; 3]),
        "black" => Some([0; 3]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_colours_of_a_theme() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("colors.css"),
            "@define-color theme_base_color #0d1117;\n@define-color blue rgb(31, 111, 235);",
        )
        .unwrap();
        std::fs::write(
            d.path().join("gtk.css"),
            "@import url(\"colors.css\");\n@import url(\"resource:///org/x/y.css\");\n@define-color theme_text_color white;\n@define-color theme_selected_bg_color @blue;\n@define-color borders mix(@theme_base_color, alpha(#fff, 0.2), 0.5);\n* { color: red; }",
        )
        .unwrap();
        let mut n = HashMap::new();
        collect(&d.path().join("gtk.css"), &mut n, 0);
        let p = from_names(&n).unwrap();
        assert_eq!((p.base, p.window, p.text, p.accent), ([13, 17, 23], [13, 17, 23], [255; 3], [31, 111, 235]));
        assert_eq!(p.border, Some([134, 136, 139]));
    }

    #[test]
    fn clocks() {
        assert_eq!(
            [Some("true"), Some("12h"), Some("locale"), None].map(clock_24h),
            [Some(true), Some(false), None, None]
        );
    }

    #[test]
    fn buttons_of_the_title_bar() {
        use Button::*;
        assert_eq!(buttons(":minimize,maximize,close"), (vec![], vec![Minimise, Maximise, Close]));
        assert_eq!(buttons("close,minimize:menu"), (vec![Close, Minimise], vec![]));
        assert_eq!(buttons(""), (vec![], vec![Minimise, Maximise, Close]));
    }

    #[test]
    fn refuses_themes_that_cannot_be_read() {
        let n = |a: &str, b: &str| {
            HashMap::from([
                ("theme_base_color".to_string(), a.to_string()),
                ("theme_text_color".into(), b.into()),
                ("theme_selected_bg_color".into(), "#00f".into()),
            ])
        };
        assert!(from_names(&n("#222", "#333")).is_none());
        assert!(from_names(&n("#222", "#eee")).is_some());
        // A colour defined by itself must not go round for ever.
        assert!(from_names(&n("@theme_base_color", "#eee")).is_none());
        assert!(from_names(&HashMap::new()).is_none());
    }
}
