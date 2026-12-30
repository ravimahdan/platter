//! Which item a name stands for.
//!
//! A path says where something is, not what it is. Between a question and its
//! answer, or between doing something and taking it back, somebody else can put
//! another item there. So whatever has to be about one certain item remembers
//! this as well, and looks once more before it acts.

use std::ffi::OsStr;
use std::fs::{self, Metadata};
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use rustix::fs::{AtFlags, CWD, FileType, Mode, OFlags, StatxFlags, statx};

/// What makes an item this one and no other, however it is changed or renamed.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Identity {
    pub dev: u64,
    ino: u64,
    kind: u32,
    /// When it was made, in seconds and billionths. The number of a file is
    /// used again as soon as it is deleted; this tells the two apart. Not known
    /// on every drive.
    born: Option<(i64, u32)>,
}

const KIND: u32 = libc::S_IFMT;

impl Identity {
    pub fn of(m: &Metadata) -> Self {
        let born = m.created().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        Self {
            dev: m.dev(),
            ino: m.ino(),
            kind: m.mode() & KIND,
            born: born.map(|t| (t.as_secs() as i64, t.subsec_nanos())),
        }
    }

    /// What is there now. A link is the link, not what it points to.
    pub fn at(p: &Path) -> io::Result<Self> {
        Ok(Self::of(&fs::symlink_metadata(p)?))
    }

    /// The same by its name inside a folder that is open.
    pub(super) fn inside(dir: BorrowedFd<'_>, name: &OsStr) -> io::Result<Self> {
        let want = StatxFlags::BASIC_STATS | StatxFlags::BTIME;
        match statx(dir, name, AtFlags::SYMLINK_NOFOLLOW, want) {
            Ok(s) => Ok(Self::of_statx(&s)),
            // An old system, or a sandbox that does not know the call.
            Err(rustix::io::Errno::NOSYS | rustix::io::Errno::PERM) => {
                let s = rustix::fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
                Ok(Self { dev: s.st_dev, ino: s.st_ino, kind: s.st_mode & KIND, born: None })
            }
            Err(e) => Err(e.into()),
        }
    }

    /// A folder that is open, whatever its name is by now.
    pub(super) fn of_open(dir: BorrowedFd<'_>) -> io::Result<Self> {
        let want = StatxFlags::BASIC_STATS | StatxFlags::BTIME;
        match statx(dir, "", AtFlags::EMPTY_PATH, want) {
            Ok(s) => Ok(Self::of_statx(&s)),
            Err(_) => {
                let s = rustix::fs::fstat(dir)?;
                Ok(Self { dev: s.st_dev, ino: s.st_ino, kind: s.st_mode & KIND, born: None })
            }
        }
    }

    fn of_statx(s: &rustix::fs::Statx) -> Self {
        Self {
            dev: rustix::fs::makedev(s.stx_dev_major, s.stx_dev_minor),
            ino: s.stx_ino,
            kind: s.stx_mode as u32 & KIND,
            born: (s.stx_mask & StatxFlags::BTIME.bits() != 0 && s.stx_btime.tv_sec >= 0)
                .then_some((s.stx_btime.tv_sec, s.stx_btime.tv_nsec)),
        }
    }

    pub fn is_dir(&self) -> bool {
        FileType::from_raw_mode(self.kind) == FileType::Directory
    }

    /// Do both stand for the same item?
    pub fn same(&self, other: &Self) -> bool {
        self.dev == other.dev && self.same_but_for_the_drive(other)
    }

