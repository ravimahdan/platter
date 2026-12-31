//! The Trash, as the freedesktop.org specification describes it, so items show
//! up in and can be restored from any other file manager.
//!
//! What is in the Trash is deleted without asking about each item. So it matters
//! that it is the Trash: a link in its place would pass off some other folder as
//! rubbish. Its folders are opened one inside the other and never through a
//! link, and what is listed, agreed to and deleted belongs to the folders that
//! were opened, not to whatever their paths lead to later.

use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rustix::fs::{CWD, Dir, Mode, OFlags, fstat, mkdirat, openat};
use rustix::io::Errno;

use super::aside::Asides;
use super::identity::{Identity, Seen, arrived, at, rename_this};
use super::listing::{Entry, Listing};
use super::ops::free_name;
use super::reach::{Folder, settle};

/// An item in the Trash.
#[derive(Clone, Debug, PartialEq)]
pub struct Trashed {
    pub original: PathBuf,
    /// Where it is now, inside a `files` folder.
    pub now: PathBuf,
    /// Which item that is. Not known if somebody was quicker.
    pub(super) id: Option<Identity>,
}

/// The Trash of the drive with the home folder.
pub fn home_trash() -> PathBuf {
    super::places::shared_data_dir().join("Trash")
}

fn uid() -> u32 {
    rustix::process::getuid().as_raw()
}

