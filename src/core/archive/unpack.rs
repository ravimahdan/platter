//! Unpacking archives that may be damaged or made to do harm.
//!
//! * Everything is unpacked into a new, private folder on the drive it goes to.
//!   What is there already cannot be touched, and nothing half-done shows up.
//! * Names cannot lead out of that folder.
//! * Links are made last, so that nothing is written through them, and only if
//!   they point to something inside.
//! * Devices and pipes are left out; programs do not get the rights of their
//!   owner.
//! * What grows far beyond the size of the archive stops and asks.
//! * If only some files are wanted, the others are not written at all. Another
//!   program may write them, but only into the private folder.
//! * If parts are damaged, what is good goes into a folder that says
//!   "(incomplete)" in its name.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::{self, File, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use super::list::zip_name;
use super::{Kind, Meter, STOPPED, Secret, Stream, decoder, detect, memory_limit, stem};
use crate::core::identity::{Identity, Stamp};
use crate::core::ops::{self, Conflict, Failure, Op, Outcome, Phase, Progress, Question, Reply, Undo};
use crate::core::unfinished::{Copies, NOT_OURS, Own, temp_name};
use crate::core::{drives, proc, sync};

/// Below this nobody is asked, however well it was compressed.
const LARGE: u64 = 1 << 30;
/// Text is made about ten times smaller, very even data up to a hundred times.
const SUSPICIOUS: u64 = 200;
/// More files than any honest archive has.
const MANY: u64 = 2_000_000;

/// Why unpacking one archive ended early.
enum Stop {
    Cancelled,
    /// It needs a password, or the one given is wrong.
    Password,
    /// Said to the user as it is. `true`: the next archive would fail as well.
    Failed(String, bool),
}

fn stopped(e: &io::Error) -> bool {
    e.to_string().contains(STOPPED)
}

const UNKNOWN: &str = "It is compressed in a way Platter does not know";

/// What a damaged archive makes the libraries say means little to a reader.
fn damaged(e: &io::Error) -> String {
    let s = e.to_string();
    if e.kind() == io::ErrorKind::OutOfMemory || s.contains("emory") {
        return "It needs more memory than is free right now".into();
    }
    match e.raw_os_error() {
        Some(_) => ops::why(e),
        None if e.kind() == io::ErrorKind::UnexpectedEof => {
            "The archive ends too early. It may not have been downloaded completely".into()
        }
        None if e.kind() == io::ErrorKind::Unsupported => UNKNOWN.into(),
        None => "It is damaged in the archive".into(),
    }
}

/// The place of an entry inside the folder. `None` for the folder itself.
fn inside(name: &[u8]) -> Result<Option<PathBuf>, &'static str> {
    let mut p = PathBuf::new();
    for part in name.split(|b| *b == b'/') {
        match part {
            b"" | b"." => {}
            b".." => return Err("Its name leads out of the archive, so it was left out"),
            _ if part.contains(&0) => return Err("Its name is not valid, so it was left out"),
            _ => p.push(OsStr::from_bytes(part)),
        }
    }
    Ok((!p.as_os_str().is_empty()).then_some(p))
}

/// Does a link in this folder (counted from the top) stay inside? Going up is
/// only allowed at the start, where every step is a real folder.
fn stays_inside(link: &Path, target: &Path) -> bool {
    let mut depth = link.components().count().saturating_sub(1);
    let mut down = false;
    for c in target.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir if down || depth == 0 => return false,
            Component::ParentDir => depth -= 1,
            Component::Normal(_) => down = true,
            Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    true
}

/// How often an archive is read again for files that others are second names of.
const AGAIN: usize = 4;

/// The way a name is compared: as the list shows it, without what means nothing.
fn plain_name(name: &[u8]) -> String {
    let parts = name.split(|b| *b == b'/').filter(|p| !matches!(*p, b"" | b"."));
    parts.map(String::from_utf8_lossy).collect::<Vec<_>>().join("/")
}

/// What was chosen from an archive. A folder stands for all that is in it.
#[derive(Clone, Default)]
struct Only {
    names: HashSet<String>,
    /// Not chosen, but something chosen is a second name for it.
    also: HashSet<String>,
}

impl Only {
    fn new(names: &[String]) -> Self {
        Self { names: names.iter().map(|n| plain_name(n.as_bytes())).collect(), also: HashSet::new() }
    }

    /// The outermost chosen item this one belongs to.
    fn chosen<'n>(&self, name: &'n str) -> Option<&'n str> {
        let ends = name.match_indices('/').map(|(i, _)| i).chain([name.len()]);
        ends.map(|i| &name[..i]).find(|up| self.names.contains(*up))
    }

    /// The same for a place in the folder.
    fn top(&self, rel: &Path) -> Option<PathBuf> {
        let name = plain_name(rel.as_os_str().as_bytes());
        let depth = self.chosen(&name)?.split('/').count();
        Some(rel.components().take(depth).collect())
    }

    /// Why this link would lead nowhere, or to something else, once what it
    /// belongs to is somewhere else.
    fn no_link(&self, rel: &Path, target: &Path) -> Option<&'static str> {
        let from = self.top(rel)?.parent().map(Path::to_path_buf).unwrap_or_default();
        let mut at = rel.parent().map(Path::to_path_buf).unwrap_or_default();
        for c in target.components() {
            match c {
                Component::ParentDir => drop(at.pop()),
                Component::Normal(n) => at.push(n),
                _ => {}
            }
        }
        // What was chosen ends up next to each other, whatever was around it.
        let known = self.top(&at).is_some_and(|t| t.parent().unwrap_or(Path::new("")) == from);
        let inside = stays_inside(rel.strip_prefix(&from).unwrap_or(rel), target);
        (!known || !inside).then_some("It is a link to something that was not chosen, so it was left out")
    }
}

struct Unpacker<'a> {
    archive: &'a Path,
    /// Leave out everything else.
    only: Option<Only>,
    /// Which of the chosen names were there, and where they are in the folder.
    found: HashSet<String>,
    tops: BTreeSet<PathBuf>,
    /// Files that have to be there as well, see [`Only::also`].
    lacks: HashSet<String>,
    /// The private folder, and which one that is.
    root: PathBuf,
    id: Identity,
    /// Everything that was made in it, so that nothing else is removed with it.
    copies: Rc<RefCell<Copies>>,
    progress: &'a Progress,
    packed: u64,
    unpacked: u64,
    entries: u64,
    /// The user has said that this size is fine.
    large_ok: bool,
    /// When free space was looked at last.
    looked: u64,
    /// Folders that are known to exist.
    made: HashSet<PathBuf>,
    /// Rights and times of folders, set at the end.
    folders: Vec<(PathBuf, Option<u32>, Option<i64>)>,
    links: Vec<(PathBuf, PathBuf)>,
    last: Option<PathBuf>,
    errors: Vec<Failure>,
    /// Parts of the contents are missing or bad.
    damaged: bool,
    buf: Vec<u8>,
}

/// What is known about an entry before it is read.
#[derive(Default, Clone, Copy)]
struct About {
    mode: Option<u32>,
    modified: Option<i64>,
    size: Option<u64>,
}

impl<'a> Unpacker<'a> {
    /// Begin with a new folder in `to`.
    fn new(archive: &'a Path, only: Option<Only>, to: &Path, progress: &'a Progress, packed: u64) -> io::Result<Self> {
        let root = temp_name(&to.join("x"));
        let mut copies = Copies::default();
        copies.soon(&root);
        fs::DirBuilder::new().mode(0o700).create(&root)?;
        let is = Stamp::at(&root)?;
        let name = archive.file_name().unwrap_or_default().to_string_lossy().into_owned();
        copies.begun(&root, is, OsStr::new(stem(&name)), None);
        Ok(Self {
            archive,
            only,
            found: HashSet::new(),
            tops: BTreeSet::new(),
            lacks: HashSet::new(),
            root,
            id: is.id,
            copies: Rc::new(RefCell::new(copies)),
            progress,
            packed,
            unpacked: 0,
            entries: 0,
            large_ok: false,
            looked: 0,
            made: HashSet::new(),
            folders: Vec::new(),
            links: Vec::new(),
            last: None,
            errors: Vec::new(),
            damaged: false,
            buf: Vec::new(),
        })
    }

