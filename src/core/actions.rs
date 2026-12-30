//! Entries people add to the right-click menu themselves.
//!
//! Stored in Nemo's own format, one small text file each, so the many actions
//! already written for Nemo work here too:
//! `~/.config/platter/actions/*.nemo_action`

use std::ffi::OsStr;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::kinds::{Class, classify};
use super::{apps, files, places, proc, thumbs};

/// Kinds of file to offer in the editor, and the classes they cover.
pub const KINDS: [(&str, &[Class]); 7] = [
    ("Pictures", &[Class::Image]),
    ("Videos", &[Class::Video]),
    ("Music", &[Class::Audio]),
    ("Documents", &[Class::Pdf, Class::Document, Class::Sheet, Class::Slides]),
    ("Text and code", &[Class::Text, Class::Code]),
    ("Archives", &[Class::Archive]),
    ("Disk images", &[Class::DiskImage]),
];

/// An entry for the right-click menu, made here or for Nemo.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Custom {
    /// Where it is stored; empty for a new one.
    pub file: PathBuf,
    /// Made here, so it can be changed here.
    pub ours: bool,
    pub name: String,
    pub icon: String,
    /// The program to open things with, by desktop file. Else `exec` is run.
    pub app: String,
    pub exec: String,
    pub terminal: bool,
    pub on_files: bool,
    pub on_folders: bool,
    pub on_space: bool,
    /// A name from [`KINDS`]; empty for all.
    pub kind: String,
    /// Lower case, without the dot; empty for all.
    pub endings: Vec<String>,
    nemo: Option<Nemo>,
}

/// What a file written for Nemo asks for.
#[derive(Clone, Debug, PartialEq, Default)]
struct Nemo {
    selection: String,
    extensions: Vec<String>,
    mimes: Vec<String>,
    conditions: Vec<String>,
    needs: Vec<String>,
    files: Vec<String>,
    locations: Vec<String>,
    separator: String,
}

/// What is selected, as far as it decides which entries fit.
#[derive(Clone, Debug)]
pub struct Item {
    pub path: PathBuf,
    pub dir: bool,
}

fn list(s: Option<&String>) -> Vec<String> {
    s.map(|s| s.split(';').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()).unwrap_or_default()
}

/// `*` and `?`, which is all these files use.
fn glob(pat: &[u8], s: &[u8]) -> bool {
    match pat.first() {
        None => s.is_empty(),
        Some(b'*') => (0..=s.len()).any(|i| glob(&pat[1..], &s[i..])),
        Some(b'?') => !s.is_empty() && glob(&pat[1..], &s[1..]),
        Some(c) => s.first() == Some(c) && glob(&pat[1..], &s[1..]),
    }
}

fn matches_globs(pats: &[String], p: &Path) -> bool {
    let one = |pat: &str| {
        let pat = match pat.strip_prefix('~') {
            Some(rest) => format!("{}{rest}", places::home().display()),
            None => pat.to_string(),
        };
        let whole = pat.starts_with('/') || pat.starts_with('*');
        let s = if whole { p.as_os_str() } else { p.file_name().unwrap_or_default() };
        glob(pat.as_bytes(), s.as_bytes())
    };
    let (no, yes): (Vec<&String>, Vec<&String>) = pats.iter().partition(|p| p.starts_with('!'));
    (yes.is_empty() || yes.iter().any(|p| one(p))) && !no.iter().any(|p| one(&p[1..]))
}

fn installed(program: &str) -> bool {
    if program.starts_with('/') {
        return Path::new(program).exists();
    }
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).is_file()))
}

impl Custom {
    /// A new entry of our own, to be filled in.
    pub fn blank() -> Self {
        Self { ours: true, on_files: true, on_folders: true, ..Default::default() }
    }