/// Is this a folder, and no link to one?
fn real(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

/// Trash folders on the home drive and every other mounted drive.
pub fn all_trashes(mounts: impl Iterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut v = vec![home_trash()];
    // One that is a link stays in this list, so that whoever opens it is told.
    v.retain(|p| std::fs::symlink_metadata(p.join("files")).is_ok());
    // A drive may come from anywhere. A link on it must not pass off some other
    // folder as the Trash, which is then emptied.
    for m in mounts {
        let shared = m.join(".Trash");
        let all = [(real(&m), m.join(format!(".Trash-{}", uid()))), (real(&shared), shared.join(uid().to_string()))];
        for (_, p) in all.into_iter().filter(|(ok, p)| *ok && real(p) && real(&p.join("files"))) {
            if !v.contains(&p) {
                v.push(p);
            }
        }
    }
    v
}

// ----------------------------------------------------------- its two folders

/// A Trash whose folders are open.
pub(super) struct Bin {
    root: PathBuf,
    files: OwnedFd,
    /// Which folder `files` is.
    id: Identity,
    /// Where the records are. Missing if nobody has ever made one.
    info: Option<OwnedFd>,
}

fn open_dir(dir: impl AsFd, name: impl rustix::path::Arg) -> rustix::io::Result<OwnedFd> {
    openat(dir, name, OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty())
}

fn not_real(p: &Path) -> io::Error {
    io::Error::other(format!(
        "“{}” is a link or something else than a folder, so it is not used as a Trash. Nothing in the place it leads to was touched",
        p.display()
    ))
}

impl Bin {
    /// Open one that is there.
    pub fn open(root: &Path) -> io::Result<Self> {
        let led = |p: &Path, e| match e {
            Errno::NOTDIR | Errno::LOOP => not_real(p),
            e => e.into(),
        };
        let top = open_dir(CWD, root).map_err(|e| led(root, e))?;
        let files = open_dir(&top, "files").map_err(|e| led(&root.join("files"), e))?;
        let info = match open_dir(&top, "info") {
            Err(Errno::NOENT) => None,
            r => Some(r.map_err(|e| led(&root.join("info"), e))?),
        };
        // Nor a folder from another drive that was mounted into it.
        let dev = fstat(&top)?.st_dev;
        for (d, n) in [(Some(&files), "files"), (info.as_ref(), "info")] {
            if d.is_some_and(|d| fstat(d).is_ok_and(|s| s.st_dev != dev)) {
                return Err(not_real(&root.join(n)));
            }
        }
        Ok(Self { root: root.into(), id: Identity::of_open(files.as_fd())?, files, info })
    }

    /// The same, and make what is missing.
    fn make(root: &Path) -> io::Result<Self> {
        private_dir(root)?;
        let top = open_dir(CWD, root).map_err(|e| match e {
            Errno::NOTDIR | Errno::LOOP => not_real(root),
            e => e.into(),
        })?;
        for n in ["files", "info"] {
            match mkdirat(&top, n, Mode::RWXU) {
                Ok(()) | Err(Errno::EXIST) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Self::open(root)
    }

    /// The Trash this folder with items belongs to, if it is certain that it is
    /// one: the one at home, or right below the top folder of a drive. That its
    /// path looks like one does not count.
    fn holding(files: &Path) -> Option<Self> {
        if files.file_name() != Some(OsStr::new("files")) {
            return None;
        }
        let root = files.parent()?;
        let b = Self::open(root).ok()?;
        let home = home_trash();
        let ours = real(&home) && Identity::at(&home).ok()?.same(&Identity::at(root).ok()?);
        (ours || of_drive(root)).then_some(b)
    }

    fn files_path(&self) -> PathBuf {
        self.root.join("files")
    }

    /// Everything that is in it now.
    fn names(&self) -> io::Result<Vec<OsString>> {
        let mut all = Vec::new();
        for e in Dir::read_from(&self.files)? {
            let e = e?;
            if !matches!(e.file_name().to_bytes(), b"." | b"..") {
                all.push(OsStr::from_bytes(e.file_name().to_bytes()).into());
            }
        }
        Ok(all)
    }

    /// What is written down about an item in it, and which file that is.
    fn read(&self, name: &OsStr) -> Option<(Info, Identity)> {
        let how = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).clone();
        let f = how.open(at(self.info.as_ref()?, &info_name(name))).ok()?;
        let m = f.metadata().ok()?;
        if !m.is_file() {
            return None;
        }
        let mut text = String::new();
        // A path has at most 4 KiB, of which each byte can take three.
        f.take(64 << 10).read_to_string(&mut text).ok()?;
        Some((parse_info(&text, &self.root)?, Identity::of(&m)))
    }

    /// Notes from before this moment about items that are not in it. Only those
    /// that say something about an item.
    fn orphans(&self, before: i64) -> Vec<(OsString, Identity)> {
        let Some(all) = self.info.as_ref().and_then(|i| Dir::read_from(i).ok()) else { return Vec::new() };
        let about = |e: rustix::fs::DirEntry| {
            let name = OsStr::from_bytes(e.file_name().to_bytes().strip_suffix(b".trashinfo")?).to_os_string();
            let there = rustix::fs::statat(&self.files, &name, rustix::fs::AtFlags::SYMLINK_NOFOLLOW);
            if name.is_empty() || !matches!(there, Err(Errno::NOENT)) {
                return None;
            }
            let id = self.read(&name)?.1;
            let m = std::fs::symlink_metadata(at(self.info.as_ref()?, &info_name(&name))).ok()?;
            (m.mtime().max(m.ctime()) < before).then_some((name, id))
        };
        all.filter_map(|e| about(e.ok()?)).collect()
    }

    /// Take away the record of something that has left the Trash. Only if it is
    /// the one that was read, and it still says something about an item.
    fn forget(&self, name: &OsStr, id: &Identity, asides: &mut Asides) -> io::Result<()> {
        let Some(info) = &self.info else { return Ok(()) };
        let within = Identity::of_open(info.as_fd())?;
        let p = self.root.join("info").join(info_name(name));
        match asides.take(&p, id, Some(&within)).and_then(|a| asides.remove(a)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            r => r,
        }
    }
}

/// Is this one of the two places for a Trash on a drive, right below its top?
fn of_drive(root: &Path) -> bool {
    let me = uid().to_string();
    let top = match (root.file_name().map(OsStr::as_bytes), root.parent()) {
        (Some(n), Some(d)) if n == format!(".Trash-{me}").as_bytes() => d,
        (Some(n), Some(d)) if n == me.as_bytes() && d.ends_with(".Trash") && real(d) => match d.parent() {
            Some(t) => t,
            None => return false,
        },
        _ => return false,
    };
    let Ok(top) = std::fs::canonicalize(top) else { return false };
    let dev = |p: &Path| std::fs::metadata(p).map(|m| m.dev()).ok();
    match top.parent() {
        None => true,
        Some(up) => dev(&top) != dev(up) || super::drives::mount_of(&top).is_some_and(|m| m.point == top),
    }
}

/// The record of an item that is about to be deleted out of a Trash.
pub(super) struct Record {
    bin: Rc<Bin>,
    name: OsString,
    id: Identity,
}

impl Record {
    /// The item is gone, so this goes as well.
    pub fn forget(self, asides: &mut Asides) -> io::Result<()> {
        self.bin.forget(&self.name, &self.id, asides)
    }
    pub fn path(&self) -> PathBuf {
        self.bin.root.join("info").join(info_name(&self.name))
    }
}

/// A note is written just before its item comes, and taken away just after it has
/// left. After so many seconds without one, there is none on its way.
const ON_ITS_WAY: i64 = 3_600;

/// Take away what is left in the Trash at home of work that was cut short. For
/// the start. The other drives have to wait until a Trash is emptied, as one that
/// does not answer would hold this up.
pub fn sweep() {
    Bins::of(&[]).sweep();
}

/// The Trash folders that a job works with.
#[derive(Default)]
pub(super) struct Bins {
    open: Vec<Rc<Bin>>,
    /// Folders that were looked at before.
    looked: std::collections::HashSet<PathBuf>,
}

impl Bins {
    /// Those of these drives and the one at home.
    pub fn of(drives: &[PathBuf]) -> Self {
        let all = all_trashes(drives.iter().cloned());
        let looked = all.iter().map(|t| t.join("files")).collect();
        Self { open: all.iter().filter_map(|t| Bin::open(t).ok()).map(Rc::new).collect(), looked }
    }

    /// Take away old notes about items that are not there. They stay if a program
    /// is killed while something goes to the Trash or comes back. A new one can
    /// belong to an item that is still on its way.
    pub fn sweep(&self) {
        let mut asides = Asides::default();
        for b in &self.open {
            for (name, id) in b.orphans(super::fmt::now() - ON_ITS_WAY) {
                if let Err(e) = b.forget(&name, &id, &mut asides) {
                    log::warn!("an old note in the Trash stays: {e}");
                }
            }
        }
    }

    fn holding(&self, s: &Seen) -> Option<Rc<Bin>> {
        let dir = s.path.parent()?;
        let is = match s.place() {
            Some(id) => *id,
            None => Identity::at(dir).ok()?,
        };
        self.open.iter().find(|b| b.files_path() == dir && is.is_open(b.files.as_fd()).unwrap_or(false)).cloned()
    }

    /// Was this seen in one of these, and not somewhere else that had the path
    /// of it at that time?
    pub fn hold(&self, s: &Seen) -> bool {
        s.place().is_some() && self.holding(s).is_some()
    }

    fn look(&mut self, dir: &Path) {
        if !self.looked.contains(dir) {
            self.looked.insert(dir.into());
            self.open.extend(Bin::holding(dir).map(Rc::new));
        }
    }

    /// Bind an item that was seen in one of these to the folder as it is open
    /// now. Taking items out of it can change what a drive says about it.
    pub fn bind(&mut self, s: Seen) -> Seen {
        if let Some(dir) = s.path.parent().filter(|_| s.place().is_some()) {
            self.look(dir);
        }
        match self.holding(&s).filter(|_| s.place().is_some()) {
            Some(b) => s.bound(b.id),
            None => s,
        }
    }

    /// The record of this item, if it is in a Trash and has one.
    pub fn record(&mut self, s: &Seen) -> Option<Record> {
        self.look(s.path.parent()?);
        let bin = self.holding(s)?;
        let name = s.path.file_name()?;
        let id = bin.read(name)?.1;
        Some(Record { bin, name: name.into(), id })
    }
}

/// One item that is shown in the Trash, as it is now. It counts only as long as
/// it is in this very folder.
pub fn seen(now: PathBuf) -> io::Result<Seen> {
    let root = now.parent().and_then(Path::parent).ok_or(io::ErrorKind::InvalidInput)?;
    let b = Bin::open(root)?;
    Seen::within(b.files.as_fd(), now)
}

/// Every single item in these Trash folders, as it is now, for deleting exactly
/// them. And what could not be looked at.
pub fn everything(trashes: &[PathBuf]) -> (Vec<Seen>, Vec<super::ops::Failure>) {
    let (mut all, mut errors) = (Vec::new(), Vec::new());
    // The same drive can be there twice, under two paths. What is in it is one
    // item for each name, though, also if two of these are the same file.
    // They stay open, as some drives only then keep the number of a folder.
    let mut known: Vec<Bin> = Vec::new();
    for t in trashes {
        let mut look = || -> io::Result<()> {
            let b = Bin::open(t)?;
            if known.iter().any(|k| k.id.same(&b.id)) {
                return Ok(());
            }
            known.push(b);
            let b = &known[known.len() - 1];
            for name in b.names()? {
                match Seen::within(b.files.as_fd(), b.files_path().join(name)) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    Err(_) => {}
                    Ok(s) => all.push(s),
                }
            }
            Ok(())
        };
        if let Err(e) = look() {
            errors.push((t.join("files"), super::ops::explain(&e)));
        }
    }
    (all, errors)
}

fn private_dir(p: &Path) -> io::Result<()> {
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(p)
}

/// The Trash folder for an item: moving there must not cross to another drive.
fn trash_for(item: &Path) -> io::Result<(PathBuf, Option<PathBuf>)> {
    let dev = std::fs::symlink_metadata(item)?.dev();
    let home = home_trash();
    private_dir(&home)?;
    if !real(&home) {
        return Err(not_real(&home));
    }
    if std::fs::metadata(&home)?.dev() == dev {
        return Ok((home, None));
    }
    // The top folder of the drive the item is on.
    let mut top =
        item.parent().ok_or_else(|| io::Error::other("This item cannot be moved to the Trash."))?.to_path_buf();
    while let Some(up) = top.parent() {
        if std::fs::metadata(up)?.dev() != dev {
            break;
        }
        top = up.to_path_buf();
    }
    // A shared `.Trash` is only safe with the sticky bit set and not a link.
    let shared = top.join(".Trash");
    if let Ok(m) = std::fs::symlink_metadata(&shared)
        && m.is_dir()
        && m.mode() & 0o1000 != 0
    {
        let mine = shared.join(uid().to_string());
        if private_dir(&mine).is_ok() && real(&mine) {
            return Ok((mine, Some(top)));
        }
    }
    let mine = top.join(format!(".Trash-{}", uid()));
    if std::fs::symlink_metadata(&mine).is_ok_and(|m| !m.is_dir()) {
        return Err(io::Error::other(
            "The Trash folder of this drive is not a real folder. Use Shift+Delete to remove the item for good",
        ));
    }
    private_dir(&mine).map_err(|e| {
        io::Error::new(e.kind(), "This drive has no Trash. Use Shift+Delete to remove the item for good.")
    })?;
    Ok((mine, Some(top)))
}

/// A path as it is written in a `.trashinfo` file or an address.
pub fn encode(path: &Path) -> String {
    let mut s = String::new();
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

/// The other way round. Broken escapes are left as they are.
pub fn decode(s: &str) -> PathBuf {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    PathBuf::from(OsString::from_vec(out))
}

fn info_name(name: &OsStr) -> OsString {
    let mut n = name.to_os_string();
    n.push(".trashinfo");
    n
}

/// Says that the path beside it had no links in it. If there is one on the way
/// back, somebody has put it there since. Others skip lines they do not know.
const PLAIN: &str = "X-Platter-NoLinks=1";

/// Move an item to the Trash of its own drive.
pub fn trash(item: &Path) -> io::Result<Trashed> {
    trash_this(item, &Identity::at(item)?)
}

/// The same, but only if it is this item.
pub(super) fn trash_this(item: &Path, id: &Identity) -> io::Result<Trashed> {
    let no = || io::Error::other("This item cannot be moved to the Trash.");
    let name = item.file_name().ok_or_else(no)?;
    // Where it really is, so that the way back does not depend on a link.
    let from = std::fs::canonicalize(item.parent().ok_or_else(no)?)?.join(name);
    let (dir, top) = trash_for(&from)?;
    let bin = Bin::make(&dir).map_err(|e| match top {
        Some(_) if e.raw_os_error().is_none() => io::Error::other(
            "The Trash folder of this drive is not a real folder. Use Shift+Delete to remove the item for good",
        ),
        _ => e,
    })?;
    let info_dir = bin.info.as_ref().ok_or(io::ErrorKind::NotFound)?;
    // On other drives the path is stored relative, so it survives a remount.
    let stored = match &top {
        Some(t) => from.strip_prefix(t).unwrap_or(&from),
        None => &from,
    };
    let date = super::fmt::iso(super::fmt::now());
    let text = format!("[Trash Info]\nPath={}\nDeletionDate={date}\n{PLAIN}\n", encode(stored));

    for n in 0..10_000 {
        let candidate = numbered(name, n);
        // Both by the folders that are open, whatever has their names by now.
        let info = at(info_dir, &info_name(&candidate));
        // Creating the info file first is what reserves the name.
        let mut f = match std::fs::OpenOptions::new().write(true).create_new(true).open(&info) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let done = f.write_all(text.as_bytes()).and_then(|()| rename_this(&from, &at(&bin.files, &candidate), id));
        match done {
            Ok(id) => return Ok(Trashed { original: item.into(), now: bin.files_path().join(&candidate), id }),
            Err(e) => {
                let _ = std::fs::remove_file(&info);
                if e.kind() != io::ErrorKind::AlreadyExists {
                    return Err(e);
                }
            }
        }
    }
    Err(io::Error::other("The Trash has too many items with this name."))
}

/// The name of something in the Trash. The note about it has the same name and
/// ten characters more, which must fit into the 255 bytes of a file name. So a
/// very long one is cut here; the note keeps all of it.
fn numbered(name: &OsStr, n: u32) -> OsString {
    let tail = if n == 0 { String::new() } else { format!(".{n}") };
    let b = name.as_bytes();
    let mut keep = b.len().min(255 - ".trashinfo".len() - tail.len());
    // Not in the middle of a letter.
    while keep < b.len() && keep > 0 && b[keep] & 0xC0 == 0x80 {
        keep -= 1;
    }
    let mut s = OsStr::from_bytes(&b[..keep]).to_os_string();
    s.push(tail);
    s
}

/// What is written down about an item in a `files` folder.
struct Info {
    path: PathBuf,
    date: i64,
    /// The path had no links in it.
    plain: bool,
    /// The top folder of its drive, if that is another one than the home folder's.
    top: Option<PathBuf>,
}

/// Open the Trash an item is in, and read what is written down about it there.
fn read_info(now: &Path) -> Option<(Bin, Info, Identity)> {
    let files = now.parent().filter(|d| d.file_name() == Some(OsStr::new("files")))?;
    let b = Bin::open(files.parent()?).ok()?;
    let (info, id) = b.read(now.file_name()?)?;
    Some((b, info, id))
}

fn parse_info(text: &str, trash: &Path) -> Option<Info> {
    if text.lines().find(|l| !l.trim().is_empty())?.trim() != "[Trash Info]" {
        return None;
    }
    let mut path = None;
    let mut date = None;
    let mut plain = false;
    for line in text.lines() {
        if let Some(p) = line.strip_prefix("Path=") {
            path.get_or_insert_with(|| decode(p.trim_end()));
        } else if let Some(d) = line.strip_prefix("DeletionDate=") {
            date.get_or_insert_with(|| parse_iso(d.trim()));
        } else {
            plain |= line.trim_end() == PLAIN;
        }
    }
    let mut path = path?;
    let mut top = None;
    if trash != home_trash() {
        // `<top>/.Trash-1000` or `<top>/.Trash/1000`
        let parent = trash.parent()?;
        let t = if parent.file_name() == Some(OsStr::new(".Trash")) { parent.parent()? } else { parent };
        path = t.join(path);
        // The drive may come from anywhere. What it says must not lead to a
        // place outside of it, such as the programs started at login.
        if !path.starts_with(t) {
            return None;
        }
        top = Some(t.to_path_buf());
    }
    let ok = path.is_absolute() && !path.components().any(|c| c == std::path::Component::ParentDir);
    ok.then_some(Info { path, date: date.unwrap_or(0), plain, top })
}

/// Original location and deletion date of an item in a `files` folder.
pub fn info(now: &Path) -> Option<(PathBuf, i64)> {
    read_info(now).map(|(_, i, _)| (i.path, i.date))
}

fn parse_iso(s: &str) -> i64 {
    let n: Vec<i32> = s.split(['-', 'T', ':']).filter_map(|p| p.parse().ok()).collect();
    if n.len() < 6 {
        return 0;
    }
    // SAFETY: mktime only reads and normalises the struct we pass it.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        tm.tm_year = n[0] - 1900;
        tm.tm_mon = n[1] - 1;
        tm.tm_mday = n[2];
        tm.tm_hour = n[3];
        tm.tm_min = n[4];
        tm.tm_sec = n[5];
        tm.tm_isdst = -1;
        libc::mktime(&mut tm) as i64
    }
}

/// Where an item in the Trash goes back to, without any links on the way. An
/// error if that is not where it was, or not on the same drive any more.
pub(super) fn way_back(now: &Path) -> io::Result<PathBuf> {
    let none = || io::Error::other("Where it was before is not recorded. Move it out of the Trash by hand");
    let (_, i, _) = read_info(now).ok_or_else(none)?;
    let (dir, name) = (i.path.parent().ok_or_else(none)?, i.path.file_name().ok_or_else(none)?);
    let dir = match &i.top {
        Some(top) if i.plain => std::fs::canonicalize(top)?.join(dir.strip_prefix(top).map_err(|_| none())?),
        Some(top) => settle(dir, Some(top))?,
        None if i.plain => dir.into(),
        None => settle(dir, None)?,
    };
    // Only looks. Nothing is made before all questions are answered.
    Folder::reach(&dir, Some(drive_of(now)?), false)?;
    Ok(dir.join(name))
}

/// The drive a Trash is on. Of its folder, as single files can say another one.
fn drive_of(now: &Path) -> io::Result<u64> {
    Ok(std::fs::metadata(now.parent().ok_or(io::ErrorKind::InvalidInput)?)?.dev())
}

/// Put an item back. If something else has taken its place, keep both.
pub fn restore(now: &Path) -> io::Result<Trashed> {
    let id = Identity::at(now)?;
    let to = restore_as(now, &way_back(now)?, &id)?;
    Ok(Trashed { id: arrived(&to, &id), original: to, now: now.to_path_buf() })
}

/// Take back that something was put into the Trash.
pub(super) fn restore_this(t: &Trashed) -> io::Result<PathBuf> {
    let id = t.id.ok_or_else(super::identity::changed)?;
    let way = way_back(&t.now)?;
    let at = restore_as(&t.now, &way, &id)?;
    // As it was called there, if that was through a link.
    Ok(if at == way { t.original.clone() } else { at })
}

/// Put an item somewhere, or under the next free name there. `to` is a path
/// without links, as `way_back` gives it.
pub(super) fn restore_as(now: &Path, to: &Path, id: &Identity) -> io::Result<PathBuf> {
    put_back(now, to, id, true)
}

/// Put something back that was only just moved away. Under its own name or not
/// at all.
pub(super) fn never_mind(t: &Trashed) -> io::Result<()> {
    let id = t.id.ok_or_else(super::identity::changed)?;
    put_back(&t.now, &way_back(&t.now)?, &id, false).map(drop)
}

fn put_back(now: &Path, to: &Path, id: &Identity, other_name: bool) -> io::Result<PathBuf> {
    let (dir, name) = (to.parent().zip(to.file_name())).ok_or(io::ErrorKind::InvalidInput)?;
    // The folder may have been deleted as well.
    let mut folder = Folder::reach(dir, Some(drive_of(now)?), true)?;
    let mut called = name.to_os_string();
    let record = read_info(now);
    let from = match &record {
        Some((b, _, _)) => at(&b.files, now.file_name().unwrap_or_default()),
        None => now.into(),
    };
    let mut r = Err(io::ErrorKind::AlreadyExists.into());
    for _ in 0..100 {
        r = rename_this(&from, &folder.path_of(&called), id);
        match &r {
            Ok(_) => {
                // It said where the item belongs, so it is the record of it.
                if let Some((b, _, id)) = &record
                    && let Err(e) = b.forget(now.file_name().unwrap_or_default(), id, &mut Asides::default())
                {
                    log::warn!("the record of something that left the Trash is still there: {e}");
                }
                return Ok(dir.join(called));
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && other_name => {
                called = free_name(&folder.path_of(name)).file_name().unwrap_or(name).into();
            }
            Err(_) => break,
        }
    }
    folder.unmake();
    match r {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
            Err(io::Error::other("The place it came from is on another drive now"))
        }
        r => r.map(|_| to.into()),
    }
}

/// Everything in all the Trash folders, under its original name.
pub fn list(trashes: &[PathBuf]) -> Listing {
    let start = std::time::Instant::now();
    let mut out = Listing { complete: true, ..Default::default() };
    let mut known: Vec<Identity> = Vec::new();
    let mut error = None;
    for t in trashes {
        let b = match Bin::open(t) {
            Ok(b) => b,
            Err(e) => {
                log::warn!("a Trash is not shown: {e}");
                error.get_or_insert_with(|| super::ops::explain(&e));
                continue;
            }
        };
        if known.iter().any(|k| k.same(&b.id)) {
            continue;
        }
        known.push(b.id);
        let l = super::listing::list(&b.files_path(), |_| {});
        // Listed by its path, which has to be that of the folder that is open.
        if !Identity::at(&b.files_path()).is_ok_and(|i| i.same(&b.id)) {
            error.get_or_insert_with(|| super::ops::explain(&super::identity::changed()));
            continue;
        }
        let at = out.dirs.len() as u32;
        out.dirs.extend(l.dirs.iter().cloned());
        for e in &l.entries {
            let mut e: Entry = e.clone();
            e.dir += at;
            if let Some((i, _)) = b.read(e.file_name()) {
                if let Some(n) = i.path.file_name() {
                    e.raw = Some(Box::from(e.file_name()));
                    e.name = n.to_string_lossy().into_owned().into_boxed_str();
                }
                e.mtime = i.date;
            }
            out.entries.push(e);
        }
    }
    // With other items there, it is said when the Trash is emptied.
    out.error = error.filter(|_| out.entries.is_empty());
    out.took = start.elapsed();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_encoding_round_trips() {
        for p in ["/home/me/a b%c.txt", "/ü/日本", "plain"] {
            assert_eq!(decode(&encode(Path::new(p))), PathBuf::from(p));
        }
        assert_eq!(encode(Path::new("/a b")), "/a%20b");
        assert_eq!(decode("100%"), PathBuf::from("100%"));
    }

    #[test]
    fn a_trash_is_more_than_its_path() {
        let d = tempfile::tempdir().unwrap();
        for t in ["Trash", &format!(".Trash-{}", uid())] {
            let t = d.path().join(t);
            std::fs::create_dir_all(t.join("files")).unwrap();
            assert!(Bin::open(&t).is_ok());
            // Neither at home nor at the top of a drive.
            assert!(Bin::holding(&t.join("files")).is_none(), "{t:?}");
        }
        assert!(Bin::holding(&d.path().join("no/files")).is_none());
    }

    #[test]
    fn never_through_a_link() {
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n);
        for n in ["docs/files", "docs/info", "a", "b/files"] {
            std::fs::create_dir_all(p(n)).unwrap();
        }
        let link = |to: &str, at: &str| std::os::unix::fs::symlink(p(to), p(at)).unwrap();
        link("docs", "whole");
        link("docs/files", "a/files");
        link("docs/info", "b/info");
        for t in ["whole", "a", "b"] {
            let e = Bin::open(&p(t)).map(drop).unwrap_err();
            assert!(e.to_string().contains("is a link"), "{t}: {e}");
            assert!(Bin::make(&p(t)).is_err());
            let (items, errors) = everything(&[p(t)]);
            assert!(items.is_empty() && errors.len() == 1, "{t}");
            assert!(list(&[p(t)]).error.is_some());
        }
        assert!(Bin::open(&p("docs")).is_ok());
    }

    #[test]
    fn finds_old_notes_without_an_item() {
        let d = tempfile::tempdir().unwrap();
        let b = Bin::make(&d.path().join("T")).unwrap();
        let info = b.root.join("info");
        let good = "[Trash Info]\nPath=x\nDeletionDate=2020-01-01T00:00:00\n";
        for (n, text) in [("gone", good), ("there", good), ("odd", "?")] {
            std::fs::write(info.join(format!("{n}.trashinfo")), text).unwrap();
        }
        std::fs::write(info.join("no note"), good).unwrap();
        std::fs::write(b.files_path().join("there"), "").unwrap();
        assert!(b.orphans(super::super::fmt::now() - ON_ITS_WAY).is_empty(), "they are new");
        let found = b.orphans(super::super::fmt::now() + 9);
        assert_eq!(found.iter().map(|o| &o.0).collect::<Vec<_>>(), ["gone"]);
        b.forget(&found[0].0, &found[0].1, &mut Asides::default()).unwrap();
        assert!(!info.join("gone.trashinfo").exists() && info.join("there.trashinfo").exists());
    }

    #[test]
    fn dates_round_trip() {
        let t = 1_780_000_000;
        assert_eq!(parse_iso(&super::super::fmt::iso(t)), t);
        assert_eq!(parse_iso("nonsense"), 0);
    }
}
