//! Opening files, and finding which installed programs can open them.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc::Receiver;

use super::proc;

/// Start a program that hands a file on to another, and look for a moment
/// whether it says that it could not.
fn hand_on(c: &mut Command) -> Result<(), io::Error> {
    match proc::begin(c, proc::SHORT)? {
        Some(s) if !s.success() => Err(io::Error::other(match s.code() {
            // What `xdg-open` promises to answer.
            Some(2) => "It is not there any more.",
            Some(3) => "No program was found that can open it. Choose one with “Open with”.",
            _ => "No program could open it. Choose another one with “Open with”.",
        })),
        _ => Ok(()),
    }
}

/// Open a file in the program the desktop uses for it. Waits a moment for the
/// answer, so not for the main thread.
pub fn open(path: &Path) -> Result<(), String> {
    if let Err(e) = std::fs::metadata(path) {
        return Err(if path.is_symlink() {
            "The link points to something that is not there.".into()
        } else {
            super::ops::why(&e)
        });
    }
    let here = path.parent().unwrap_or(Path::new("/"));
    for (program, args) in [("xdg-open", &[][..]), ("gio", &["open"])] {
        match hand_on(Command::new(program).args(args).arg(path).current_dir(here)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            r => return r.map_err(|e| e.to_string()),
        }
    }
    // A program can still be listed after it has been removed, so try the next.
    if apps_for(path).iter().any(|a| open_with(a, &[path.into()]).is_ok()) {
        return Ok(());
    }
    Err("Install “xdg-utils”, or choose a program with “Open with”.".into())
}

/// Opens an address such as `sftp://…` in whatever the desktop uses for it.
pub fn open_uri(uri: &str) -> Result<(), String> {
    for (program, args) in [("xdg-open", &[][..]), ("gio", &["open"])] {
        match hand_on(Command::new(program).args(args).arg(uri)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            r => return r.map_err(|e| e.to_string()),
        }
    }
    Err("Install “xdg-utils” to open addresses.".into())
}

/// The program file to start for another window.
fn this_app() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(outer(&exe, std::env::var_os("APPIMAGE"), std::env::var_os("APPDIR")).unwrap_or(exe))
}

/// An AppImage runs from a folder that goes away with the window and that
/// other users, root included, may not read: the AppImage itself has to be
/// started. The variables may also come from another AppImage that started
/// Platter, so they only count if the program lies in that folder.
fn outer(exe: &Path, image: Option<OsString>, dir: Option<OsString>) -> Option<PathBuf> {
    let (image, dir) = (PathBuf::from(image?), PathBuf::from(dir?));
    (image.is_absolute() && dir.is_absolute() && dir != Path::new("/") && exe.starts_with(dir)).then_some(image)
}

/// Start this app once more.
pub fn another_window(dir: Option<&Path>) -> io::Result<()> {
    proc::detach(Command::new(this_app()?).arg("--new-window").args(dir))
}