    /// Remove the folder with what is still in it. Says if that is not all ours.
    fn close(self) -> Option<Failure> {
        match self.copies.borrow_mut().remove(&self.root) {
            Ok(kept) => kept.map(|p| (p, NOT_OURS.into())),
            Err(e) => {
                log::warn!("could not remove an unfinished folder: {}", ops::why(&e));
                None
            }
        }
    }

    /// This was just made in it.
    fn mine(&self, p: &Path) -> io::Result<()> {
        self.copies.borrow_mut().made(p, Stamp::at(p)?, true);
        Ok(())
    }

    /// Remove something from it again. If others have changed it, it stays.
    fn discard(&mut self, p: &Path) {
        if !matches!(self.copies.borrow_mut().discard(p), Ok(true)) && fs::symlink_metadata(p).is_ok() {
            self.damaged = true;
            self.errors.push((p.strip_prefix(&self.root).unwrap_or(p).into(), NOT_OURS.into()));
        }
    }

    fn note(&mut self, name: &[u8], msg: impl Into<String>) {
        self.errors.push((PathBuf::from(OsStr::from_bytes(name)), msg.into()));
    }

    fn bad(&mut self, name: &[u8], msg: impl Into<String>) {
        self.damaged = true;
        self.note(name, msg);
    }

    /// Is this one of those to unpack?
    fn wanted(&self, name: &[u8]) -> bool {
        self.only.as_ref().is_none_or(|o| {
            let name = plain_name(name);
            o.chosen(&name).is_some() || o.also.contains(&name)
        })
    }

    /// Something was made here in the folder. What was chosen is found again by
    /// this, also if it got another name because its own was taken.
    fn placed(&mut self, rel: &Path, to: &Path) {
        let Some(top) = self.only.as_ref().and_then(|o| o.top(rel)) else { return };
        let to = to.strip_prefix(&self.root).unwrap_or(to);
        self.tops.insert(if top == rel { to.into() } else { top });
    }

    /// Where an entry goes, or a note why it does not.
    fn accept(&mut self, name: &[u8]) -> Result<Option<PathBuf>, Stop> {
        if self.progress.cancelled() {
            return Err(Stop::Cancelled);
        }
        self.entries += 1;
        if self.entries > MANY {
            self.ask_if_large()?;
        }
        if let Some(o) = &self.only
            && let Some(top) = o.chosen(&plain_name(name))
            && !self.found.contains(top)
        {
            self.found.insert(top.into());
        }
        match inside(name) {
            Ok(p) => Ok(p),
            Err(msg) => {
                self.note(name, msg);
                Ok(None)
            }
        }
    }

    fn ask_if_large(&mut self) -> Result<(), Stop> {
        if self.large_ok {
            return Ok(());
        }
        let q = Question::Huge { archive: self.archive.into(), packed: self.packed, unpacked: self.unpacked };
        match self.progress.ask(q) {
            Reply::GoOn => {
                self.large_ok = true;
                Ok(())
            }
            _ => Err(Stop::Cancelled),
        }
    }

    /// So many more bytes are about to be written.
    fn guard(&mut self, n: u64) -> Result<(), Stop> {
        self.unpacked = self.unpacked.saturating_add(n);
        if self.unpacked > LARGE && self.unpacked / SUSPICIOUS > self.packed {
            self.ask_if_large()?;
        }
        if self.unpacked.saturating_sub(self.looked) >= 32 << 20 {
            self.looked = self.unpacked;
            // A system without any free space stops working, so the last bit
            // is not given to an archive.
            if let Some(u) = drives::usage(&self.root)
                && u.free < (u.total / 100).min(200 << 20)
            {
                return Err(self.full());
            }
        }
        Ok(())
    }

    fn full(&self) -> Stop {
        Stop::Failed(
            "There is not enough free space to unpack it. What had been unpacked was removed again".into(),
            true,
        )
    }