    fn parse(file: &Path, text: &str, ours: bool) -> Option<Self> {
        let all = super::icontheme::sections(text);
        let k = &all.iter().find(|s| s.0 == "Nemo Action")?.1;
        if k.get("Active").is_some_and(|a| a.eq_ignore_ascii_case("false")) {
            return None;
        }
        let get = |n: &str| k.get(n).cloned().unwrap_or_default();
        let lang = std::env::var("LANG").unwrap_or_default();
        let lang = lang.split(['_', '.']).next().unwrap_or_default();
        let name = k.get(&format!("Name[{lang}]")).or_else(|| k.get("Name"))?;
        let on = list(k.get("X-Platter-On"));
        let native = ours && !on.is_empty();
        let has = |w: &str| on.iter().any(|o| o == w);
        Some(Self {
            file: file.into(),
            ours,
            // Nemo marks the letter for the keyboard with an underscore.
            name: if native { name.clone() } else { name.replace('_', "") },
            icon: get("Icon-Name"),
            app: get("X-Platter-App"),
            exec: get("Exec"),
            terminal: get("Terminal").eq_ignore_ascii_case("true"),
            on_files: has("files"),
            on_folders: has("folders"),
            on_space: has("space"),
            kind: get("X-Platter-Kind"),
            endings: list(k.get("X-Platter-Endings")),
            nemo: (!native).then(|| Nemo {
                selection: get("Selection").to_lowercase(),
                extensions: list(k.get("Extensions")).iter().map(|e| e.to_lowercase()).collect(),
                mimes: list(k.get("Mimetypes")),
                conditions: list(k.get("Conditions")),
                needs: list(k.get("Dependencies")),
                files: list(k.get("Files")),
                locations: list(k.get("Locations")),
                separator: get("Separator"),
            }),
        })
    }

    /// Also readable by Nemo itself, as far as it can express the same.
    fn text(&self) -> String {
        let line = |s: &str| s.replace(['\n', '\r'], " ");
        let on = [(self.on_files, "files"), (self.on_folders, "folders"), (self.on_space, "space")];
        let on: String = on.iter().filter(|o| o.0).map(|o| format!("{};", o.1)).collect();
        let selection = match (self.on_files || self.on_folders, self.on_space) {
            (true, true) => "any",
            (false, _) => "none",
            _ => "notnone",
        };
        let ext = match (self.on_files, self.on_folders, self.endings.is_empty()) {
            (true, _, false) => self.endings.iter().map(|e| format!("{e};")).collect(),
            (false, true, _) => "dir;".into(),
            (true, false, _) => "nodirs;".into(),
            _ => "any;".to_string(),
        };
        let exec = if self.app.is_empty() { self.exec.clone() } else { format!("gtk-launch {} %F", self.app) };
        let mut s = format!(
            "[Nemo Action]\nName={}\nExec={}\nSelection={selection}\nExtensions={ext}\n",
            line(&self.name),
            line(&exec)
        );
        for (k, v) in [("Icon-Name", &self.icon), ("X-Platter-App", &self.app), ("X-Platter-Kind", &self.kind)] {
            if !v.is_empty() {
                s += &format!("{k}={}\n", line(v));
            }
        }
        if !self.endings.is_empty() {
            s += &format!("X-Platter-Endings={}\n", self.endings.join(";"));
        }
        if self.terminal {
            s += "Terminal=true\n";
        }
        s + &format!("X-Platter-On={on}\n")
    }

    /// Does it belong in the menu for this selection? Nothing selected means
    /// the empty space of the folder.
    fn fits(&self, sel: &[Item], here: &Path) -> bool {
        let Some(n) = &self.nemo else {
            if sel.is_empty() {
                return self.on_space;
            }
            let classes = KINDS.iter().find(|k| k.0 == self.kind).map(|k| k.1);
            return sel.iter().all(|i| {
                if i.dir {
                    return self.on_folders;
                }
                let name = i.path.file_name().unwrap_or_default().as_bytes();
                let ext = super::kinds::extension(name)
                    .map(|e| String::from_utf8_lossy(e).to_lowercase())
                    .unwrap_or_default();
                self.on_files
                    && classes.is_none_or(|c| c.contains(&classify(name)))
                    && (self.endings.is_empty() || self.endings.contains(&ext))
            });
        };
        let count = match n.selection.as_str() {
            "s" | "single" => sel.len() == 1,
            "m" | "multiple" => sel.len() > 1,
            "none" => sel.is_empty(),
            "notnone" => !sel.is_empty(),
            "any" => true,
            c => c.parse() == Ok(sel.len()),
        };
        if !count || !n.needs.iter().all(|d| d.strip_prefix('!').map_or_else(|| installed(d), |d| !installed(d))) {
            return false;
        }
        if !n.locations.is_empty() && !matches_globs(&n.locations, here) {
            return false;
        }
        sel.iter().all(|i| {
            let name = i.path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            let by_ext = n.extensions.iter().any(|e| match e.as_str() {
                "any" => true,
                "dir" => i.dir,
                "nodirs" => !i.dir,
                "none" => !i.dir && !name.contains('.'),
                e => !i.dir && name.ends_with(&format!(".{e}")),
            });
            let mime = || if i.dir { "inode/directory".into() } else { apps::mime(&i.path).unwrap_or_default() };
            let by_mime = !n.mimes.is_empty() && {
                let m = mime();
                n.mimes.iter().any(|p| glob(p.as_bytes(), m.as_bytes()))
            };
            let open = n.extensions.is_empty() && n.mimes.is_empty();
            (open || by_ext || by_mime) && (n.files.is_empty() || matches_globs(&n.files, &i.path))
        })
    }

