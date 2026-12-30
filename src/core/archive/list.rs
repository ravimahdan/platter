//! What is in an archive, without unpacking it.

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use super::{Kind, Stream, decoder, detect, memory_limit, stem};
use crate::core::ops::why;
use crate::core::proc;
use crate::core::sync::lock;

/// More than anyone would read.
const MOST: usize = 100_000;

/// Folders inside each other that are added to the list for one name.
const DEEP: usize = 64;

/// Another program may say nothing for this long, such as while it reads past a
/// large file. The view can be closed at any time.
const QUIET: Duration = Duration::from_secs(300);

/// One file or folder in an archive.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    pub size: u64,
    pub dir: bool,
}

/// What has been found so far. Filled by a thread while the window shows it.
#[derive(Default)]
pub struct Contents {
    pub items: Mutex<Vec<Item>>,
    pub done: AtomicBool,
    pub stop: AtomicBool,
}

/// `-rw-r--r-- user/group  1234 2024-01-01 10:00 a name`
fn tar_line(l: &str) -> Option<Item> {
    let mode = l.split_whitespace().next()?;
    let mut rest = l;
    let mut size = 0;
    // The size and the name follow the owner; the name may contain spaces.
    for k in 0..5 {
        rest = rest.trim_start();
        let (word, after) = rest.split_once(' ')?;
        if k == 2 {
            size = word.parse().ok()?;
        }
        rest = after;
    }
    let name = if mode.starts_with('l') { rest.split(" -> ").next()? } else { rest };
    let name = name.trim_start_matches("./").trim_end_matches('/');
    (!name.is_empty()).then(|| Item { name: name.into(), size, dir: mode.starts_with('d') })
}

/// Puts what was found on the list now and then, not each item on its own.
struct List<'a, F: Fn()> {
    to: &'a Contents,
    tell: F,
    new: Vec<Item>,
    told: Instant,
    /// Not every archive has its folders on the list.
    folders: HashSet<String>,
}

impl<F: Fn()> List<'_, F> {
    /// `false` if nobody wants to know more.
    fn add(&mut self, i: Item) -> bool {
        if !i.name.is_empty() {
            self.folders_of(&i.name);
            if !i.dir || self.folders.insert(i.name.clone()) {
                self.new.push(i);
            }
        }
        if self.told.elapsed().as_millis() > 80 {
            self.told = Instant::now();
            if self.put() >= MOST {
                return false;
            }
            (self.tell)();
        }
        self.new.len() < MOST && !self.to.stop.load(Relaxed)
    }

    /// The folders a name goes through, if they were not on the list so far.
    fn folders_of(&mut self, name: &str) {
        let missing: Vec<&str> = name
            .rmatch_indices('/')
            .map(|(at, _)| &name[..at])
            .take_while(|up| !self.folders.contains(*up))
            .take(DEEP)
            .collect();
        for up in missing.into_iter().rev() {
            // `/a` and `a//b` have parts without a name.
            if up.ends_with('/') || up.rsplit('/').next().is_none_or(|n| matches!(n, "" | "." | "..")) {
                continue;
            }
            self.folders.insert(up.into());
            self.new.push(Item { name: up.into(), size: 0, dir: true });
        }
    }

    fn put(&mut self) -> usize {
        let mut all = lock(&self.to.items);
        all.append(&mut self.new);
        all.len()
    }
}

/// The archive being read, until somebody closes the view.
struct Watched<'a>(File, &'a AtomicBool);
impl Read for Watched<'_> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if self.1.load(Relaxed) { Ok(0) } else { self.0.read(b) }
    }
}

const BAD: &str = "What is inside cannot be read. The archive is damaged or was not downloaded completely.";

/// Fill `to` while reading. `tell` is called when there is more to show.
pub fn read(path: &Path, to: &Contents, tell: impl Fn()) -> Result<(), String> {
    let mut list = List { to, tell, new: Vec::new(), told: Instant::now(), folders: HashSet::new() };
    let r = match detect(path) {
        Err(e) => Err(why(&e)),
        Ok(Some(Kind::Zip)) => zip(path, &mut list),
        Ok(Some(Kind::SevenZ)) => seven(path, &mut list),
        Ok(Some(Kind::Tar(s))) => tar(path, s, &mut list),
        // How large one file will be, the other programs can tell.
        Ok(Some(Kind::Single(_))) => external(path, &mut list).or_else(|_| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            list.add(Item { name: stem(&name).into(), size: 0, dir: false });
            Ok(())
        }),
        Ok(Some(Kind::Other)) => external(path, &mut list),
        Ok(None) => Err("This is not an archive, whatever its name says.".into()),
    };
    let found = list.put();
    to.done.store(true, Relaxed);
    // A damaged one still shows what could be read.
    if found > 0 { Ok(()) } else { r }
}