    /// Make sure that a folder is there.
    fn folder(&mut self, rel: &Path) -> io::Result<()> {
        if rel.as_os_str().is_empty() || self.made.contains(rel) {
            return Ok(());
        }
        if let Some(up) = rel.parent() {
            self.folder(up)?;
        }
        let p = self.root.join(rel);
        match fs::DirBuilder::new().mode(0o777).create(&p) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                // Links are not made yet, so this cannot be one.
                if !fs::symlink_metadata(&p)?.is_dir() {
                    return Err(io::Error::other("The archive also has a file with the name of this folder"));
                }
            }
            r => {
                r?;
                self.mine(&p)?;
            }
        }
        self.made.insert(rel.into());
        Ok(())
    }

    fn add_folder(&mut self, name: &[u8], about: About) -> Result<(), Stop> {
        let Some(rel) = self.accept(name)? else { return Ok(()) };
        match self.folder(&rel) {
            Ok(()) => {
                self.placed(&rel, &self.root.join(&rel));
                self.folders.push((rel, about.mode, about.modified));
            }
            Err(e) if ops::is_full(&e) => return Err(self.full()),
            Err(e) => self.note(name, ops::explain(&e)),
        }
        Ok(())
    }

    fn add_link(&mut self, name: &[u8], target: &[u8]) -> Result<(), Stop> {
        let Some(rel) = self.accept(name)? else { return Ok(()) };
        let target = PathBuf::from(OsStr::from_bytes(target));
        if target.as_os_str().is_empty() || !stays_inside(&rel, &target) {
            self.note(name, "It is a link that leads out of the archive, so it was left out");
        } else if let Some(msg) = self.only.as_ref().and_then(|o| o.no_link(&rel, &target)) {
            self.note(name, msg);
        } else {
            self.links.push((rel, target));
        }
        Ok(())
    }

    /// A second name for a file that came earlier.
    fn add_same(&mut self, name: &[u8], target: &[u8]) -> Result<(), Stop> {
        let Some(rel) = self.accept(name)? else { return Ok(()) };
        let old = inside(target).ok().flatten().map(|t| self.root.join(t));
        let Some(old) = old.filter(|o| fs::symlink_metadata(o).is_ok_and(|m| m.is_file())) else {
            if self.only.is_some() && !self.wanted(target) {
                self.lacks.insert(plain_name(target));
                return Ok(());
            }
            self.bad(name, "It is another name for a file that is not in the archive");
            return Ok(());
        };
        let made = rel.parent().map_or(Ok(()), |d| self.folder(d)).and_then(|()| {
            let to = ops::free_name(&self.root.join(&rel));
            match fs::hard_link(&old, &to) {
                Err(e) if e.kind() != io::ErrorKind::AlreadyExists => {
                    // No second names here, so it gets its own copy.
                    let mut from = File::open(&old)?;
                    let meta = from.metadata()?;
                    let mut f = Own::inside(&self.copies, &to, meta.mode() & 0o777)?;
                    io::copy(&mut from, &mut f)?;
                    f.end(|f| set_time(f, Some(meta.mtime())))
                }
                r => r.and_then(|()| self.mine(&to)),
            }?;
            self.placed(&rel, &to);
            Ok(())
        });
        match made {
            Err(e) if ops::is_full(&e) => Err(self.full()),
            Err(e) => {
                self.note(name, ops::explain(&e));
                Ok(())
            }
            Ok(()) => Ok(()),
        }
    }

    /// Write one file. An error here concerns only this file; what ends all of
    /// it comes back as [`Stop`]. `false` if its data could not be read.
    fn add_file(&mut self, name: &[u8], about: About, data: &mut dyn Read) -> Result<bool, Stop> {
        self.last = None;
        let Some(rel) = self.accept(name)? else { return Ok(true) };
        self.progress.say(&self.archive.join(&rel));
        if let Err(e) = rel.parent().map_or(Ok(()), |d| self.folder(d)) {
            if ops::is_full(&e) {
                return Err(self.full());
            }
            self.note(name, ops::explain(&e));
            return Ok(true);
        }
        let mode = about.mode.map_or(0o666, |m| m & 0o777);
        let mut to = self.root.join(&rel);
        let made = (0..100).find_map(|_| {
            match Own::inside(&self.copies, &to, mode) {
                // The same name twice: keep both.
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    to = ops::free_name(&to);
                    None
                }
                r => Some(r),
            }
        });
        let mut f = match made {
            Some(Ok(f)) => f,
            Some(Err(e)) if ops::is_full(&e) => return Err(self.full()),
            Some(Err(e)) => {
                self.note(name, ops::explain(&e));
                return Ok(true);
            }
            None => {
                self.note(name, "Its name is used too often in the archive");
                return Ok(true);
            }
        };
        let mut buf = std::mem::take(&mut self.buf);
        let r = self.pour(&mut f, data, &mut buf);
        self.buf = buf;
        let short = match r {
            Ok(n) if about.size.is_none_or(|s| s == n) => None,
            Ok(_) => Some("The archive ends too early. It may not have been downloaded completely".into()),
            Err(Poured::Stop(s)) => return Err(s),
            Err(Poured::Write(e)) if ops::is_full(&e) => return Err(self.full()),
            Err(Poured::Write(e)) => {
                drop(f);
                self.note(name, ops::why(&e));
                self.discard(&to);
                return Ok(true);
            }
            Err(Poured::Read(e)) => Some(damaged(&e)),
        };
        if let Some(msg) = short {
            drop(f);
            self.bad(name, msg);
            self.discard(&to);
            return Ok(false);
        }
        if let Err(e) = f.end(|f| set_time(f, about.modified)) {
            self.bad(name, ops::why(&e));
            self.discard(&to);
            return Ok(true);
        }
        self.placed(&rel, &to);
        self.last = Some(to);
        Ok(true)
    }

    fn pour(&mut self, f: &mut Own, data: &mut dyn Read, buf: &mut Vec<u8>) -> Result<u64, Poured> {
        buf.resize(128 << 10, 0);
        let mut n = 0;
        loop {
            let k = match data.read(buf) {
                Ok(0) => return Ok(n),
                Ok(k) => k,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if stopped(&e) => return Err(Poured::Stop(Stop::Cancelled)),
                Err(e) => return Err(Poured::Read(e)),
            };
            if self.progress.cancelled() {
                return Err(Poured::Stop(Stop::Cancelled));
            }
            self.guard(k as u64).map_err(Poured::Stop)?;
            f.write_all(&buf[..k]).map_err(Poured::Write)?;
            n += k as u64;
        }
    }

    /// The file written last turned out to be bad.
    fn drop_last(&mut self) {
        if let Some(p) = self.last.take() {
            let name = p.strip_prefix(&self.root).unwrap_or(&p).as_os_str().as_bytes().to_vec();
            self.bad(&name, "It is damaged in the archive");
            self.discard(&p);
        }
    }

    // ---------------------------------------------------------------- formats

    fn zip(&mut self, meter: Meter<'_>, password: Option<&Secret>) -> Result<(), Stop> {
        use zip::result::ZipError;
        let broken = |e: ZipError| match e {
            ZipError::Io(e) if stopped(&e) => Stop::Cancelled,
            ZipError::Io(e) if e.raw_os_error().is_some() => Stop::Failed(ops::why(&e), false),
            _ => Stop::Failed(
                "This archive is damaged or was not downloaded completely. Nothing was unpacked".into(),
                false,
            ),
        };
        let mut z = zip::ZipArchive::new(io::BufReader::with_capacity(128 << 10, meter)).map_err(broken)?;
        let mut need = 0u64;
        let mut locked: Option<(u64, usize)> = None;
        let mut chosen = Vec::new();
        for i in 0..z.len() {
            let e = z.by_index_data(i).map_err(broken)?;
            let name = zip_name(&e);
            if !self.wanted(&name) {
                continue;
            }
            chosen.push((i, name));
            need = need.saturating_add(e.size());
            if e.encrypted() && locked.is_none_or(|l| e.size() < l.0) {
                locked = Some((e.size(), i));
            }
        }
        self.room_for(need)?;
        if let Some((size, i)) = locked {
            let Some(pw) = password else { return Err(Stop::Password) };
            // Try it on the smallest file. The older way to lock a ZIP lets one
            // wrong password in 256 pass until the contents are checked.
            match z.by_index_with_options(i, zip::ZipReadOptions::new().password(Some(pw.0.as_bytes()))) {
                Ok(mut f) if size < 64 << 20 => match io::copy(&mut f, &mut io::sink()) {
                    Err(e) if stopped(&e) => return Err(Stop::Cancelled),
                    // Said when its turn comes: no password would help.
                    Err(e) if e.kind() == io::ErrorKind::Unsupported => {}
                    Err(_) => return Err(Stop::Password),
                    Ok(_) => {}
                },
                Ok(_) => {}
                Err(ZipError::InvalidPassword | ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED)) => {
                    return Err(Stop::Password);
                }
                Err(_) => {} // Said when its turn comes.
            }
        }
        for (i, name) in chosen {
            let mut o = zip::ZipReadOptions::new();
            if let Some(p) = password {
                o = o.password(Some(p.0.as_bytes()));
            }
            let mut f = match z.by_index_with_options(i, o) {
                Ok(f) => f,
                Err(ZipError::Io(e)) if stopped(&e) => return Err(Stop::Cancelled),
                Err(ZipError::InvalidPassword) => {
                    self.bad(&name, "It is locked with another password");
                    continue;
                }
                Err(ZipError::CompressionMethodNotSupported(_) | ZipError::UnsupportedArchive(_)) => {
                    self.bad(&name, UNKNOWN);
                    continue;
                }
                Err(_) => {
                    self.bad(&name, "It is damaged in the archive");
                    continue;
                }
            };
            let stamp = f
                .extra_data_fields()
                .find_map(|x| if let zip::ExtraField::ExtendedTimestamp(t) = x { t.mod_time() } else { None });
            let about = About {
                mode: f.unix_mode(),
                modified: stamp.map(|t| i64::from(t as i32)).or_else(|| f.last_modified().and_then(super::from_clock)),
                size: Some(f.size()),
            };
            match about.mode.map(|m| m & libc::S_IFMT) {
                // Not `is_dir`: that also takes a backslash at the end for a sign.
                Some(libc::S_IFDIR) => self.add_folder(&name, about)?,
                _ if name.ends_with(b"/") => self.add_folder(&name, about)?,
                Some(libc::S_IFLNK) => {
                    let mut to = Vec::new();
                    match (&mut f).take(4097).read_to_end(&mut to) {
                        Ok(n) if n <= 4096 => self.add_link(&name, &to)?,
                        Err(e) if stopped(&e) => return Err(Stop::Cancelled),
                        _ => self.bad(&name, "It is damaged in the archive"),
                    }
                }
                Some(0 | libc::S_IFREG) | None => drop(self.add_file(&name, about, &mut f)?),
                Some(_) => self.note(&name, "It is a device or a pipe, not a file, so it was left out"),
            }
        }
        Ok(())
    }

    fn seven(&mut self, meter: Meter<'_>, password: Option<&Secret>) -> Result<(), Stop> {
        use sevenz_rust2::{ArchiveReader, EntryDecision as Go, Error, Password};
        let pw = password.map_or_else(Password::empty, |s| Password::new(&s.0));
        let stops = |e: &Error| matches!(e, Error::Io(e, _) | Error::MaybeBadPassword(e) if stopped(e));
        let mut z =
            match ArchiveReader::new_with_memory_limit(meter, pw, memory_limit() as usize) {
                Ok(z) => z,
                Err(e) if stops(&e) => return Err(Stop::Cancelled),
                Err(Error::PasswordRequired | Error::MaybeBadPassword(_)) => return Err(Stop::Password),
                // The list of names is locked as well, and this did not open it.
                Err(
                    Error::NextHeaderCrcMismatch | Error::ChecksumVerificationFailed | Error::BadTerminatedHeader(_),
                ) if password.is_some() => return Err(Stop::Password),
                Err(Error::MaxMemLimited { .. }) => {
                    return Err(Stop::Failed("It needs more memory than is free right now".into(), false));
                }
                Err(
                    Error::UnsupportedCompressionMethod(_)
                    | Error::Unsupported(_)
                    | Error::ExternalUnsupported
                    | Error::UnsupportedVersion { .. },
                ) => return self.external(password),
                Err(_) => {
                    return Err(Stop::Failed(
                        "This archive is damaged or was not downloaded completely. Nothing was unpacked".into(),
                        false,
                    ));
                }
            };
        let files = &z.archive().files;
        let chosen: Vec<usize> = (0..files.len()).filter(|i| self.wanted(files[*i].name().as_bytes())).collect();
        let all = chosen.len();
        let locked = chosen.iter().any(|i| z.archive().is_file_encrypted(*i));
        if locked && password.is_none() {
            return Err(Stop::Password);
        }
        self.room_for(chosen.iter().fold(0u64, |a, i| a.saturating_add(files[*i].size())))?;
        let past = if self.only.is_some() { past(z.archive(), &chosen) } else { HashSet::new() };
        let (mut stop, mut seen, mut good) = (None, 0usize, 0usize);
        let r = z.for_each_entries_with_decision(|e, data| {
            let name = e.name().as_bytes();
            if !self.wanted(name) {
                // Trouble from here on is not that of the file before.
                self.last = None;
                return Ok(if seen == all || self.progress.cancelled() {
                    Go::Stop
                } else if past.contains(e.name()) {
                    Go::SkipBlock
                } else {
                    Go::Continue
                });
            }
            seen += 1;
            // Rights of Linux are kept in the upper half, marked by one bit.
            let mode =
                (e.has_windows_attributes && e.windows_attributes & 0x8000 != 0).then_some(e.windows_attributes >> 16);
            let modified =
                e.has_last_modified_date.then(|| u64::from(e.last_modified_date) as i64 / 10_000_000 - 11_644_473_600);
            let about = About { mode, modified, size: Some(e.size()) };
            let r = match mode.map(|m| m & libc::S_IFMT) {
                _ if e.is_anti_item => Ok(true),
                _ if e.is_directory() => self.add_folder(name, about).map(|()| true),
                Some(libc::S_IFLNK) => {
                    let mut to = Vec::new();
                    match data.take(4097).read_to_end(&mut to) {
                        Ok(n) if n <= 4096 => self.add_link(name, &to).map(|()| true),
                        Err(e) if stopped(&e) => Err(Stop::Cancelled),
                        _ => {
                            self.bad(name, "It is damaged in the archive");
                            Ok(false)
                        }
                    }
                }
                Some(0 | libc::S_IFREG | libc::S_IFDIR) | None => self.add_file(name, about, data),
                Some(_) => {
                    self.note(name, "It is a device or a pipe, not a file, so it was left out");
                    Ok(true)
                }
            };
            Ok(match r {
                Ok(true) => {
                    good += usize::from(e.has_stream());
                    Go::Continue
                }
                // What follows in the same block is lost too.
                Ok(false) => Go::SkipBlock,
                Err(s) => {
                    stop = Some(s);
                    Go::Stop
                }
            })
        });
        if let Some(s) = stop {
            return Err(s);
        }
        if self.progress.cancelled() {
            return Err(Stop::Cancelled);
        }
        if let Err(e) = r {
            if stops(&e) {
                return Err(Stop::Cancelled);
            }
            if matches!(e, Error::MaxMemLimited { .. }) {
                return Err(Stop::Failed("It needs more memory than is free right now".into(), false));
            }
            if seen == 0 && matches!(e, Error::UnsupportedCompressionMethod(_) | Error::Unsupported(_)) {
                return self.external(password);
            }
            // The check at the end of a file came after it was written.
            if self.only.is_none() || self.last.is_some() {
                good = good.saturating_sub(1);
            }
            self.drop_last();
            self.damaged = true;
        }
        // With a wrong password everything looks damaged.
        if locked && good == 0 && self.damaged {
            return Err(Stop::Password);
        }
        if seen < all {
            let n = (all - seen) as u64;
            self.bad(
                self.archive.as_os_str().as_bytes(),
                format!(
                    "{} more could not be read, as the archive is damaged",
                    crate::core::fmt::plural(n, "item", "items")
                ),
            );
        }
        Ok(())
    }

    fn tar(&mut self, meter: Meter<'_>, stream: Stream) -> Result<(), Stop> {
        let lost = |me: &mut Self, e: &io::Error| {
            if stopped(e) {
                return Err(Stop::Cancelled);
            }
            let msg = if me.entries == 0 {
                damaged(e)
            } else {
                "The archive is damaged or ends too early. Something may be missing".into()
            };
            me.bad(me.archive.as_os_str().as_bytes(), msg);
            Ok(())
        };
        let d = match decoder(meter, stream) {
            Ok(d) => d,
            Err(e) => return lost(self, &e),
        };
        let mut t = tar::Archive::new(Ends { inner: d, reached: false });
        let entries = match t.entries() {
            Ok(e) => e,
            Err(e) => return lost(self, &e),
        };
        for e in entries {
            use tar::EntryType as T;
            let mut e = match e {
                Ok(e) => e,
                Err(e) => return lost(self, &e),
            };
            let name = e.path_bytes().into_owned();
            if !self.wanted(&name) {
                if self.progress.cancelled() {
                    return Err(Stop::Cancelled);
                }
                continue;
            }
            let h = e.header();
            let mut about = About {
                mode: h.mode().ok(),
                modified: h.mtime().ok().and_then(|t| i64::try_from(t).ok()),
                size: Some(e.size()),
            };
            let kind = h.entry_type();
            if kind == T::GNUSparse {
                about.size = h.as_gnu().and_then(|g| g.real_size().ok());
            }
            let sparse = e
                .pax_extensions()
                .ok()
                .flatten()
                .is_some_and(|mut x| x.any(|x| x.is_ok_and(|x| x.key_bytes().starts_with(b"GNU.sparse."))));
            match kind {
                _ if sparse => self.bad(&name, "It is stored with gaps in a way Platter does not know"),
                T::Directory => self.add_folder(&name, about)?,
                T::Symlink => {
                    let to = e.link_name_bytes().unwrap_or_default().into_owned();
                    self.add_link(&name, &to)?;
                }
                T::Link => {
                    let to = e.link_name_bytes().unwrap_or_default().into_owned();
                    self.add_same(&name, &to)?;
                }
                // Before there was a type for folders, a slash at the end said so.
                T::Regular if name.ends_with(b"/") => self.add_folder(&name, about)?,
                T::Regular | T::Continuous | T::GNUSparse => {
                    if !self.add_file(&name, about, &mut e)? {
                        return Ok(());
                    }
                }
                T::Char | T::Block | T::Fifo => {
                    self.note(&name, "It is a device or a pipe, not a file, so it was left out")
                }
                _ => {}
            }
        }
        // An empty block marks the end. If instead there was nothing more to
        // read, the archive has been cut off, and between two files that is the
        // only sign of it. Not so if it was compressed: that has an end of its own,
        // with a checksum, which has just been read. Some programs leave the empty
        // blocks out on purpose.
        let mut rest = t.into_inner();
        if rest.reached {
            if stream != Stream::Plain {
                return Ok(());
            }
            return lost(self, &io::ErrorKind::UnexpectedEof.into());
        }
        // What packed the archive has a checksum at the very end, which nobody
        // has looked at yet.
        match behind(&mut rest) {
            // Zeros or a signature behind the end harm nothing: gzip ignores
            // them as well.
            Err(e) if !(matches!(stream, Stream::Gz) && e.to_string().contains("gzip header")) => lost(self, &e),
            Ok(true) => {
                let msg = "There is another archive behind it in the same file. That one was not unpacked";
                self.bad(self.archive.as_os_str().as_bytes(), msg);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn single(&mut self, meter: Meter<'_>, stream: Stream) -> Result<(), Stop> {
        let modified = meter.file.metadata().ok().map(|m| m.mtime());
        let name = self.archive.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let name = stem(&name);
        match decoder(meter, stream) {
            Ok(mut d) => drop(self.add_file(name.as_bytes(), About { modified, ..About::default() }, &mut *d)?),
            Err(e) => self.bad(name.as_bytes(), damaged(&e)),
        }
        Ok(())
    }

    /// What another program will make in the folder. It does not tell what it has
    /// done when it is stopped, so this comes from the list in the archive.
    fn expect(&mut self, rar: bool) -> HashSet<PathBuf> {
        let c = super::list::Contents::default();
        let _ = super::list::read(self.archive, &c, || ());
        let mut list: Vec<(Vec<u8>, u64)> =
            sync::lock(&c.items).drain(..).map(|i| (i.name.into_bytes(), i.size)).collect();
        if list.is_empty() && rar {
            let path = std::path::absolute(self.archive).unwrap_or_else(|_| self.archive.into());
            list = super::list::names_in_rar(&path).into_iter().map(|n| (n, u64::MAX)).collect();
        }
        let mut all = HashMap::new();
        for (name, size) in list {
            let Ok(Some(p)) = inside(&name) else { continue };
            // Folders are not always listed.
            for up in p.ancestors().skip(1).filter(|u| !u.as_os_str().is_empty()) {
                all.entry(up.to_path_buf()).or_insert(0);
            }
            all.insert(p, size);
        }
        let names = all.keys().cloned().collect();
        self.copies.borrow_mut().expect(&self.root, all);
        names
    }

    /// The files that this program is writing right now. These have no date from
    /// the archive yet.
    fn at_work(&self, child: &Child) -> Vec<PathBuf> {
        let open = fs::read_dir(format!("/proc/{}/fd", child.id())).into_iter().flatten().flatten();
        open.filter_map(|e| fs::read_link(e.path()).ok()).filter(|p| p.starts_with(&self.root)).collect()
    }

    /// Let an installed program do it, in the same private folder.
    fn external(&mut self, password: Option<&Secret>) -> Result<(), Stop> {
        let rar = File::open(self.archive).and_then(|mut f| {
            let mut b = [0; 4];
            f.read_exact(&mut b).map(|()| &b == b"Rar!")
        });
        let seven = ["7z", "7zz", "7za"].map(|p| (p, vec!["x", "-y", "-bd", "-sccUTF-8", "-o."]));
        let mut tools: Vec<(&str, Vec<&str>)> = Vec::new();
        let rar = rar.unwrap_or(false);
        let names = self.only.as_ref().filter(|_| rar).map(names_for_unrar);
        let mut names = names.filter(|n| !n.is_empty());
        if rar {
            // Without links: `-ol-`. If it does not find the names, once more
            // without them.
            for _ in 0..1 + usize::from(names.is_some()) {
                tools.push(("unrar", vec!["x", "-y", "-o-", "-ol-", "-idq"]));
            }
        }
        // `unrar` would unpack all of it for some names, and 7z only what is chosen.
        let odd = rar && names.is_none() && self.only.as_ref().is_some_and(|o| !names_for_7z(o).is_empty());
        let first = seven.iter().position(|(p, _)| odd && knows_rar(p));
        let mut seven = Vec::from(seven);
        if let Some(k) = first {
            tools.insert(0, seven.remove(k));
        }
        tools.extend(seven);
        tools.push(("bsdtar", vec!["-x", "--no-same-owner", "--no-same-permissions", "-f"]));
        let path = std::path::absolute(self.archive).unwrap_or_else(|_| self.archive.into());
        let expected = self.expect(rar);
        for (program, args) in tools {
            let mut c = Command::new(program);
            c.args(&args).env("LC_ALL", "C.UTF-8").current_dir(&self.root);
            if program.starts_with('7') {
                c.args(self.only.as_ref().map(names_for_7z).unwrap_or_default());
            }
            if program == "bsdtar" {
                c.arg(&path)
            } else {
                c.arg("--").arg(&path)
            };
            if program == "unrar" {
                c.args(names.take().unwrap_or_default());
            }
            // The password goes in through the pipe: anybody on the computer
            // can read a command line.
            let r = proc::helper(c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()));
            let mut child = match r {
                Ok(c) => c,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(Stop::Failed(format!("{program} could not be started: {}", ops::why(&e)), false)),
            };
            if let Some(mut i) = child.stdin.take()
                && let Some(p) = password
            {
                let _ = writeln!(i, "{}", p.0);
            }
            let (tx, said) = std::sync::mpsc::channel();
            if let Some(mut e) = child.stderr.take() {
                let _ = sync::spawn("program", move || {
                    let mut s = Vec::new();
                    let _ = (&mut e).take(64 << 10).read_to_end(&mut s);
                    let _ = tx.send(String::from_utf8_lossy(&s).to_lowercase());
                    // Or it would wait for ever for someone to read on.
                    let _ = io::copy(&mut e, &mut io::sink());
                });
            }
            // How much it says is up to it, so progress is not known.
            self.progress.total_bytes.store(0, Relaxed);
            let mut free = drives::usage(&self.root).map(|u| u.free);
            let mut last = Vec::new();
            let status = loop {
                match child.try_wait() {
                    Ok(Some(s)) => break s,
                    Ok(None) => {}
                    Err(e) => return Err(Stop::Failed(ops::why(&e), false)),
                }
                std::thread::sleep(Duration::from_millis(40));
                // What it was at last, should it end in the middle of that.
                let half = self.at_work(&child);
                if !half.is_empty() {
                    last = half;
                }
                let now = drives::usage(&self.root).map(|u| u.free);
                self.unpacked = free.zip(now).map_or(0, |(a, b)| a.saturating_sub(b));
                let large = |n: u64| n > LARGE && n / SUSPICIOUS > self.packed;
                let mut suspicious = large(self.unpacked) && !self.large_ok;
                // Others write to this drive as well. So count before asking.
                if suspicious && let Some(n) = size_on_drive(&self.root) {
                    suspicious = large(n);
                    self.unpacked = n;
                    free = now.map(|now| now.saturating_add(n));
                }
                if self.progress.pause.load(Relaxed) || self.progress.cancel.load(Relaxed) || suspicious {
                    let _ = proc::signal(&child, rustix::process::Signal::STOP);
                    let r = if suspicious { self.ask_if_large() } else { Ok(()) };
                    if r.is_err() || self.progress.cancelled() {
                        let half = self.at_work(&child);
                        proc::end(child);
                        for p in half {
                            let _ = self.mine(&p);
                        }
                        return Err(Stop::Cancelled);
                    }
                    let _ = proc::signal(&child, rustix::process::Signal::CONT);
                }
            };
            if !status.success() {
                for p in last.iter().filter(|p| expected.contains(p.strip_prefix(&self.root).unwrap_or(p))) {
                    let _ = self.mine(p);
                }
            }
            // Something it has started may still hold on to the pipe.
            let said = said.recv_timeout(proc::SHORT).unwrap_or_default();
            if status.success() {
                return self.tidy(&expected);
            }
            let left_empty = fs::read_dir(&self.root).is_ok_and(|mut d| d.next().is_none());
            if said.contains("password")
                || (program == "unrar" && status.code() == Some(11))
                || (program.starts_with('7') && status.code() == Some(255) && left_empty)
            {
                return Err(Stop::Password);
            }
            if said.contains("no space left") || said.contains("write error") {
                return Err(self.full());
            }
            // Another program may know the format.
            if left_empty {
                continue;
            }
            self.tidy(&expected)?;
            self.bad(self.archive.as_os_str().as_bytes(), "The archive is damaged. Some of it could not be unpacked");
            return Ok(());
        }
        let msg = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("rar")) {
            "Platter needs another program to open RAR files. Install “unrar” or “7zip”, then try again. If one is installed, the archive is damaged"
        } else {
            "Platter cannot read this kind of archive by itself. Install “7zip”, then try again. If it is installed, the archive is damaged"
        };
        Err(Stop::Failed(msg.into(), false))
    }

    /// What another program unpacked follows our rules as well.
    fn tidy(&mut self, expected: &HashSet<PathBuf>) -> Result<(), Stop> {
        let mut todo = vec![self.root.clone()];
        while let Some(d) = todo.pop() {
            for e in fs::read_dir(&d).into_iter().flatten().flatten() {
                let p = e.path();
                let Ok(m) = fs::symlink_metadata(&p) else { continue };
                self.entries += 1;
                let rel = p.strip_prefix(&self.root).unwrap_or(&p).to_path_buf();
                let kind = m.file_type();
                if !expected.is_empty() && !expected.contains(&rel) {
                    // Not from the archive. Somebody else has put it there.
                    continue;
                }
                let name = plain_name(rel.as_os_str().as_bytes());
                if let Some(o) = &self.only {
                    if let Some(top) = o.chosen(&name) {
                        self.found.insert(top.into());
                        self.placed(&rel, &p);
                    } else {
                        // Goes away with the folder. Only what is in it counts.
                        if kind.is_dir() {
                            let _ = fs::set_permissions(&p, Permissions::from_mode(0o700));
                            todo.push(p);
                        } else if !kind.is_file() {
                            let _ = fs::remove_file(&p);
                        }
                        continue;
                    }
                }
                if kind.is_dir() {
                    let _ = fs::set_permissions(&p, Permissions::from_mode(m.mode() & 0o777 | 0o700));
                    todo.push(p);
                } else if kind.is_symlink() {
                    let why = match fs::read_link(&p) {
                        Ok(t) if stays_inside(&rel, &t) => self.only.as_ref().and_then(|o| o.no_link(&rel, &t)),
                        _ => Some("It is a link that leads out of the archive, so it was left out"),
                    };
                    if let Some(why) = why {
                        let _ = fs::remove_file(&p);
                        self.note(rel.as_os_str().as_bytes(), why);
                    }
                } else if !kind.is_file() {
                    let _ = fs::remove_file(&p);
                    self.note(rel.as_os_str().as_bytes(), "It is a device or a pipe, not a file, so it was left out");
                } else if m.mode() & 0o7000 != 0 {
                    let _ = fs::set_permissions(&p, Permissions::from_mode(m.mode() & 0o777));
                }
            }
        }
        Ok(())
    }

    fn room_for(&self, need: u64) -> Result<(), Stop> {
        ops::has_room(self.root.parent().unwrap_or(&self.root), need, 0).map_err(|m| Stop::Failed(m, true))
    }

    /// Links, and what can only be set when nothing is written any more.
    fn finish(&mut self) {
        for (rel, target) in std::mem::take(&mut self.links) {
            let to = ops::free_name(&self.root.join(&rel));
            let r = rel
                .parent()
                .map_or(Ok(()), |d| self.folder(d))
                .and_then(|()| std::os::unix::fs::symlink(&target, &to))
                .and_then(|()| self.mine(&to));
            if r.is_ok() {
                self.placed(&rel, &to);
            }
            if let Err(e) = r {
                self.note(rel.as_os_str().as_bytes(), format!("The link could not be made here: {}", ops::explain(&e)));
            }
        }
        // From the innermost one outwards.
        self.folders.sort_by_key(|f| std::cmp::Reverse(f.0.components().count()));
        for (rel, mode, modified) in std::mem::take(&mut self.folders) {
            let Ok(d) = File::open(self.root.join(&rel)) else { continue };
            set_time(&d, modified);
            if let Some(m) = mode {
                // Never locked against its new owner. `& now` keeps what the
                // umask has taken away.
                let now = d.metadata().map_or(0o777, |m| m.mode());
                let _ = d.set_permissions(Permissions::from_mode((m & now & 0o777) | 0o700));
            }
        }
    }
}