/// A terminal: its name, what comes before a command, and how it is told
/// where to start if it does not simply start where it is called.
type Terminal = (&'static str, &'static [&'static str], Option<&'static str>);

const TERMINALS: [Terminal; 20] = [
    ("xdg-terminal-exec", &[], None),
    ("x-terminal-emulator", &["-e"], None),
    ("gnome-terminal", &["--"], None),
    ("ptyxis", &["--"], Some("--working-directory=")),
    ("kgx", &["--"], Some("--working-directory=")),
    ("konsole", &["-e"], None),
    ("xfce4-terminal", &["-x"], None),
    ("mate-terminal", &["-x"], None),
    ("qterminal", &["-e"], None),
    ("lxterminal", &["-e"], None),
    ("cosmic-term", &["--"], None),
    ("tilix", &["-e"], None),
    ("terminator", &["-x"], None),
    ("kitty", &["--"], None),
    ("alacritty", &["-e"], None),
    ("foot", &["--"], None),
    ("wezterm", &["start", "--"], None),
    ("ghostty", &["-e"], None),
    ("urxvt", &["-e"], None),
    ("xterm", &["-e"], None),
];

/// The terminals to try, the likeliest first: the one in `$TERMINAL`, the one
/// the system leads to, and the one that belongs to the desktop.
fn terminals(wish: Option<&str>, desktop: &str) -> Vec<Terminal> {
    let own = match desktop.to_ascii_lowercase() {
        d if d.contains("kde") => "konsole",
        d if d.contains("xfce") => "xfce4-terminal",
        d if d.contains("mate") => "mate-terminal",
        d if d.contains("lxqt") => "qterminal",
        d if d.contains("cosmic") => "cosmic-term",
        _ => "",
    };
    let wish = wish.and_then(|w| Path::new(w).file_name()?.to_str()).unwrap_or_default();
    let mut v = TERMINALS.to_vec();
    v.sort_by_key(|t| match t.0 {
        n if n == wish => 0,
        "xdg-terminal-exec" | "x-terminal-emulator" => 1,
        n if n == own => 2,
        _ => 3,
    });
    v
}

/// Open a terminal in this folder, running this command if there is one.
fn any_terminal(dir: &Path, run: &[&OsStr]) -> io::Result<()> {
    let (wish, desktop) = (std::env::var("TERMINAL").ok(), std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default());
    for (program, before, at) in terminals(wish.as_deref(), &desktop) {
        let mut c = Command::new(program);
        c.current_dir(dir);
        if let Some(at) = at {
            let mut a = OsString::from(at);
            a.push(dir);
            c.arg(a);
        }
        if !run.is_empty() {
            // On Debian and Mint this name often leads to a wrapper of GNOME's.
            let wrapper = program == "x-terminal-emulator"
                && std::fs::canonicalize("/usr/bin/x-terminal-emulator")
                    .is_ok_and(|p| p.to_string_lossy().contains("gnome-terminal"));
            c.args(if wrapper { &["-x"] } else { before }).args(run);
        }
        match proc::detach(&mut c) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            r => return r,
        }
    }
    Err(io::Error::other("No terminal program was found."))
}

/// Open a terminal in this folder.
pub fn terminal(dir: &Path) -> io::Result<()> {
    any_terminal(dir, &[])
}

/// Show a command running in a terminal, which stays open at the end.
pub fn in_terminal(c: &Command, dir: &Path) -> io::Result<()> {
    let hold = "\"$@\"; printf '\\n[Finished. Press Enter to close.]'; read -r _";
    let mut run: Vec<&OsStr> = ["sh", "-c", hold, "sh"].map(OsStr::new).into();
    run.push(c.get_program());
    run.extend(c.get_args());
    any_terminal(dir, &run)
}

/// An installed program.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub id: String,
    pub name: String,
    /// Name of its icon, or the path of a picture.
    pub icon: String,
}

fn data_dirs() -> Vec<PathBuf> {
    let mut v = vec![super::places::data_dir()];
    v.extend(super::places::system_data_dirs());
    v
}

/// Extension to MIME type, from the shared database.
fn mime_types() -> &'static HashMap<String, String> {
    static M: OnceLock<HashMap<String, String>> = OnceLock::new();
    M.get_or_init(|| {
        let mut m: HashMap<String, (u32, String)> = HashMap::new();
        for d in data_dirs() {
            let Ok(text) = std::fs::read_to_string(d.join("mime/globs2")) else { continue };
            for l in text.lines() {
                // "50:image/png:*.png"
                let mut p = l.splitn(4, ':');
                let (Some(w), Some(ty), Some(glob)) = (p.next(), p.next(), p.next()) else { continue };
                let (Ok(w), Some(ext)) = (w.parse::<u32>(), glob.strip_prefix("*.")) else { continue };
                let slot = m.entry(ext.to_lowercase()).or_insert((0, String::new()));
                if w > slot.0 {
                    *slot = (w, ty.to_string());
                }
            }
        }
        m.into_iter().map(|(k, v)| (k, v.1)).collect()
    })
}

/// The MIME type, going by the name alone.
pub fn mime(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    let mut rest = name.as_str();
    // Longest ending first, so "a.tar.gz" is found as "tar.gz".
    while let Some((_, ext)) = rest.split_once('.') {
        if let Some(m) = mime_types().get(ext) {
            return Some(m.clone());
        }
        rest = ext;
    }
    None
}

fn describe(id: &str, text: &str) -> Option<App> {
    let all = super::icontheme::sections(text);
    let k = &all.iter().find(|s| s.0 == "Desktop Entry")?.1;
    let is = |key: &str| k.get(key).is_some_and(|v| v == "true");
    if is("NoDisplay") || is("Hidden") || k.get("Type").is_some_and(|t| t != "Application") {
        return None;
    }
    Some(App { id: id.into(), name: k.get("Name")?.clone(), icon: k.get("Icon").cloned().unwrap_or_default() })
}