/// The name of an entry, with `/` between folders.
pub(super) fn zip_name(e: &zip::read::ZipFileEntry<'_>) -> Vec<u8> {
    let raw = e.name_raw().to_vec();
    // Most write UTF-8 without saying so; the rest is an old set of letters.
    let raw =
        if std::str::from_utf8(&raw).is_ok() { raw } else { e.name().map_or(raw, |n| n.into_owned().into_bytes()) };
    if e.system() == zip::System::Dos && !raw.contains(&b'/') {
        raw.iter().map(|b| if *b == b'\\' { b'/' } else { *b }).collect()
    } else {
        raw
    }
}

fn zip(path: &Path, list: &mut List<'_, impl Fn()>) -> Result<(), String> {
    let f = File::open(path).map_err(|e| why(&e))?;
    let z = zip::ZipArchive::new(BufReader::new(f)).map_err(|_| BAD)?;
    for i in 0..z.len() {
        let Ok(e) = z.by_index_data(i) else { continue };
        let name = String::from_utf8_lossy(&zip_name(&e)).into_owned();
        if !list.add(Item { name: name.trim_end_matches('/').into(), size: e.size(), dir: e.is_dir() }) {
            break;
        }
    }
    Ok(())
}

fn seven(path: &Path, list: &mut List<'_, impl Fn()>) -> Result<(), String> {
    use sevenz_rust2::{Archive, Error, Password};
    let mut f = File::open(path).map_err(|e| why(&e))?;
    let a =
        Archive::read_with_memory_limit(&mut f, &Password::empty(), memory_limit() as usize).map_err(|e| match e {
            Error::PasswordRequired | Error::MaybeBadPassword(_) => {
                "Even the names in it are locked with a password. Extract it to see what is inside."
            }
            _ => BAD,
        })?;
    for e in &a.files {
        if !list.add(Item { name: e.name.trim_end_matches('/').into(), size: e.size, dir: e.is_directory }) {
            break;
        }
    }
    Ok(())
}

fn tar(path: &Path, s: Stream, list: &mut List<'_, impl Fn()>) -> Result<(), String> {
    let f = File::open(path).map_err(|e| why(&e))?;
    let d = decoder(Watched(f, &list.to.stop), s).map_err(|_| BAD)?;
    for e in ::tar::Archive::new(d).entries().map_err(|_| BAD)? {
        let e = e.map_err(|_| BAD)?;
        let name = String::from_utf8_lossy(&e.path_bytes()).trim_start_matches("./").trim_end_matches('/').to_string();
        if !list.add(Item { name, size: e.size(), dir: e.header().entry_type().is_dir() }) {
            break;
        }
    }
    Ok(())
}

/// The bare names in a RAR archive, one in each line. For when only `unrar` is
/// there, which is enough to unpack one.
pub(super) fn names_in_rar(path: &Path) -> Vec<Vec<u8>> {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.into());
    let mut c = Command::new("unrar");
    // Never asks for a password. It has no business in the folder this app was
    // started in.
    c.args(["lb", "-p-", "-idq", "--"]).arg(path).current_dir("/");
    let mut all = Vec::new();
    let ended = proc::listen(c.env("LC_ALL", "C.UTF-8"), proc::SHORT, |b| {
        all.extend_from_slice(b);
        all.len() < MOST << 8
    });
    if !matches!(ended, Ok(Some(s)) if s.success()) {
        return Vec::new();
    }
    all.split(|b| *b == b'\n').map(|l| l.strip_suffix(b"\r").unwrap_or(l).to_vec()).filter(|l| !l.is_empty()).collect()
}