/// Names of what is not chosen and has nothing chosen behind it in its block, so
/// that the rest of the block need not be read.
fn past(a: &sevenz_rust2::Archive, chosen: &[usize]) -> HashSet<String> {
    let mut last: HashMap<usize, usize> = HashMap::new();
    for i in chosen {
        if let Some(Some(b)) = a.stream_map.file_block_index.get(*i) {
            last.insert(*b, *i);
        }
    }
    let (mut past, mut before) = (HashSet::new(), HashSet::new());
    for (i, f) in a.files.iter().enumerate() {
        if let Some(Some(b)) = a.stream_map.file_block_index.get(i) {
            let over = last.get(b).is_none_or(|l| i > *l);
            if over { &mut past } else { &mut before }.insert(f.name().to_string());
        }
    }
    // The same name can be there twice.
    past.retain(|n| !before.contains(n));
    past
}

/// Tell 7z what to unpack, so that it need not write the rest. Nothing if that
/// is not certain to work: then it unpacks all of it, and the rest is removed.
fn names_for_7z(only: &Only) -> Vec<String> {
    let all = || only.names.iter().chain(&only.also);
    let odd = |n: &String| n.is_empty() || n.contains([char::REPLACEMENT_CHARACTER, '\n', '\\']);
    if all().map(|n| n.len() + 8).sum::<usize>() > 32 << 10 || all().any(odd) {
        return Vec::new();
    }
    // `*` in a name is just a letter: `-spd`.
    ["-spd".to_string()].into_iter().chain(all().map(|n| format!("-i!{n}"))).collect()
}