fn app(id: &str) -> Option<App> {
    let text = data_dirs().iter().find_map(|d| std::fs::read_to_string(d.join("applications").join(id)).ok())?;
    describe(id, &text)
}

/// Every program in the applications menu, by name.
pub fn all() -> Vec<App> {
    let mut out: HashMap<String, Option<App>> = HashMap::new();
    for d in data_dirs() {
        let dir = d.join("applications");
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let id = e.file_name().to_string_lossy().into_owned();
            // The first folder wins, also when it hides a program.
            if id.ends_with(".desktop") && !out.contains_key(&id) {
                let found = std::fs::read_to_string(e.path()).ok().and_then(|t| describe(&id, &t));
                out.insert(id, found);
            }
        }
    }
    let mut v: Vec<App> = out.into_values().flatten().collect();
    v.sort_by(|a, b| super::listing::natural(&a.name, &b.name).then_with(|| a.id.cmp(&b.id)));
    v.dedup_by(|a, b| a.name == b.name);
    v
}

/// Whether the desktop has a question of its own for the password of this very
/// program. The packages for the system bring it (`packaging/linux/platter.policy.in`),
/// and it counts for one path only: a Platter from another place, beside an
/// installed one, must not rely on it.
fn has_question(exe: &Path, actions: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(actions.join(format!("{}.policy", crate::APP_ID))) else { return false };
    let says = |k: &str, v: &str| text.contains(&format!("\"org.freedesktop.policykit.exec.{k}\">{v}</annotate>"));
    exe.to_str().is_some_and(|exe| says("path", exe)) && says("allow_gui", "true")
}

/// The command line that starts `exe` with full rights. `question` is what
/// `has_question` says, and `var` reads the environment.
fn with_full_rights(exe: &Path, question: bool, var: impl Fn(&str) -> Option<OsString>) -> Command {
    let set = |k: &str| var(k).filter(|v| !v.is_empty());
    // Where the X server expects a key, and nobody says where it is.
    let key = super::places::home().join(".Xauthority");
    let key = (var("XAUTHORITY").is_none() && key.exists()).then(|| key.into_os_string());
    let mut c = Command::new("pkexec");
    // With a question of our own, pkexec hands on DISPLAY and XAUTHORITY by
    // itself. Only some versions do so with WAYLAND_DISPLAY (that of Linux Mint
    // does). With the others the window comes by way of X11, also on Wayland, so
    // without DISPLAY there would be none.
    if question && set("DISPLAY").is_some() {
        if let Some(key) = key {
            c.env("XAUTHORITY", key); // Old versions do not look for it.
        }
        c.arg(exe);
        return c;
    }
    // Otherwise it clears the environment, and the program could not find the
    // screen. This way the question shows the whole command line.
    c.arg("env");
    for (k, v) in [
        ("DISPLAY", set("DISPLAY")),
        ("WAYLAND_DISPLAY", set("WAYLAND_DISPLAY")),
        ("XAUTHORITY", set("XAUTHORITY").or(key)),
    ] {
        if let Some(v) = v {
            let mut a = OsString::from(format!("{k}="));
            a.push(v);
            c.arg(a);
        }
    }
    c.arg(exe);
    c
}