/// Ask an installed program.
fn external(path: &Path, list: &mut List<'_, impl Fn()>) -> Result<(), String> {
    let path = &std::path::absolute(path).unwrap_or_else(|_| path.into());
    let mut tools = Vec::new();
    if path.extension().is_some_and(|e| e == "deb") {
        let mut c = Command::new("dpkg-deb");
        c.arg("-c").arg(path);
        tools.push((c, true));
    }
    for p in ["7z", "7zz", "7za"] {
        let mut c = Command::new(p);
        c.args(["l", "-slt", "-ba", "-sccUTF-8", "--"]).arg(path);
        tools.push((c, false));
    }
    for (mut c, tar) in tools {
        let mut now: Option<Item> = None;
        let mut line = Vec::new();
        let ended = proc::listen(c.env("LC_ALL", "C.UTF-8"), QUIET, |b| {
            for part in b.split_inclusive(|b| *b == b'\n') {
                line.extend_from_slice(part);
                if part.ends_with(b"\n") {
                    let l = std::mem::take(&mut line);
                    if program_line(&String::from_utf8_lossy(&l), tar, &mut now).is_some_and(|i| !list.add(i)) {
                        now = None;
                        return false;
                    }
                }
            }
            !list.to.stop.load(Relaxed)
        });
        let ended = match ended {
            Err(e) if e.kind() == io::ErrorKind::TimedOut => Err(format!("What is inside cannot be read. {e}")),
            Err(_) => continue, // It could not be started, so try the next one.
            Ok(Some(s)) if s.success() => Ok(()),
            Ok(_) => Err("What is inside cannot be read. It may be damaged or protected with a password.".to_string()),
        };
        if let Some(i) = program_line(&String::from_utf8_lossy(&line), tar, &mut now) {
            list.add(i);
        }
        if let Some(i) = now {
            list.add(i);
        }
        return ended;
    }
    Err("Install “7zip” to see what is inside.".into())
}

/// Look at one line that `dpkg-deb` or `7z` has written. `now` is what 7z is
/// still talking about. Gives back what is complete.
fn program_line(l: &str, tar: bool, now: &mut Option<Item>) -> Option<Item> {
    let l = l.trim_end_matches(['\r', '\n']);
    if tar {
        return tar_line(l);
    }
    if let Some(p) = l.strip_prefix("Path = ") {
        return now.replace(Item { name: p.into(), size: 0, dir: false });
    }
    if let Some(i) = now {
        if let Some(s) = l.strip_prefix("Size = ") {
            i.size = s.parse().unwrap_or(0);
        } else if l == "Folder = +" || l.strip_prefix("Attributes = ").is_some_and(|a| a.starts_with('D')) {
            i.dir = true;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::process::Stdio;

    use super::*;

    #[test]
    fn reads_lines_of_tar() {
        assert_eq!(
            tar_line("-rw-r--r-- me/us      1234 2024-01-01 10:00 ./a b/c d.txt"),
            Some(Item { name: "a b/c d.txt".into(), size: 1234, dir: false })
        );
        assert_eq!(
            tar_line("drwxr-xr-x me/us         0 2024-01-01 10:00 a/"),
            Some(Item { name: "a".into(), size: 0, dir: true })
        );
        assert_eq!(
            tar_line("lrwxrwxrwx me/us         0 2024-01-01 10:00 a -> b"),
            Some(Item { name: "a".into(), size: 0, dir: false })
        );
        assert_eq!(tar_line("tar: error"), None);
    }

    #[test]
    fn lists_a_real_one() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("in")).unwrap();
        std::fs::write(d.path().join("in/hello there.txt"), "hello").unwrap();
        let made = |c: &mut Command| {
            c.current_dir(d.path()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
        };
        for (f, ok) in [
            ("a:b.tar.gz", made(Command::new("tar").args(["--force-local", "-czf", "a:b.tar.gz", "in"]))),
            ("a.7z", made(Command::new("7z").args(["a", "a.7z", "in"]))),
        ] {
            if !ok {
                continue; // The program is not installed here.
            }
            let c = Contents::default();
            read(&d.path().join(f), &c, || ()).unwrap();
            let items = c.items.lock().unwrap();
            assert!(items.contains(&Item { name: "in/hello there.txt".into(), size: 5, dir: false }), "{f}: {items:?}");
            assert!(items.contains(&Item { name: "in".into(), size: 0, dir: true }), "{f}: {items:?}");
        }
        std::fs::write(d.path().join("bad.zip"), "no").unwrap();
        assert!(read(&d.path().join("bad.zip"), &Contents::default(), || ()).is_err());
    }
}