/// How much room everything in a folder takes up. `None` if not all of it can be
/// looked at.
fn size_on_drive(top: &Path) -> Option<u64> {
    let mut n = 0u64;
    let mut todo = vec![top.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(&d).ok()? {
            // What it only had for a moment is gone again.
            let e = e.ok()?;
            let m = match e.metadata() {
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                r => r.ok()?,
            };
            n = n.saturating_add(m.blocks().saturating_mul(512));
            if m.is_dir() {
                todo.push(e.path());
            }
        }
    }
    Some(n)
}

/// Can this 7z unpack RAR? Many systems have it without that, and then it leaves
/// empty files behind.
fn knows_rar(program: &str) -> bool {
    let said = proc::run(Command::new(program).arg("i"), proc::SHORT);
    said.is_ok_and(|s| s.text().lines().any(|l| l.contains(" 40305 ") && l.trim_end().ends_with("Rar5")))
}

/// The same for `unrar`. It knows no way to say that `*` is just a letter.
fn names_for_unrar(only: &Only) -> Vec<String> {
    let all = || only.names.iter().chain(&only.also).map(|n| n.trim_end_matches('/'));
    let odd =
        |n: &str| n.is_empty() || n.starts_with('@') || n.contains([char::REPLACEMENT_CHARACTER, '\n', '\\', '*', '?']);
    if all().map(|n| n.len() + 8).sum::<usize>() > 32 << 10 || all().any(odd) {
        return Vec::new();
    }
    all().map(str::to_string).collect()
}