    /// The checks that start other programs. Can take a while.
    fn conditions_hold(&self, sel: &[Item], here: &Path) -> bool {
        let Some(n) = &self.nemo else { return true };
        let ok = |mut c: Command| proc::run(&mut c, proc::SHORT).is_ok_and(|s| s.ok());
        n.conditions.iter().all(|c| {
            let (word, rest) = c.split_once(' ').unwrap_or((c, ""));
            match word {
                "desktop" => places::places().iter().any(|p| p.kind == places::Kind::Desktop && p.path == here),
                "dbus" => {
                    let mut c = Command::new("gdbus");
                    c.args([
                        "call",
                        "--session",
                        "--dest",
                        "org.freedesktop.DBus",
                        "--object-path",
                        "/org/freedesktop/DBus",
                        "--method",
                        "org.freedesktop.DBus.GetNameOwner",
                        rest.trim(),
                    ]);
                    ok(c)
                }
                "gsettings" => {
                    let w: Vec<&str> = rest.split_whitespace().collect();
                    let [schema, key] = w[..] else { return false };
                    proc::run(Command::new("gsettings").args(["get", schema, key]), proc::SHORT)
                        .is_ok_and(|o| o.out.starts_with(b"true"))
                }
                "exec" => self.command(rest, sel, here).is_some_and(ok),
                _ => false,
            }
        })
    }

    /// Turn an `Exec` line into a command. File names are always handed over
    /// as they are: nothing in a name can be taken for a command.
    fn command(&self, line: &str, sel: &[Item], here: &Path) -> Option<Command> {
        let line = line.trim();
        let paths: Vec<PathBuf> =
            if sel.is_empty() { vec![here.to_path_buf()] } else { sel.iter().map(|i| i.path.clone()).collect() };
        let native = self.nemo.is_none();
        let mut c;
        if native {
            // Written here by hand, so pipes and "&&" should work.
            c = Command::new("sh");
            c.arg("-c").arg(fill_shell(line, &paths, here));
        } else {
            let (inner, own) = match line.strip_prefix('<').and_then(|l| l.strip_suffix('>')) {
                Some(l) => (l, true),
                None => (line, false),
            };
            let mut words = split(inner)?;
            if words.is_empty() {
                return None;
            }
            if own {
                words[0] = self.file.parent()?.join(&words[0]).to_string_lossy().into_owned();
            }
            let sep =
                self.nemo.as_ref().map(|n| n.separator.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| " ".into());
            let shell = Path::new(&words[0])
                .file_name()
                .is_some_and(|n| matches!(n.to_str(), Some("sh" | "bash" | "dash" | "zsh")));
            let mut args: Vec<std::ffi::OsString> = Vec::new();
            for (i, w) in words.iter().enumerate() {
                if shell && i > 0 && words[i - 1] == "-c" {
                    args.push(fill_shell(w, &paths, here));
                } else if matches!(w.as_str(), "%F" | "%U") && sep == " " {
                    args.extend(
                        paths
                            .iter()
                            .map(|p| if w == "%F" { p.clone().into_os_string() } else { thumbs::uri(p).into() }),
                    );
                } else {
                    args.push(fill(w, &paths, here, &sep, &|s| s.to_os_string()));
                }
            }
            c = Command::new(&args[0]);
            c.args(&args[1..]);
        }
        c.current_dir(here);
        Some(c)
    }