    /// The same, but the number of the drive does not count: it can be another
    /// one after a restart.
    fn same_but_for_the_drive(&self, other: &Self) -> bool {
        let born = match (self.born, other.born) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        };
        self.kind == other.kind && self.ino == other.ino && born
    }

    /// The same without the number of the drive.
    pub(super) fn anywhere(self) -> Self {
        Self { dev: 0, ..self }
    }

    /// Are both files, both folders, or both links?
    pub(super) fn same_sort(&self, other: &Self) -> bool {
        self.kind == other.kind
    }

    /// Is it this one that is open?
    fn is(&self, item: &OwnedFd) -> bool {
        Self::of_open(item.as_fd()).is_ok_and(|i| i.same(self))
    }

    /// Is it this folder that is open, or was it seen under another number, on a
    /// drive that makes them up?
    pub(super) fn is_open(&self, dir: BorrowedFd<'_>) -> io::Result<bool> {
        let now = Self::of_open(dir)?;
        let made_up = || rustix::fs::fstatfs(dir).is_ok_and(|s| matches!(s.f_type as u32, FAT | EXFAT));
        Ok(self.same(&now) || self.dev == now.dev && self.with_made_up(&now) && made_up())
    }

    /// Is it still this item that is found there? An error if nothing is.
    pub fn still_at(&self, p: &Path) -> io::Result<bool> {
        let now = Self::at(p)?;
        Ok(self.same(&now) || self.dev == now.dev && self.renumbered(&now, p))
    }

    /// The same for an item that was noted down before a restart.
    pub(super) fn left_at(&self, p: &Path) -> io::Result<bool> {
        let now = Self::at(p)?;
        Ok(self.same_but_for_the_drive(&now) || self.renumbered(&now, p))
    }

    /// FAT and exFAT have no numbers for files. The system makes them up, anew
    /// each time it has forgotten a file. The date it was made stays.
    fn renumbered(&self, now: &Self, p: &Path) -> bool {
        self.with_made_up(now) && rounds(p)
    }

    /// On such a drive one of the two is enough. No number is given to two of the
    /// files that the system knows. The date is kept to the hundredth of a second,
    /// but known better than that until the file is forgotten. And exFAT gives a
    /// folder a new one each time something in it gets another name.
    fn with_made_up(&self, now: &Self) -> bool {
        let born = |i: &Self| i.born.map(|(s, n)| (s, n / 10_000_000));
        self.kind == now.kind && (self.ino == now.ino || self.born.is_some() && born(self) == born(now))
    }

    /// As it is written down, and read again.
    pub(super) fn text(&self) -> String {
        let (s, n) = self.born.unwrap_or((-1, 0));
        format!("{} {} {} {s} {n}", self.dev, self.ino, self.kind)
    }

    pub(super) fn from_text(s: &str) -> Option<Self> {
        let mut n = s.split(' ');
        let mut next = || n.next()?.parse::<i128>().ok();
        let (dev, ino, kind) = (next()?.try_into().ok()?, next()?.try_into().ok()?, next()?.try_into().ok()?);
        let born: (i64, u32) = (next()?.try_into().ok()?, next()?.try_into().ok()?);
        Some(Self { dev, ino, kind, born: (born.0 >= 0).then_some(born) })
    }
}

/// What tells whether a file is still as it was. Whatever is done to it changes
/// the last of these, even if the date of its contents is put back.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Stamp {
    pub id: Identity,
    pub len: u64,
    written: (i64, i64),
    pub touched: (i64, i64),
}

impl Stamp {
    pub fn of(m: &Metadata) -> Self {
        Self {
            id: Identity::of(m),
            len: m.len(),
            written: (m.mtime(), m.mtime_nsec()),
            touched: (m.ctime(), m.ctime_nsec()),
        }
    }

    pub fn at(p: &Path) -> io::Result<Self> {
        Ok(Self::of(&fs::symlink_metadata(p)?))
    }

    /// The same contents, as far as size and date tell.
    pub fn alike(&self, now: &Self) -> bool {
        (self.len, self.written) == (now.len, now.written)
    }

    pub fn untouched(&self, now: &Self) -> bool {
        self.id.same(&now.id) && self.alike(now) && self.touched == now.touched
    }

    /// For drives that hear of a change from a server later, or round dates.
    pub fn roughly(&self, now: &Self) -> bool {
        self.id.same_sort(&now.id) && self.len == now.len && self.written.0.abs_diff(now.written.0) <= 2
    }