enum Poured {
    Read(io::Error),
    Write(io::Error),
    Stop(Stop),
}

fn set_time(f: &File, modified: Option<i64>) {
    use rustix::fs::{Timespec, Timestamps, UTIME_OMIT, futimens};
    if let Some(t) = modified {
        let omit = Timespec { tv_sec: 0, tv_nsec: UTIME_OMIT };
        let _ = futimens(f, &Timestamps { last_access: omit, last_modification: Timespec { tv_sec: t, tv_nsec: 0 } });
    }
}

/// Unpack archives into a folder. A single item goes there as it is, several
/// into a new folder with the name of the archive; `own_folder` asks for the
/// new folder in any case.
pub(in crate::core) fn unpack(
    items: Vec<PathBuf>,
    to: &Path,
    own_folder: bool,
    progress: &Progress,
    flush: bool,
) -> Outcome {
    let again = |items| Op::Unpack { items, to: to.into(), own_folder };
    each(items, None, to, own_folder, progress, flush, &again)
}

/// Take what has these names out of an archive. Each goes into the folder under
/// its own name, without the folders it was in.
pub(in crate::core) fn take_out(
    archive: PathBuf,
    names: Vec<String>,
    to: &Path,
    progress: &Progress,
    flush: bool,
) -> Outcome {
    let only = Only::new(&names);
    let again = |_| Op::TakeOut { archive: archive.clone(), names: names.clone(), to: to.into() };
    each(vec![archive.clone()], Some(&only), to, false, progress, flush, &again)
}