    /// Start it. The answer is what went wrong, if anything did, once it ends.
    pub fn run(&self, sel: &[Item], here: &Path) -> Result<(), String> {
        if !self.app.is_empty() {
            let app = apps::App { id: self.app.clone(), name: self.name.clone(), icon: String::new() };
            let paths: Vec<PathBuf> =
                if sel.is_empty() { vec![here.into()] } else { sel.iter().map(|i| i.path.clone()).collect() };
            return apps::open_with(&app, &paths);
        }
        let Some(mut c) = self.command(&self.exec, sel, here) else {
            return Err("The command could not be understood.".into());
        };
        if self.terminal {
            return apps::in_terminal(&c, here).map_err(|e| e.to_string());
        }
        // To a file and not a pipe: a program that goes on running after this
        // app has closed must still have somewhere to write.
        let mut log = tempfile()?;
        let st =
            c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(log.try_clone().map_err(|e| e.to_string())?).status();
        match st {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => {
                use std::io::{Read, Seek};
                let mut said = String::new();
                let _ = log.rewind();
                let _ = log.take(4000).read_to_string(&mut said);
                Err(said
                    .lines()
                    .map(str::trim)
                    .rfind(|l| !l.is_empty())
                    .map_or_else(|| format!("It ended with {s}."), str::to_string))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                Err(format!("“{}” is not installed.", c.get_program().to_string_lossy()))
            }
            Err(e) => Err(e.to_string()),
        }
    }
}

/// A file in memory with no name, gone when the last program closes it.
fn tempfile() -> Result<std::fs::File, String> {
    let f = rustix::fs::memfd_create("platter-says", rustix::fs::MemfdFlags::CLOEXEC)
        .map_err(|e| std::io::Error::from(e).to_string())?;
    Ok(f.into())
}

/// Split a line into words the way a shell does, with quotes and backslashes.
pub(super) fn split(line: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut word: Option<String> = None;
    let mut it = line.chars();
    while let Some(c) = it.next() {
        match c {
            '\'' => {
                let w = word.get_or_insert_default();
                loop {
                    match it.next()? {
                        '\'' => break,
                        c => w.push(c),
                    }
                }
            }
            '"' => {
                let w = word.get_or_insert_default();
                loop {
                    match it.next()? {
                        '"' => break,
                        '\\' => match it.next()? {
                            c @ ('"' | '\\' | '$' | '`') => w.push(c),
                            c => w.extend(['\\', c]),
                        },
                        c => w.push(c),
                    }
                }
            }
            '\\' => word.get_or_insert_default().push(it.next()?),
            c if c.is_whitespace() => out.extend(word.take()),
            c => word.get_or_insert_default().push(c),
        }
    }
    out.extend(word);
    Some(out)
}

/// Put file names in place of `%F` and friends.
fn fill(
    s: &str,
    paths: &[PathBuf],
    here: &Path,
    sep: &str,
    quote: &dyn Fn(&OsStr) -> std::ffi::OsString,
) -> std::ffi::OsString {
    use std::ffi::OsString;
    let first = paths.first().map(PathBuf::as_path).unwrap_or(here);
    let join = |v: Vec<OsString>| {
        let mut o = OsString::new();
        for (i, p) in v.iter().enumerate() {
            if i > 0 {
                o.push(sep);
            }
            o.push(quote(p));
        }
        o
    };
    let mut out = OsString::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '%' {
            out.push(c.encode_utf8(&mut [0; 4]));
            continue;
        }
        match it.next() {
            Some('F') => out.push(join(paths.iter().map(|p| p.clone().into_os_string()).collect())),
            Some('U') => out.push(join(paths.iter().map(|p| thumbs::uri(p).into()).collect())),
            Some('P') => out.push(quote(here.as_os_str())),
            Some('f' | 'N') => out.push(quote(first.file_name().unwrap_or(first.as_os_str()))),
            Some('e') => out.push(quote(first.file_stem().unwrap_or(first.as_os_str()))),
            Some('p') => out.push(quote(here.file_name().unwrap_or(here.as_os_str()))),
            Some('%') => out.push("%"),
            Some(c) => {
                out.push("%");
                out.push(c.encode_utf8(&mut [0; 4]));
            }
            None => out.push("%"),
        }
    }
    out
}

/// For a line that a shell will read: every name is quoted, and quotes someone
/// already put around a `%F` are taken off so they do not get in the way.
fn fill_shell(line: &str, paths: &[PathBuf], here: &Path) -> std::ffi::OsString {
    let mut line = line.to_string();
    for t in ["%F", "%U", "%P", "%f", "%N", "%e", "%p"] {
        for q in ['"', '\''] {
            line = line.replace(&format!("{q}{t}{q}"), t);
        }
    }
    fill(&line, paths, here, " ", &|s| {
        let mut o = std::ffi::OsString::from("'");
        for (i, part) in s.as_bytes().split(|b| *b == b'\'').enumerate() {
            if i > 0 {
                o.push("'\\''");
            }
            o.push(OsStr::from_bytes(part));
        }
        o.push("'");
        o
    })
}