/// Opens this app again with full rights, after the desktop has asked for the
/// password. Waits until that window is closed. It is told of all `looks` that come
/// meanwhile (`looks.rs`); `dark` is for the case that it does not hear them.
pub fn open_as_root(dir: &Path, dark: bool, looks: Receiver<String>) -> Result<(), String> {
    let exe = this_app().map_err(|e| e.to_string())?;
    if !exe.exists() {
        return Err("Platter was updated while it was open. Start it again first.".into());
    }
    let question = has_question(&exe, Path::new("/usr/share/polkit-1/actions"));
    let mut c = with_full_rights(&exe, question, |k| std::env::var_os(k));
    c.arg("--same-look").arg(if dark { "--dark" } else { "--light" }).arg(dir);
    let child = c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    let ended = child.and_then(|mut c| {
        if let Some(to) = c.stdin.take() {
            // It stays until there is something to tell and nobody to hear it.
            let _ = std::thread::Builder::new().name("looks".into()).spawn(move || super::looks::tell(to, &looks));
        }
        c.wait()
    });
    match ended {
        Ok(s) if s.success() || s.code() == Some(126) => Ok(()), // 126: the question was closed.
        Ok(s) if s.code() == Some(127) => Err("The password was not accepted.".into()),
        Ok(s) => Err(format!("It ended with {s}.")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err("“pkexec” is not installed.".into()),
        Err(e) => Err(e.to_string()),
    }
}

/// Programs that say they can open this kind of file.
pub fn apps_for(path: &Path) -> Vec<App> {
    let mime = if path.is_dir() { "inode/directory".into() } else { mime(path).unwrap_or_else(|| "text/plain".into()) };
    let mut out: Vec<App> = Vec::new();
    for d in data_dirs() {
        let Ok(text) = std::fs::read_to_string(d.join("applications/mimeinfo.cache")) else { continue };
        let Some(ids) = text.lines().find_map(|l| l.strip_prefix(&mime)?.strip_prefix('=')) else { continue };
        for id in ids.split(';').filter(|s| !s.is_empty()) {
            if !out.iter().any(|a: &App| a.id == id)
                && let Some(found) = app(id)
                && !out.iter().any(|a| a.name == found.name)
            {
                out.push(found);
            }
        }
    }
    let first: Vec<String> = default_app(&mime).into_iter().chain(chosen(&mime)).collect();
    let sorts: HashMap<String, String> = out.iter().map(|a| (a.id.clone(), categories(&a.id))).collect();
    out.sort_by_key(|a| likely(&mime, &a.id, &sorts[&a.id], &first));
    out.truncate(MANY);
    out
}

/// How many programs "Open with" shows. All others are behind "Other app".
const MANY: usize = 6;

/// What the user has chosen for this type before, here or in another program.
fn chosen(mime: &str) -> Vec<String> {
    let text = std::fs::read_to_string(super::places::shared_config_dir().join("mimeapps.list")).unwrap_or_default();
    super::icontheme::sections(&text)
        .iter()
        .filter(|s| s.0 == "Added Associations")
        .filter_map(|s| s.1.get(mime))
        .flat_map(|v| v.split(';').filter(|i| !i.is_empty()).map(str::to_string))
        .collect()
}

/// What kind of program it says it is.
fn categories(id: &str) -> String {
    data_dirs()
        .iter()
        .find_map(|d| std::fs::read_to_string(d.join("applications").join(id)).ok())
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("Categories=").map(str::to_string)))
        .unwrap_or_default()
}

/// The smaller, the more likely it is wanted: first the usual program and those
/// chosen before, then those made for such files, and browsers, which say that
/// they can open nearly everything, at the end.
fn likely(mime: &str, id: &str, categories: &str, first: &[String]) -> usize {
    if let Some(i) = first.iter().position(|f| f == id) {
        return i;
    }
    let is = |c: &str| categories.split(';').any(|x| x == c);
    let page = matches!(mime, "text/html" | "application/xhtml+xml");
    let made_for = match mime.split('/').next().unwrap_or_default() {
        _ if page => is("WebBrowser"),
        "image" => is("Graphics"),
        "video" | "audio" => is("AudioVideo") || is("Audio") || is("Video"),
        "text" => is("TextEditor") || is("Development"),
        "inode" => is("FileManager"),
        _ => is("Office") || is("Viewer") || is("Archiving"),
    };
    first.len()
        + if made_for {
            0
        } else if is("WebBrowser") {
            2
        } else {
            1
        }
}

/// Show a message of the desktop, if it can.
pub fn notify(head: &str, body: &str) {
    // Some desktops read tags in the text.
    let body = body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let mut c = Command::new("notify-send");
    let _ = proc::run(c.args(["--app-name=Platter", "--icon=platter", "--", head, &body]), proc::SHORT);
}

/// The program that opens this type when nothing else is said.
pub fn default_app(mime: &str) -> Option<String> {
    let o = proc::run(Command::new("xdg-mime").args(["query", "default", mime]), proc::SHORT).ok()?;
    Some(o.text().trim().to_string()).filter(|s| !s.is_empty())
}