    /// Is this what is found at a place now? `was` can be from before a restart,
    /// so the number of the drive does not count.
    pub fn left_at(&self, p: &Path) -> io::Result<bool> {
        let now = Self::at(p)?;
        Ok(if self.id.same_but_for_the_drive(&now.id) && self.alike(&now) && self.touched == now.touched {
            true
        } else {
            !exact(p) && self.id.left_at(p)? && self.roughly(&now)
        })
    }

    pub fn written_after(&self, secs: i64) -> i64 {
        self.written.0 - secs
    }

    /// As it is written down, and read again.
    pub fn text(&self) -> String {
        let (w, t) = (self.written, self.touched);
        format!("{} {} {} {} {} {}", self.id.text(), self.len, w.0, w.1, t.0, t.1)
    }

    /// Also what comes behind it.
    pub fn from_text(s: &str) -> Option<(Self, Option<&str>)> {
        let id = Identity::from_text(s)?;
        let mut n = s.split(' ').skip(5);
        let len = n.next()?.parse().ok()?;
        let mut next = || n.next()?.parse::<i64>().ok();
        let (written, touched) = ((next()?, next()?), (next()?, next()?));
        Some((Self { id, len, written, touched }, n.next()))
    }
}

/// Said when something else is there now.
pub fn changed() -> io::Error {
    io::Error::other("Something else is there now, under the same name. It was left alone")
}

/// An item somebody has decided about, for example to delete it.
#[derive(Clone, PartialEq, Debug)]
pub struct Seen {
    pub path: PathBuf,
    id: Identity,
    /// The last change to it, or to its rights and names.
    touched: (i64, i64),
    /// The very folder it was seen in, where that matters.
    within: Option<Identity>,
}

impl Seen {
    pub fn at(path: PathBuf) -> io::Result<Self> {
        let m = fs::symlink_metadata(&path)?;
        Ok(Self { path, id: Identity::of(&m), touched: (m.ctime(), m.ctime_nsec()), within: None })
    }

    /// Something in a folder that is open. It then counts only as long as its
    /// path leads to this folder, and not to one that was put there instead.
    pub(super) fn within(dir: BorrowedFd<'_>, path: PathBuf) -> io::Result<Self> {
        let m = fs::symlink_metadata(at(dir, path.file_name().unwrap_or_default()))?;
        let within = Some(Identity::of_open(dir)?);
        Ok(Self { path, id: Identity::of(&m), touched: (m.ctime(), m.ctime_nsec()), within })
    }

    /// The same item in the same folder, as it is by now.
    pub(super) fn again(&self) -> io::Result<Self> {
        Ok(Self { within: self.within, ..Self::at(self.path.clone())? })
    }

    /// The folder it was seen in is this one, which is open and stays so.
    pub(super) fn bound(self, folder: Identity) -> Self {
        Self { within: Some(folder), ..self }
    }

    /// The folder it has to be in, if it was seen in a certain one.
    pub(super) fn place(&self) -> Option<&Identity> {
        self.within.as_ref()
    }

    pub fn id(&self) -> &Identity {
        &self.id
    }

    /// Is it certain that it is still this one? Where a drive does not say when
    /// an item was made, a new one can look like the old one. Then it must not
    /// have been touched at all.
    pub fn certain(&self) -> io::Result<bool> {
        if self.id.born.is_some() {
            return self.id.still_at(&self.path);
        }
        let m = fs::symlink_metadata(&self.path)?;
        Ok(self.id.same(&Identity::of(&m)) && self.touched == (m.ctime(), m.ctime_nsec()))
    }
}

const FAT: u32 = 0x4d44;
const EXFAT: u32 = 0x2011_bab0;

/// The sort of file system an item is on, as a number.
fn drive_sort(p: &Path) -> Option<u32> {
    // Not of the item itself, which may be a link to anywhere.
    let dir = p.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    rustix::fs::statfs(dir).ok().map(|s| s.f_type as u32)
}