/// Where the entries made here are kept.
pub fn folder() -> PathBuf {
    places::config_dir().join("platter/actions")
}

fn read_folder(dir: &Path, ours: bool, off: &str) -> Vec<Custom> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "nemo_action"))
        .collect();
    files.sort();
    files
        .iter()
        .filter(|f| !off.contains(&*f.file_name().unwrap_or_default().to_string_lossy()))
        .filter_map(|f| Custom::parse(f, &std::fs::read_to_string(f).ok()?, ours))
        .collect()
}

/// Everything there is: the user's own first, then those made for Nemo.
pub fn load(nemo: bool) -> Vec<Custom> {
    let mut v = read_folder(&folder(), true, "");
    if nemo {
        // Switched off in Nemo means off here as well.
        let off =
            proc::run(Command::new("gsettings").args(["get", "org.nemo.plugins", "disabled-actions"]), proc::SHORT);
        let off = off.map(|o| o.text()).unwrap_or_default();
        let mut seen = std::collections::HashSet::new();
        for d in [
            places::data_dir().join("nemo/actions"),
            "/usr/local/share/nemo/actions".into(),
            "/usr/share/nemo/actions".into(),
        ] {
            for a in read_folder(&d, false, &off) {
                if seen.insert(a.file.file_name().unwrap_or_default().to_os_string()) {
                    v.push(a);
                }
            }
        }
    }
    v
}

/// The ones that belong in the menu for this selection, and those that might:
/// they have to ask another program first, which [`asked`] does.
pub fn fitting(all: &[Custom], sel: &[Item], here: &Path) -> (Vec<Custom>, Vec<Custom>) {
    all.iter()
        .filter(|a| a.fits(sel, here))
        .cloned()
        .partition(|a| a.nemo.as_ref().is_none_or(|n| n.conditions.is_empty()))
}

/// Starts programs and waits for their answer, so not for the main thread.
pub fn asked(maybe: Vec<Custom>, sel: &[Item], here: &Path) -> Vec<Custom> {
    maybe.into_iter().filter(|a| a.conditions_hold(sel, here)).collect()
}