/// From now on, open this kind of file in this program.
pub fn set_default(mime: &str, app: &App) -> Result<(), String> {
    for (program, args) in [("gio", ["mime", mime, &app.id]), ("xdg-mime", ["default", &app.id, mime])] {
        match proc::run(Command::new(program).args(args), proc::SHORT) {
            Ok(o) if o.ok() => return Ok(()),
            Ok(o) => return Err(o.why()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("Install “xdg-utils” to change this.".into())
}

/// Ask for a picture with the desktop's own window. `None` if it was closed.
pub fn pick_picture(near: &Path) -> Result<Option<PathBuf>, String> {
    let start = super::places::user_dir("XDG_PICTURES_DIR", "Pictures")
        .filter(|d| d.is_dir())
        .unwrap_or_else(|| near.parent().unwrap_or(near).into());
    pick("a picture", start, Some(("Pictures", "*.png *.svg *.jpg *.jpeg *.webp *.gif *.bmp *.ico")))
}

/// The same for any file, called `what`, beginning in this folder.
pub fn pick_file(what: &str, start: PathBuf) -> Result<Option<PathBuf>, String> {
    pick(what, start, None)
}

fn pick(what: &str, start: PathBuf, only: Option<(&str, &str)>) -> Result<Option<PathBuf>, String> {
    use std::os::unix::ffi::OsStringExt;
    let mut dir = start.into_os_string();
    dir.push("/");
    let ask = |c: &mut Command| c.stdin(Stdio::null()).stderr(Stdio::null()).output().ok();
    let title = format!("--title=Choose {what}");
    let o = ask(Command::new("zenity")
        .args(["--file-selection", &title])
        .args(only.map(|(name, ends)| format!("--file-filter={name} | {ends}")))
        .arg("--filename")
        .arg(&dir))
    .or_else(|| {
        ask(Command::new("kdialog").arg(&title).arg("--getopenfilename").arg(&dir).args(only.map(|(_, ends)| ends)))
    })
    .ok_or_else(|| format!("Install “zenity” to choose {what}."))?;
    let mut b = o.stdout;
    while b.last() == Some(&b'\n') {
        b.pop();
    }
    Ok((o.status.success() && !b.is_empty()).then(|| PathBuf::from(std::ffi::OsString::from_vec(b))))
}

/// Open files in this program. Waits a moment for the answer.
pub fn open_with(app: &App, paths: &[PathBuf]) -> Result<(), String> {
    let mut c = Command::new("gtk-launch");
    match hand_on(c.arg(&app.id).args(paths)) {
        Ok(()) => return Ok(()),
        Err(e) => log::info!("gtk-launch did not start a program: {}", e.kind()),
    }
    // Not every desktop comes with it, so read the file of the program here.
    let (file, text) = data_dirs()
        .iter()
        .map(|d| d.join("applications").join(&app.id))
        .find_map(|f| Some((std::fs::read_to_string(&f).ok()?, f)))
        .map(|(t, f)| (f, t))
        .ok_or("It is not installed any more.")?;
    let all = super::icontheme::sections(&text);
    let keys = &all.iter().find(|s| s.0 == "Desktop Entry").ok_or("Its description cannot be read.")?.1;
    let commands =
        keys.get("Exec").and_then(|l| commands(l, app, &file, paths)).ok_or("Its description cannot be read.")?;
    let here = keys.get("Path").map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(super::places::home);
    for words in commands {
        let mut c = Command::new(&words[0]);
        c.args(&words[1..]).current_dir(&here);
        let r = if keys.get("Terminal").is_some_and(|t| t == "true") {
            in_terminal(&c, &here)
        } else {
            proc::detach(&mut c)
        };
        r.map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound { "It is not installed any more.".into() } else { e.to_string() }
        })?;
    }
    Ok(())
}

/// What the `Exec` line of a program becomes for these files: one command, or
/// one for each file if it takes only one at a time.
fn commands(line: &str, app: &App, file: &Path, paths: &[PathBuf]) -> Option<Vec<Vec<OsString>>> {
    let mut words = super::actions::split(line)?;
    // Or the file itself would be started.
    if words.first().is_none_or(|w| w.is_empty() || w.starts_with('%')) {
        return None;
    }
    let has = |w: &[String], codes: &[&str]| w.iter().any(|w| codes.iter().any(|c| w.contains(c)));
    if !has(&words, &["%f", "%F", "%u", "%U"]) {
        words.push("%F".into());
    }
    let sets: Vec<&[PathBuf]> =
        if has(&words, &["%F", "%U"]) || paths.is_empty() { vec![paths] } else { paths.chunks(1).collect() };
    let mut out = Vec::new();
    for set in sets {
        let mut c: Vec<OsString> = Vec::new();
        for w in &words {
            match w.as_str() {
                "%F" => c.extend(set.iter().map(|p| p.clone().into_os_string())),
                "%U" => c.extend(set.iter().map(|p| super::thumbs::uri(p).into())),
                "%i" if app.icon.is_empty() => {}
                "%i" => c.extend(["--icon".into(), app.icon.clone().into()]),
                "%f" | "%u" if set.is_empty() => {}
                _ => {
                    let (mut o, mut it) = (OsString::new(), w.chars());
                    while let Some(ch) = it.next() {
                        if ch != '%' {
                            o.push(ch.encode_utf8(&mut [0; 4]));
                            continue;
                        }
                        match it.next() {
                            Some('%') => o.push("%"),
                            Some('f' | 'F') => o.push(set.first().map_or(OsStr::new(""), |p| p.as_os_str())),
                            Some('u' | 'U') => o.push(set.first().map(|p| super::thumbs::uri(p)).unwrap_or_default()),
                            Some('c') => o.push(&app.name),
                            Some('k') => o.push(file),
                            // The rest is no longer used.
                            _ => {}
                        }
                    }
                    c.push(o);
                }
            }
        }
        if c.first().is_none_or(|p| p.is_empty()) {
            return None;
        }
        out.push(c);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_likely_programs_come_first() {
        let first = ["chosen.desktop".to_string()];
        let of = |mime: &str, id: &str, c: &str| likely(mime, id, c, &first);
        let browser = "Network;WebBrowser;";
        assert_eq!(of("image/png", "chosen.desktop", browser), 0);
        let mut v = [("browser", browser), ("pdf", "Office;Viewer;"), ("pictures", "GNOME;Graphics;")];
        v.sort_by_key(|(id, c)| of("image/png", id, c));
        assert_eq!(v.map(|x| x.0), ["pictures", "pdf", "browser"]);
        assert!(of("text/html", "a", browser) < of("text/html", "b", "TextEditor;"));
        assert!(of("application/pdf", "a", "Office;") < of("application/pdf", "b", browser));
    }

    #[test]
    fn a_new_window_starts_the_appimage() {
        let o = |exe: &str, image: &str, dir: &str| outer(Path::new(exe), Some(image.into()), Some(dir.into()));
        let run = "/tmp/.mount_PlatteXY/usr/bin/platter";
        assert_eq!(o(run, "/home/a/Platter.AppImage", "/tmp/.mount_PlatteXY"), Some("/home/a/Platter.AppImage".into()));
        // Started by a program that is itself an AppImage.
        assert_eq!(o("/usr/bin/platter", "/home/a/Editor.AppImage", "/tmp/.mount_EditorXY"), None);
        assert_eq!(o(run, "Platter.AppImage", "/tmp/.mount_PlatteXY"), None);
        assert_eq!(o(run, "/home/a/Platter.AppImage", "/"), None);
        assert_eq!(o(run, "/home/a/Platter.AppImage", ""), None);
        assert_eq!(outer(Path::new(run), None, None), None);
    }

    /// The question for the password is only relied on if it is really there, and
    /// is about this program.
    #[test]
    fn the_question_for_root_belongs_to_one_program() {
        let policy = include_str!("../../packaging/linux/platter.policy.in").replace("@ID@", crate::APP_ID);
        let d = tempfile::tempdir().unwrap();
        let has = |exe: &str| has_question(Path::new(exe), d.path());
        assert!(!has("/usr/bin/platter"), "nothing is installed");
        let f = d.path().join(format!("{}.policy", crate::APP_ID));
        std::fs::write(&f, &policy).unwrap();
        assert!(has("/usr/bin/platter"));
        for other in ["/home/a/.local/bin/platter", "/home/a/Platter.AppImage", "/app/bin/platter", "/usr/bin", ""] {
            assert!(!has(other), "{other}");
        }
        // Without this, pkexec would start it without a screen.
        std::fs::write(&f, policy.replace("allow_gui\">true", "allow_gui\">")).unwrap();
        assert!(!has("/usr/bin/platter"));
        // The password is asked for each time.
        assert_eq!(policy.matches(">auth_admin</allow_").count(), 3, "{policy}");
        assert!(!policy.contains(">auth_admin_keep<") && !policy.contains(">yes<"));
    }

    #[test]
    fn root_finds_the_screen() {
        let run = |question: bool, vars: &[(&str, &str)]| {
            let var = |k: &str| vars.iter().find(|v| v.0 == k).map(|v| OsString::from(v.1));
            let c = with_full_rights(Path::new("/usr/bin/platter"), question, var);
            assert_eq!(c.get_program(), "pkexec");
            c.get_args().map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" ")
        };
        let x11 = [("DISPLAY", ":0"), ("XAUTHORITY", "/run/key")];
        let both = [("DISPLAY", ":0"), ("WAYLAND_DISPLAY", "wayland-0"), ("XAUTHORITY", "/run/key")];
        assert_eq!(run(true, &x11), "/usr/bin/platter");
        assert_eq!(run(true, &both), "/usr/bin/platter");
        assert_eq!(run(false, &x11), "env DISPLAY=:0 XAUTHORITY=/run/key /usr/bin/platter");
        assert_eq!(run(false, &both), "env DISPLAY=:0 WAYLAND_DISPLAY=wayland-0 XAUTHORITY=/run/key /usr/bin/platter");
        // pkexec would drop the only way to the screen.
        let empty = [("DISPLAY", ""), both[1], both[2]];
        for none in [&both[1..], &empty] {
            assert_eq!(run(true, none), "env WAYLAND_DISPLAY=wayland-0 XAUTHORITY=/run/key /usr/bin/platter");
        }
    }

    #[test]
    fn reads_programs() {
        let t = "[Desktop Entry]\nType=Application\nName=Code\nName[de]=Kode\nIcon=vscode\n[Desktop Action new]\nName=New Window\n";
        assert_eq!(
            describe("c.desktop", t),
            Some(App { id: "c.desktop".into(), name: "Code".into(), icon: "vscode".into() })
        );
        assert_eq!(describe("c.desktop", &t.replace("Icon", "NoDisplay=true\nIcon")), None);
    }

    #[test]
    fn lines_of_programs() {
        let app = App { id: "x.desktop".into(), name: "An App".into(), icon: "pic".into() };
        let run = |l: &str, p: &[&str]| -> Vec<String> {
            let p: Vec<PathBuf> = p.iter().map(PathBuf::from).collect();
            commands(l, &app, Path::new("/x.desktop"), &p)
                .unwrap_or_default()
                .into_iter()
                .map(|c| c.iter().map(|w| w.to_string_lossy()).collect::<Vec<_>>().join("|"))
                .collect()
        };
        assert_eq!(run("a --x %F", &["/a b", "/$(reboot)"]), ["a|--x|/a b|/$(reboot)"]);
        assert_eq!(run("a %U", &["/a b"]), ["a|file:///a%20b"]);
        assert_eq!(run("a --file=%f", &["/1", "/2"]), ["a|--file=/1", "a|--file=/2"]);
        assert_eq!(run("a", &["/1", "/2"]), ["a|/1|/2"]);
        assert_eq!(run("a %f", &[]), ["a"]);
        assert_eq!(
            run("\"/opt/my app/a\" %i -t %c %k 100%% %m", &["/1"]),
            ["/opt/my app/a|--icon|pic|-t|An App|/x.desktop|100%||/1"]
        );
        assert_eq!(run("", &[]), Vec::<String>::new());
        assert_eq!(run("a \"b", &["/1"]), Vec::<String>::new());
        for l in ["", "%f", "%F", "%u -x", "\"\" %f"] {
            assert_eq!(run(l, &["/1"]), Vec::<String>::new(), "{l:?} would start the file itself");
        }
    }

    #[test]
    fn terminals_in_order() {
        let first = |w: Option<&str>, d: &str| terminals(w, d).iter().map(|t| t.0).take(3).collect::<Vec<_>>();
        assert_eq!(first(None, "KDE"), ["xdg-terminal-exec", "x-terminal-emulator", "konsole"]);
        assert_eq!(first(Some("/usr/bin/foot"), "ubuntu:GNOME")[0], "foot");
        assert_eq!(first(Some("my-own"), "XFCE")[2], "xfce4-terminal");
        assert_eq!(terminals(None, "").len(), TERMINALS.len());
    }

    #[test]
    fn mime_by_extension() {
        if mime_types().is_empty() {
            return; // A machine without the shared MIME database.
        }
        assert_eq!(mime(Path::new("/x/A.PNG")).as_deref(), Some("image/png"));
        assert_eq!(mime(Path::new("/x/noext")), None);
    }
}