fn each(
    items: Vec<PathBuf>,
    only: Option<&Only>,
    to: &Path,
    own_folder: bool,
    progress: &Progress,
    flush: bool,
    again: &dyn Fn(Vec<PathBuf>) -> Op,
) -> Outcome {
    let mut out = Outcome::default();
    let mut undo = Undo { label: "Extract".into(), ..Undo::default() };
    let mut failed = Vec::new();
    let retry = |items: Vec<PathBuf>| (!items.is_empty()).then(|| Box::new(again(items)));
    if let Err(msg) = ops::can_write(to) {
        out.errors.push((to.into(), msg));
        out.again = retry(items);
        return out;
    }
    let total = items.iter().filter_map(|p| fs::metadata(p).ok()).map(|m| m.len()).sum();
    progress.total_bytes.store(total, Relaxed);
    progress.set(Phase::Working);
    // Opened before anything is written. A drive reports an error only once, and
    // to those who have been listening since before it.
    let drive = flush.then(|| File::open(to));
    let mut left = items.into_iter();
    while let Some(a) = left.next() {
        progress.say(&a);
        match one(&a, only, to, own_folder, progress, &mut out, &mut undo) {
            Ok(()) => {}
            Err(Stop::Cancelled) => {
                progress.cancel.store(true, Relaxed);
                out.cancelled = true;
                break;
            }
            // `one` asks for it, so this cannot come.
            Err(Stop::Password) => out.errors.push((a, "The password does not fit".into())),
            Err(Stop::Failed(msg, all)) => {
                out.errors.push((a.clone(), msg));
                failed.push(a);
                if all {
                    failed.extend(left.by_ref());
                }
            }
        }
    }
    out.again = retry(failed);
    if !undo.is_empty() {
        if let Some(d) = drive {
            progress.set(Phase::Flushing);
            if let Err(e) = d.and_then(|d| Ok(rustix::fs::syncfs(d)?)) {
                let msg = format!(
                    "The drive reported a write error: {}. Check what was unpacked, and keep the archive until then",
                    ops::why(&e)
                );
                out.errors.push((to.into(), msg));
            }
        }
        out.undo = Some(undo);
    }
    out
}

fn one(
    archive: &Path,
    only: Option<&Only>,
    to: &Path,
    own_folder: bool,
    progress: &Progress,
    out: &mut Outcome,
    undo: &mut Undo,
) -> Result<(), Stop> {
    let plain = |e: io::Error| Stop::Failed(ops::why(&e), false);
    let kind = match detect(archive).map_err(plain)? {
        Some(k) => k,
        None if fs::metadata(archive).is_ok_and(|m| m.len() == 0) => {
            return Err(Stop::Failed("This file is empty. It may not have been downloaded completely".into(), false));
        }
        None => return Err(Stop::Failed("This is not an archive, whatever its name says".into(), false)),
    };
    let begin = progress.done_bytes.load(Relaxed);
    let packed = fs::metadata(archive).map_err(plain)?.len();
    let mut password: Option<Secret> = None;
    // One compressed file has nothing to choose from, and its name is a guess.
    let mut only = only.filter(|_| !matches!(kind, Kind::Single(_))).cloned();
    let mut left = AGAIN;
    let mut u = loop {
        let mut u = Unpacker::new(archive, only.clone(), to, progress, packed)
            .map_err(|e| Stop::Failed(ops::explain(&e), true))?;
        progress.done_bytes.store(begin, Relaxed);
        let r = File::open(archive).map_err(plain).and_then(|file| {
            let meter = Meter { file, progress };
            match kind {
                Kind::Zip => u.zip(meter, password.as_ref()),
                Kind::SevenZ => u.seven(meter, password.as_ref()),
                Kind::Tar(s) => u.tar(meter, s),
                Kind::Single(s) => u.single(meter, s),
                Kind::Other => u.external(password.as_ref()),
            }
        });
        if let (Ok(()), Some(o), true) = (&r, &mut only, !u.lacks.is_empty() && left > 0) {
            // Once more, now with the files these are second names of.
            left -= 1;
            o.also.extend(u.lacks.drain());
            out.errors.extend(u.close());
            continue;
        }
        let Err(stop) = r else { break u };
        // Removed again, whatever happens.
        out.errors.extend(u.close());
        match stop {
            Stop::Password => {
                // Looking for the first locked file was not work that is done.
                progress.done_bytes.store(begin, Relaxed);
                match progress.ask(Question::Password { archive: archive.into(), wrong: password.is_some() }) {
                    Reply::Password(p) => password = Some(Secret(p)),
                    _ => return Err(Stop::Cancelled),
                }
            }
            s => return Err(s),
        }
    };
    drop(password);
    u.finish();
    // Reading the list of names again and again adds up to more than the size.
    progress.done_bytes.store(begin + u.packed, Relaxed);
    let r = if u.only.is_some() {
        deliver_chosen(&mut u, to, out, undo)
    } else {
        deliver(&mut u, to, own_folder, out, undo)
    };
    out.errors.extend(u.close());
    r
}

/// Give what was unpacked its place.
fn deliver(u: &mut Unpacker<'_>, to: &Path, own_folder: bool, out: &mut Outcome, undo: &mut Undo) -> Result<(), Stop> {
    let plain = |e: io::Error| Stop::Failed(ops::why(&e), false);
    let got: Vec<PathBuf> = fs::read_dir(&u.root).map_err(plain)?.flatten().map(|e| e.path()).collect();
    if got.is_empty() {
        if u.errors.is_empty() {
            return Err(Stop::Failed("There is nothing in this archive".into(), false));
        }
        out.errors.append(&mut u.errors);
        return Ok(());
    }
    let name = u.archive.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let name = stem(&name).to_string();
    let same = matches!(&got[..], [one] if one.is_dir() && one.file_name() == Some(OsStr::new(&name)));
    let new = if got.len() == 1 && !u.damaged && (!own_folder || same) {
        let one = got[0].clone();
        if own_folder { Deliver::Free(one, to.join(&name)) } else { Deliver::Ask(one) }
    } else {
        let name = if u.damaged { format!("{name} (incomplete)") } else { name };
        // The private folder itself, with the usual rights of a new one.
        let _ = fs::set_permissions(&u.root, Permissions::from_mode(0o777 & !umask()));
        Deliver::Free(u.root.clone(), to.join(name))
    };
    match new {
        Deliver::Free(from, want) => free(u, &from, &want, out, undo)?,
        Deliver::Ask(from) => ask(u, vec![from], to, Conflict::Ask, out, undo),
    }
    out.errors.append(&mut u.errors);
    Ok(())
}