/// Write an entry of our own. Gives back its file.
pub fn save(a: &Custom) -> io::Result<PathBuf> {
    std::fs::create_dir_all(folder())?;
    let file = if a.file.as_os_str().is_empty() {
        let plain: String =
            a.name.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).take(60).collect();
        super::ops::free_name(&folder().join(format!("{}.nemo_action", plain.trim_matches('-'))))
    } else {
        a.file.clone()
    };
    files::write(&file, a.text().as_bytes())?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nemo(text: &str) -> Custom {
        Custom::parse(Path::new("/actions/x.nemo_action"), &format!("[Nemo Action]\nName=X_y\n{text}"), false).unwrap()
    }
    fn items(v: &[(&str, bool)]) -> Vec<Item> {
        v.iter().map(|(p, d)| Item { path: p.into(), dir: *d }).collect()
    }
    fn args(c: &Command) -> Vec<String> {
        std::iter::once(c.get_program()).chain(c.get_args()).map(|a| a.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn nemo_actions_appear_where_they_should() {
        let (file, dir) = (items(&[("/d/a.ISO", false)]), items(&[("/d/sub", true)]));
        let here = Path::new("/d");
        let fits = |t: &str, s: &[Item]| nemo(t).fits(s, here);
        assert_eq!(nemo("Exec=a").name, "Xy");
        assert!(fits("Exec=a\nSelection=S\nExtensions=iso;img;", &file));
        assert!(!fits("Exec=a\nSelection=S\nExtensions=iso;img;", &dir));
        assert!(fits("Exec=a\nSelection=Any\nExtensions=dir;", &dir));
        assert!(!fits("Exec=a\nSelection=Any\nExtensions=dir;", &file));
        assert!(fits("Exec=a\nSelection=None\nExtensions=any;", &[]));
        assert!(!fits("Exec=a\nSelection=None\nExtensions=any;", &file));
        assert!(!fits("Exec=a\nSelection=notnone\nExtensions=nodirs", &dir));
        assert!(!fits("Exec=a\nSelection=s\nExtensions=any;\nDependencies=no-such-program;", &file));
        assert!(fits("Exec=a\nSelection=s\nExtensions=any;\nDependencies=!no-such-program;sh;", &file));
        assert!(fits("Exec=a\nSelection=s\nExtensions=any;\nFiles=*.ISO;!b*;", &file));
        assert!(!fits("Exec=a\nSelection=s\nExtensions=any;\nLocations=/other*;", &file));
        // Conditions are asked separately, and a "no" is a no.
        let ask = |c: &str| {
            let (now, later) =
                fitting(&[nemo(&format!("Exec=a\nSelection=any\nExtensions=any;\nConditions={c}"))], &file, here);
            assert!(now.is_empty());
            asked(later, &file, Path::new("/")).len()
        };
        assert_eq!(
            (ask("exec true;"), ask("exec false;"), ask("exec no-such-program;"), ask("what is this;")),
            (1, 0, 0, 0)
        );
        assert!(Custom::parse(Path::new("x"), "[Nemo Action]\nName=a\nActive=false", false).is_none());
    }

    #[test]
    fn file_names_cannot_become_commands() {
        let bad = items(&[("/d/a b; rm -rf ~ $(x) 'q'.txt", false), ("/d/two", false)]);
        let here = Path::new("/d");
        let a = nemo("Exec=<dir/run.sh %F>");
        assert_eq!(
            args(&a.command(&a.exec, &bad, here).unwrap()),
            ["/actions/dir/run.sh", "/d/a b; rm -rf ~ $(x) 'q'.txt", "/d/two"]
        );
        let a = nemo("Exec=code \"%P\" --x=%f %%");
        assert_eq!(
            args(&a.command(&a.exec, &bad, here).unwrap()),
            ["code", "/d", "--x=a b; rm -rf ~ $(x) 'q'.txt", "%"]
        );
        // Through a real shell, with every way of quoting the token.
        for exec in ["printf '%s|' %F", "printf '%s|' \"%F\"", "printf '%s|' '%F'"] {
            let own = Custom { exec: exec.replace("%s", "%%s"), ..Custom::blank() };
            let out = own.command(&own.exec, &bad, Path::new("/")).unwrap().output().unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout), "/d/a b; rm -rf ~ $(x) 'q'.txt|/d/two|");
        }
        let a = nemo("Exec=sh -c 'printf %%s %f'");
        let out = a.command(&a.exec, &bad, Path::new("/")).unwrap().output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "a b; rm -rf ~ $(x) 'q'.txt");
        assert!(nemo("Exec=\"open").command("\"open", &bad, here).is_none());
    }

    #[test]
    fn own_actions_are_kept_and_matched() {
        let a = Custom {
            name: "Shrink _it".into(),
            exec: "convert %F".into(),
            kind: "Pictures".into(),
            endings: vec!["png".into()],
            on_folders: false,
            terminal: true,
            ..Custom::blank()
        };
        let b = Custom::parse(Path::new(""), &a.text(), true).unwrap();
        assert_eq!(a, b);
        let here = Path::new("/d");
        assert!(b.fits(&items(&[("/d/A.PNG", false)]), here));
        assert!(
            !b.fits(&items(&[("/d/a.jpg", false)]), here)
                && !b.fits(&items(&[("/d/s", true)]), here)
                && !b.fits(&[], here)
        );
        let app = Custom { name: "Open in Code".into(), app: "code.desktop".into(), on_space: true, ..Custom::blank() };
        let app = Custom::parse(Path::new(""), &app.text(), true).unwrap();
        assert!(app.fits(&[], here) && app.fits(&items(&[("/d/s", true), ("/d/x", false)]), here));
        // Nemo can use the same file.
        let as_nemo = Custom::parse(Path::new("/x"), &app.text(), false).unwrap();
        assert_eq!(args(&as_nemo.command(&as_nemo.exec, &[], here).unwrap()), ["gtk-launch", "code.desktop", "/d"]);
    }

    #[test]
    fn failures_are_explained() {
        let run = |e: &str| Custom { exec: e.into(), ..Custom::blank() }.run(&[], Path::new("/"));
        assert_eq!(run("true"), Ok(()));
        assert_eq!(run("echo first >&2; echo no such luck >&2; exit 3"), Err("no such luck".into()));
        assert!(nemo("Exec=no-such-program-at-all").run(&[], Path::new("/")).unwrap_err().contains("not installed"));
    }
}