/// Can what a drive says about its files be compared to the last detail? True
/// for those that are part of Linux and keep everything. Others round dates,
/// make up numbers, or hear of changes from a server some time later.
pub(super) fn exact(p: &Path) -> bool {
    const EXACT: [u32; 10] = [
        0xef53,      // ext2, ext3, ext4
        0x9123_683e, // Btrfs
        0x5846_5342, // XFS
        0xf2f5_2010, // F2FS
        0x0102_1994, // tmpfs
        0x2fc1_2fc1, // ZFS
        0xca45_1a4e, // bcachefs
        0x794c_7630, // overlayfs
        0x3153_464a, // JFS
        0x3434,      // NILFS
    ];
    drive_sort(p).is_some_and(|t| EXACT.contains(&t))
}

/// Drives that round dates and make up numbers, but only for what the system
/// has not looked at for a while.
pub(super) fn rounds(p: &Path) -> bool {
    matches!(drive_sort(p), Some(FAT | EXFAT))
}

/// Rename something that has to be this item, without ever replacing another.
/// If somebody has changed places with it at the last moment, that is undone.
///
/// Returns which item is there now. That is another one where a drive could
/// only do it by copying. `None` if somebody was quicker and nobody knows.
pub(super) fn rename_this(from: &Path, to: &Path, id: &Identity) -> io::Result<Option<Identity>> {
    if !id.still_at(from)? {
        return Err(changed());
    }
    let how = OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let item = rustix::fs::openat(CWD, from, how, Mode::empty()).ok();
    if let Some(copy) = super::ops::rename_or_copy(from, to)? {
        return Ok(Some(copy));
    }
    let now = arrived(to, id);
    if now.is_none() && Identity::at(to).is_ok() {
        // It got there, and somebody has put another one in its place since, as
        // programs do when they save. That one is where it belongs. The same if
        // it had a hidden name, which nobody else can have used.
        if super::unfinished::is_temp(from) || item.is_some_and(|i| id.is(&i) && got_to(&i, to)) {
            return Ok(None);
        }
        super::ops::rename_new(to, from)?;
        return Err(changed());
    }
    Ok(now)
}

/// Is this the name of an open item, or was it the last one it had?
fn got_to(item: &OwnedFd, to: &Path) -> bool {
    let look = || -> io::Result<bool> {
        let (dir, name) = parent_fd(to)?;
        let want = fs::read_link(itself(&dir))?.join(name).into_os_string();
        let is = fs::read_link(itself(item))?.into_os_string();
        let gone = [want.as_bytes(), b" (deleted)"].concat();
        Ok(is == want || is.as_bytes() == gone)
    };
    look().unwrap_or(false)
}

/// The identity of something that has just been put here, if it is certain that
/// nobody else was quicker. `before` is what it was where it came from.
pub(super) fn arrived(at: &Path, before: &Identity) -> Option<Identity> {
    let now = Identity::at(at).ok()?;
    // Some drives give an item another number with another name.
    (before.same(&now) || !exact(at) && before.kind == now.kind).then_some(now)
}

/// A path to something in an open folder. It stays right even if the folder gets
/// another name, or another one takes its place.
pub(super) fn at(dir: impl AsFd, name: &OsStr) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", dir.as_fd().as_raw_fd())).join(name)
}

/// A path to an open item itself. Nothing may come behind it: with a slash at the
/// end it only works for folders.
pub(super) fn itself(f: impl AsFd) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", f.as_fd().as_raw_fd()))
}