/// Under this name, or the next one that is free.
fn free(u: &Unpacker<'_>, from: &Path, want: &Path, out: &mut Outcome, undo: &mut Undo) -> Result<(), Stop> {
    let id = if from == u.root { Ok(u.id) } else { Identity::at(from) };
    let (at, id) =
        id.and_then(|id| ops::publish(from, &id, want)).map_err(|e| Stop::Failed(ops::explain(&e), false))?;
    if from == u.root {
        u.copies.borrow_mut().over(from);
    }
    undo.made(at.clone(), id);
    out.results.push(at);
    Ok(())
}

/// Already on the right drive: only names change, and a name that is taken is
/// asked about like with any other move.
fn ask(u: &mut Unpacker<'_>, from: Vec<PathBuf>, to: &Path, rule: Conflict, out: &mut Outcome, undo: &mut Undo) {
    let pairs = from.into_iter().map(|f| (f, to.into())).collect();
    let mut r = ops::transfer(pairs, rule, true, u.progress, false, ops::Meant::new());
    if let Some(mut u) = r.undo.take() {
        for (_, at) in u.moved {
            let id = u.items.remove(&at);
            undo.made(at, id);
        }
        undo.trashed.extend(u.trashed);
    }
    out.results.append(&mut r.results);
    out.skipped += r.skipped;
    out.cancelled |= r.cancelled;
    u.errors.append(&mut r.errors);
}

/// The same for what was chosen, from wherever it was in the archive.
fn deliver_chosen(u: &mut Unpacker<'_>, to: &Path, out: &mut Outcome, undo: &mut Undo) -> Result<(), Stop> {
    if !u.damaged {
        let names = u.only.iter().flat_map(|o| &o.names);
        // Something in a chosen folder counts for the folder.
        let covered = |n: &str| u.only.as_ref().and_then(|o| o.chosen(n)).is_some_and(|t| u.found.contains(t));
        let mut gone: Vec<PathBuf> = names.filter(|n| !covered(n)).map(PathBuf::from).collect();
        gone.sort();
        u.errors.extend(gone.into_iter().map(|n| (n, "It could not be found in the archive".into())));
    }
    // First, as each new name a file gets shows on its other names, too.
    for p in u.only.iter().flat_map(|o| &o.also).map(PathBuf::from).collect::<Vec<_>>() {
        if !u.tops.iter().any(|t| p.starts_with(t)) && inside(p.as_os_str().as_bytes()).is_ok() {
            u.discard(&u.root.join(p));
        }
    }
    let (mut first, mut same, mut taken) = (Vec::new(), Vec::new(), HashSet::new());
    for rel in std::mem::take(&mut u.tops) {
        let from = u.root.join(&rel);
        let (Ok(m), Some(name)) = (fs::symlink_metadata(&from), rel.file_name()) else { continue };
        if u.damaged && m.is_dir() {
            let mut name = name.to_os_string();
            name.push(" (incomplete)");
            free(u, &from, &to.join(name), out, undo)?;
        } else if taken.insert(name.to_os_string()) {
            first.push(from);
        } else {
            // Two of the chosen ones have this name. Nobody has to decide.
            same.push(from);
        }
    }
    for (from, rule) in [(first, Conflict::Ask), (same, Conflict::KeepBoth)] {
        if !from.is_empty() && !out.cancelled {
            ask(u, from, to, rule, out, undo);
        }
    }
    out.errors.append(&mut u.errors);
    Ok(())
}

/// Knows whether everything has been read.
struct Ends<R> {
    inner: R,
    reached: bool,
}

impl<R: Read> Read for Ends<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.reached |= n == 0 && !buf.is_empty();
        Ok(n)
    }
}

/// Read what is behind the end of a TAR archive. Is that another one?
fn behind(r: &mut impl Read) -> io::Result<bool> {
    let mut b = [0u8; 512];
    loop {
        let mut n = 0;
        while n < b.len() {
            match r.read(&mut b[n..]) {
                Ok(0) => return Ok(false),
                Ok(k) => n += k,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        if b.iter().any(|b| *b != 0) {
            // The start of a file in an archive has a sum of itself in it.
            let sum: u32 =
                b.iter().enumerate().map(|(i, b)| if (148..156).contains(&i) { 32 } else { *b as u32 }).sum();
            let another = tar::Header::from_byte_slice(&b).cksum().is_ok_and(|c| c == sum);
            return io::copy(r, &mut io::sink()).map(|_| another);
        }
    }
}

enum Deliver {
    /// Under this name, or the next one that is free.
    Free(PathBuf, PathBuf),
    /// Under its own name, asking if that is taken.
    Ask(PathBuf),
}

/// The rights new files do not get. There is no call that only reads it.
fn umask() -> u32 {
    fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find_map(|l| u32::from_str_radix(l.strip_prefix("Umask:")?.trim(), 8).ok()))
        .unwrap_or(0o022)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_never_lead_out() {
        let ok = |s: &str, want: &str| assert_eq!(inside(s.as_bytes()), Ok(Some(want.into())), "{s}");
        ok("a/b", "a/b");
        ok("/etc/passwd", "etc/passwd");
        ok("./a//b/", "a/b");
        ok("...", "...");
        assert_eq!(inside(b"./"), Ok(None));
        for bad in ["..", "a/../../b", "../x", "a/..", "/../x", "a\0b"] {
            assert!(inside(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    fn unpacker<'a>(to: &Path, progress: &'a Progress) -> Unpacker<'a> {
        Unpacker::new(Path::new("/a.zip"), None, to, progress, 1000).unwrap()
    }

    /// A few bytes that become many gigabytes.
    #[test]
    fn asks_once_before_it_fills_the_drive() {
        use std::sync::atomic::AtomicU32;
        let d = tempfile::tempdir().unwrap();
        for (say, go) in [(Reply::GoOn, true), (Reply::Cancel, false)] {
            let asked = std::sync::Arc::new(AtomicU32::new(0));
            let (count, answer) = (asked.clone(), say.clone());
            let progress = Progress::default();
            *progress.answers.lock().unwrap() = Some(Box::new(move |q| {
                assert!(matches!(q, Question::Huge { packed: 1000, .. }), "{q:?}");
                count.fetch_add(1, Relaxed);
                answer.clone()
            }));
            let mut u = unpacker(d.path(), &progress);
            assert!(u.guard(LARGE).is_ok(), "large, but not yet suspicious");
            assert_eq!(asked.load(Relaxed), 0);
            assert_eq!(u.guard(1).is_ok(), go);
            assert_eq!(asked.load(Relaxed), 1);
            if go {
                assert!(u.guard(LARGE).is_ok());
                assert_eq!(asked.load(Relaxed), 1, "asked again");
            }
            // Well packed, but not suspicious: no question at all.
            let mut u = unpacker(d.path(), &progress);
            u.packed = LARGE / 100;
            assert!(u.guard(LARGE + 1).is_ok());
            // Millions of empty files are as bad.
            let mut u = unpacker(d.path(), &progress);
            u.entries = MANY;
            assert_eq!(u.accept(b"x").is_ok(), go);
        }
    }

    #[test]
    fn links_never_lead_out() {
        let t = |l: &str, to: &str| stays_inside(Path::new(l), Path::new(to));
        assert!(t("a", "b") && t("d/a", "../b") && t("d/e/a", "../../b/c") && t("a", "./b"));
        assert!(!t("a", "../b") && !t("a", "/etc/passwd") && !t("d/a", "../../b"));
        // `x` may itself be a link to here, so going up behind it is unsafe.
        assert!(!t("d/a", "x/../../b") && !t("a", "x/.."));
    }
}