/// An item right below the current folder, or inside an open one.
pub(super) fn parent_fd(p: &Path) -> io::Result<(std::os::fd::OwnedFd, &OsStr)> {
    let name = p.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let dir = p.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let flags = rustix::fs::OFlags::PATH | rustix::fs::OFlags::DIRECTORY | rustix::fs::OFlags::CLOEXEC;
    Ok((rustix::fs::openat(CWD.as_fd(), dir, flags, rustix::fs::Mode::empty())?, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_file_with_the_old_name_is_another_one() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("f");
        fs::write(&f, "1").unwrap();
        let seen = Seen::at(f.clone()).unwrap();
        let id = *seen.id();
        assert!(id.still_at(&f).unwrap() && seen.certain().unwrap());
        // Renamed, edited, with other rights: still the same.
        let g = d.path().join("g");
        fs::rename(&f, &g).unwrap();
        fs::write(&g, "longer").unwrap();
        assert!(id.still_at(&g).unwrap());
        assert_eq!(id.still_at(&f).unwrap_err().kind(), io::ErrorKind::NotFound);
        // The system often gives the number of the old one to the new one.
        for _ in 0..50 {
            fs::remove_file(&g).unwrap();
            fs::write(&g, "1").unwrap();
            assert!(!id.still_at(&g).unwrap(), "taken for the old one");
        }
        fs::remove_file(&g).unwrap();
        fs::create_dir(&g).unwrap();
        assert!(!id.still_at(&g).unwrap());
    }

    #[test]
    fn without_a_date_of_birth_any_change_counts() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("f");
        fs::write(&f, "1").unwrap();
        let mut seen = Seen::at(f.clone()).unwrap();
        seen.id.born = None;
        assert!(seen.certain().unwrap());
        // The clock of the system goes in steps.
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&f, "2").unwrap();
        assert!(!seen.certain().unwrap());
    }

    #[test]
    fn where_an_item_got_to_can_be_told_from_itself() {
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n);
        fs::create_dir(p("dir")).unwrap();
        for n in ["a", "new", "other", "a (deleted)"] {
            fs::write(p(n), n).unwrap();
        }
        let how = OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let a = rustix::fs::openat(CWD, p("a"), how, Mode::empty()).unwrap();
        assert!(got_to(&a, &p("a")) && !got_to(&a, &p("b")) && !got_to(&a, &p("dir/a")));
        fs::rename(p("a"), p("dir/a")).unwrap();
        assert!(got_to(&a, &p("dir/a")) && !got_to(&a, &p("a")));
        // Somebody saves over it there.
        fs::rename(p("new"), p("dir/a")).unwrap();
        assert!(got_to(&a, &p("dir/a")) && !got_to(&a, &p("a")) && !got_to(&a, &p("other")));
        assert_eq!(fs::read_to_string(p("dir/a")).unwrap(), "new");
    }

    #[test]
    fn both_ways_of_looking_agree() {
        let d = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("nowhere", d.path().join("l")).unwrap();
        fs::write(d.path().join("f"), "").unwrap();
        for n in ["l", "f"] {
            let p = d.path().join(n);
            let (fd, name) = parent_fd(&p).unwrap();
            assert_eq!(Identity::inside(fd.as_fd(), name).unwrap(), Identity::at(&p).unwrap());
        }
        assert!(Identity::at(d.path()).unwrap().is_dir());
    }

    #[test]
    fn written_down_and_read_again() {
        let id = Identity { dev: u64::MAX, ino: 1 << 63, kind: libc::S_IFREG, born: Some((5, 6)) };
        assert_eq!(Identity::from_text(&id.text()), Some(id));
        let id = Identity { born: None, ..id };
        assert_eq!(Identity::from_text(&id.text()), Some(id));
        for bad in ["", "1 2 3", "1 2 3 4", "a b c d e", "-1 2 3 4 5"] {
            assert_eq!(Identity::from_text(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_rename_is_only_of_the_item_meant() {
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n);
        fs::write(p("a"), "a").unwrap();
        fs::write(p("b"), "b").unwrap();
        let a = Identity::at(&p("a")).unwrap();
        assert!(rename_this(&p("b"), &p("c"), &a).is_err());
        assert!(p("b").exists() && !p("c").exists());
        rename_this(&p("a"), &p("c"), &a).unwrap();
        assert_eq!(fs::read_to_string(p("c")).unwrap(), "a");
        assert_eq!(arrived(&p("c"), &a), Some(a));
        assert_eq!(arrived(&p("b"), &a), None);
    }
}
