//! Reading a folder, quickly.
//!
//! Names and types come from `getdents64` in one large buffer. Sizes and dates
//! need a `statx` per entry, which is spread over all cores. If those take
//! longer than a frame, the names are shown first and the rest follows.

use std::collections::HashMap;
use std::ffi::{CStr, OsStr};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rayon::prelude::*;
use rustix::fs::{AtFlags, FileType, Mode, OFlags, RawDir, StatxFlags, openat, statx};

use super::kinds::{Class, classify};

/// It is a symbolic link.
pub const LINK: u8 = 1;
/// It is a link to something that is not there.
pub const BROKEN: u8 = 2;
/// It is a device, a pipe or a socket.
pub const SPECIAL: u8 = 4;
/// Size and date have been read.
pub const META: u8 = 8;

/// One item of a folder.
#[derive(Clone, Debug)]
pub struct Entry {
    /// What to show. The same as the name on disk except for names that are
    /// not valid UTF-8 and for items in the Trash.
    pub name: Box<str>,
    /// The exact bytes on disk, when they differ from `name`.
    pub raw: Option<Box<OsStr>>,
    pub size: u64,
    /// Seconds since 1970; the deletion date for items in the Trash.
    pub mtime: i64,
    pub atime: i64,
    /// When it was made; 0 where the file system does not keep that.
    pub btime: i64,
    pub uid: u32,
    pub gid: u32,
    /// Index into [`Listing::dirs`].
    pub dir: u32,
    pub mode: u16,
    pub class: Class,
    pub flags: u8,
}

impl Entry {
    /// A folder, or a link to one.
    pub fn is_dir(&self) -> bool {
        self.class == Class::Folder
    }
    /// Its name begins with a dot.
    pub fn hidden(&self) -> bool {
        self.name.starts_with('.')
    }
    /// Is one of the flags set, such as [`LINK`]?
    pub fn has(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }
    /// The name on the disk, byte for byte.
    pub fn file_name(&self) -> &OsStr {
        self.raw.as_deref().unwrap_or_else(|| OsStr::new(&*self.name))
    }

    /// What the folder itself says about an item. The rest comes from
    /// [`Entry::stat`].
    pub fn from_bytes(name: &[u8], ty: FileType, dir: u32) -> Self {
        let (shown, raw) = match std::str::from_utf8(name) {
            Ok(s) => (Box::from(s), None),
            Err(_) => {
                (String::from_utf8_lossy(name).into_owned().into_boxed_str(), Some(Box::from(OsStr::from_bytes(name))))
            }
        };
        let (class, flags) = match ty {
            FileType::Directory => (Class::Folder, 0),
            FileType::RegularFile | FileType::Unknown => (classify(name), 0),
            FileType::Symlink => (classify(name), LINK),
            _ => (Class::Other, SPECIAL),
        };
        Self { name: shown, raw, size: 0, mtime: 0, atime: 0, btime: 0, uid: 0, gid: 0, dir, mode: 0, class, flags }
    }

    /// Fill in size, date and, for links, what they point to.
    pub fn stat(&mut self, dirfd: impl AsFd) {
        const WANT: StatxFlags = StatxFlags::TYPE
            .union(StatxFlags::MODE)
            .union(StatxFlags::SIZE)
            .union(StatxFlags::MTIME)
            .union(StatxFlags::ATIME)
            .union(StatxFlags::BTIME)
            .union(StatxFlags::UID)
            .union(StatxFlags::GID);
        // Accept cached attributes: on a network share this saves a round trip.
        let base = AtFlags::STATX_DONT_SYNC | AtFlags::NO_AUTOMOUNT;
        let fd = dirfd.as_fd();
        let name = self.file_name();
        let Ok(own) = statx(fd, name, base | AtFlags::SYMLINK_NOFOLLOW, WANT) else {
            self.flags |= META;
            return;
        };
        let mut st = own;
        let mut ty = FileType::from_raw_mode(own.stx_mode as _);
        if ty == FileType::Symlink {
            self.flags |= LINK;
            match statx(fd, self.file_name(), base, WANT) {
                Ok(target) => {
                    st = target;
                    ty = FileType::from_raw_mode(target.stx_mode as _);
                }
                Err(_) => self.flags |= BROKEN,
            }
        }
        if ty == FileType::Directory {
            self.class = Class::Folder;
        }
        self.size = st.stx_size;
        self.mtime = st.stx_mtime.tv_sec;
        self.atime = st.stx_atime.tv_sec;
        self.btime = st.stx_btime.tv_sec;
        self.uid = st.stx_uid;
        self.gid = st.stx_gid;
        self.mode = st.stx_mode;
        self.flags |= META;
    }
}

/// What is in a folder.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub dirs: Vec<PathBuf>,
    pub entries: Vec<Entry>,
    /// Sizes and dates are filled in.
    pub complete: bool,
    /// `dirs` after the first are folders opened in place, to be shown below
    /// their own row rather than mixed in.
    pub tree: bool,
    pub error: Option<String>,
    pub took: Duration,
}

impl Listing {
    /// The full path of an item.
    pub fn path_of(&self, i: usize) -> PathBuf {
        let e = &self.entries[i];
        self.dirs[e.dir as usize].join(e.file_name())
    }

    /// What an item is known by from one frame to the next: its path, in two parts.
    /// Its number belongs to another item once the folder has been read again, and
    /// a click at that moment would be for the wrong one.
    pub fn key_of(&self, i: u32) -> (&Path, &OsStr) {
        let e = &self.entries[i as usize];
        (&self.dirs[e.dir as usize], e.file_name())
    }

    /// How many opened folders this one is inside of.
    pub fn depth(&self, e: &Entry) -> usize {
        if !self.tree {
            return 0;
        }
        self.dirs[e.dir as usize].components().count().saturating_sub(self.dirs[0].components().count())
    }

    /// A folder that could not be read, with the reason.
    pub fn failed(path: &Path, e: &std::io::Error) -> Self {
        use std::io::ErrorKind::*;
        let why = match e.kind() {
            PermissionDenied => "You do not have permission to open this folder.".into(),
            NotFound => "This folder no longer exists.".into(),
            NotADirectory => "This is not a folder.".into(),
            _ => format!("This folder could not be read: {e}"),
        };
        Self { dirs: vec![path.into()], error: Some(why), complete: true, ..Default::default() }
    }
}

/// Open a folder to read it.
pub fn open_dir(path: &Path) -> std::io::Result<OwnedFd> {
    Ok(openat(
        rustix::fs::CWD,
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
    )?)
}

/// Call `f` with the name, type and inode of everything in an open folder.
pub fn for_each(fd: impl AsFd, buf: &mut Vec<u8>, mut f: impl FnMut(&CStr, FileType, u64)) -> std::io::Result<()> {
    buf.clear();
    let spare: &mut [MaybeUninit<u8>] = buf.spare_capacity_mut();
    let mut it = RawDir::new(fd, spare);
    while let Some(e) = it.next() {
        let e = e?;
        let name = e.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        f(name, e.file_type(), e.ino());
    }
    Ok(())
}

/// List a folder. `partial` is called with the names alone if reading the
/// details is going to take long enough to notice.
pub fn list(path: &Path, partial: impl FnOnce(Listing)) -> Listing {
    let start = Instant::now();
    let fd = match open_dir(path) {
        Ok(fd) => fd,
        Err(e) => return Listing::failed(path, &e),
    };
    let mut entries = Vec::with_capacity(256);
    let mut buf = Vec::with_capacity(256 * 1024);
    let read = for_each(&fd, &mut buf, |name, ty, _| entries.push(Entry::from_bytes(name.to_bytes(), ty, 0)));
    if let Err(e) = read
        && entries.is_empty()
    {
        return Listing::failed(path, &e);
    }

    // Time a small sample to predict the rest, rather than guess from a count:
    // the same folder is thousands of times slower on a cold hard disk.
    let sample = entries.len().min(64);
    let t = Instant::now();
    for e in &mut entries[..sample] {
        e.stat(&fd);
    }
    let per = t.elapsed() / sample.max(1) as u32;
    let rest = entries.len() - sample;
    if rest > 0 {
        let threads = rayon::current_num_threads() as u32;
        let left = per * rest as u32;
        if start.elapsed() + left / threads.min(8) > Duration::from_millis(12) {
            partial(Listing {
                dirs: vec![path.into()],
                entries: entries.clone(),
                took: start.elapsed(),
                ..Default::default()
            });
        }
        if left > Duration::from_micros(400) {
            entries[sample..].par_chunks_mut(128).for_each(|c| {
                for e in c {
                    e.stat(&fd);
                }
            });
        } else {
            for e in &mut entries[sample..] {
                e.stat(&fd);
            }
        }
    }
    Listing { dirs: vec![path.into()], entries, complete: true, took: start.elapsed(), ..Default::default() }
}

/// The same, with some of the folders inside it listed as well.
pub fn list_tree(path: &Path, open: &[PathBuf], partial: impl FnOnce(Listing)) -> Listing {
    let mut l = list(path, partial);
    let mut open: Vec<&PathBuf> = open.iter().filter(|p| p.starts_with(path) && *p != path).collect();
    // Sorted, a folder comes before everything inside it.
    open.sort_unstable();
    for p in open {
        if l.error.is_some() || !l.dirs.iter().any(|d| Some(d.as_path()) == p.parent()) {
            continue;
        }
        let dir = l.dirs.len() as u32;
        l.dirs.push(p.clone());
        l.entries.extend(list(p, |_| {}).entries.into_iter().map(|e| Entry { dir, ..e }));
        l.tree = true;
    }
    l
}

/// How many folders and how many files are in a folder, without their details.
pub fn count(path: &Path) -> std::io::Result<(u64, u64)> {
    let fd = open_dir(path)?;
    let (mut dirs, mut files) = (0, 0);
    for_each(&fd, &mut Vec::with_capacity(64 * 1024), |name, ty, _| {
        let is_dir = match ty {
            // Links count as what they lead to.
            FileType::Unknown | FileType::Symlink => statx(&fd, name, AtFlags::STATX_DONT_SYNC, StatxFlags::TYPE)
                .is_ok_and(|s| FileType::from_raw_mode(s.stx_mode as _) == FileType::Directory),
            t => t == FileType::Directory,
        };
        if is_dir { dirs += 1 } else { files += 1 }
    })?;
    Ok((dirs, files))
}

// ------------------------------------------------------------------- sorting

/// A column of the list, and what it can be sorted by.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortKey {
    Name,
    Size,
    Kind,
    Modified,
    Created,
    Accessed,
    Owner,
    Group,
    Mode,
    Folder,
}

impl SortKey {
    /// Every column there can be beside the name, in the order they are offered.
    pub const COLUMNS: [SortKey; 9] = [
        Self::Size,
        Self::Kind,
        Self::Modified,
        Self::Created,
        Self::Accessed,
        Self::Owner,
        Self::Group,
        Self::Mode,
        Self::Folder,
    ];

    /// The heading.
    pub fn title(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Size => "Size",
            Self::Kind => "Kind",
            Self::Modified => "Modified",
            Self::Created => "Created",
            Self::Accessed => "Last opened",
            Self::Owner => "Owner",
            Self::Group => "Group",
            Self::Mode => "Permissions",
            Self::Folder => "Folder",
        }
    }

    /// The word for it in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Size => "size",
            Self::Kind => "kind",
            Self::Modified => "modified",
            Self::Created => "created",
            Self::Accessed => "accessed",
            Self::Owner => "owner",
            Self::Group => "group",
            Self::Mode => "permissions",
            Self::Folder => "folder",
        }
    }

    /// The other way round from [`SortKey::id`].
    pub fn from_id(s: &str) -> Option<Self> {
        Self::COLUMNS.into_iter().chain([Self::Name]).find(|k| k.id() == s)
    }

    /// How wide the column is at first.
    pub fn width(self) -> f32 {
        match self {
            Self::Size => 88.0,
            Self::Kind => 160.0,
            Self::Modified | Self::Created | Self::Accessed => 178.0,
            Self::Owner | Self::Group => 96.0,
            Self::Mode => 104.0,
            Self::Folder | Self::Name => 240.0,
        }
    }

    /// Does it show a date?
    pub fn is_date(self) -> bool {
        matches!(self, Self::Modified | Self::Created | Self::Accessed)
    }

    /// Largest and newest first is what people are looking for.
    pub fn starts_descending(self) -> bool {
        matches!(self, Self::Size | Self::Modified | Self::Created | Self::Accessed)
    }
}

/// Compare names the way people do: case does not matter and "file 9" comes
/// before "file 10".
pub fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    let (x, y) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < x.len() && j < y.len() {
        let (c, d) = (x[i], y[j]);
        if c.is_ascii_digit() && d.is_ascii_digit() {
            let run = |s: &[u8], mut k: usize| {
                while k < s.len() && s[k] == b'0' {
                    k += 1;
                }
                let start = k;
                while k < s.len() && s[k].is_ascii_digit() {
                    k += 1;
                }
                (start, k)
            };
            let (si, ei) = run(x, i);
            let (sj, ej) = run(y, j);
            let ord = (ei - si).cmp(&(ej - sj)).then_with(|| x[si..ei].cmp(&y[sj..ej]));
            if ord != Equal {
                return ord;
            }
            i = ei;
            j = ej;
            continue;
        }
        if c.is_ascii() && d.is_ascii() {
            let (c, d) = (c.to_ascii_lowercase(), d.to_ascii_lowercase());
            if c != d {
                return c.cmp(&d);
            }
            i += 1;
            j += 1;
            continue;
        }
        // Past here is not plain ASCII: compare whole characters.
        let (mut p, mut q) = (a[i..].chars(), b[j..].chars());
        let (Some(c), Some(d)) = (p.next(), q.next()) else { break };
        if c != d {
            let ord = c.to_lowercase().cmp(d.to_lowercase());
            if ord != Equal {
                return ord;
            }
        }
        i += c.len_utf8();
        j += d.len_utf8();
    }
    (x.len() - i).cmp(&(y.len() - j)).then_with(|| x.cmp(y))
}

/// The rows to show, in order: hidden files and anything that does not match
/// the filter are left out, and folders come first.
pub fn arrange(
    l: &Listing,
    key: SortKey,
    descending: bool,
    hidden: bool,
    filter: &str,
    folder_sizes: &(dyn Fn(usize) -> Option<u64> + Sync),
) -> Vec<u32> {
    let entries = &l.entries;
    let needle = Needle::new(filter);
    let mut rows: Vec<u32> = (0..entries.len() as u32)
        .filter(|&i| {
            let e = &entries[i as usize];
            // In a tree a match can be inside something that does not match.
            (hidden || !e.hidden()) && (l.tree || needle.matches(&e.name))
        })
        .collect();

    // Looked up once per row, not once per comparison.
    let sizes: Vec<u64> = if key == SortKey::Size {
        (0..entries.len())
            .map(|i| if entries[i].is_dir() { folder_sizes(i).unwrap_or(0) } else { entries[i].size })
            .collect()
    } else {
        Vec::new()
    };
    let id = |e: &Entry| if key == SortKey::Group { e.gid } else { e.uid };
    let mut names: HashMap<u32, Arc<str>> = HashMap::new();
    if matches!(key, SortKey::Owner | SortKey::Group) {
        for e in entries {
            names.entry(id(e)).or_insert_with(|| {
                if key == SortKey::Group { super::users::group(e.gid) } else { super::users::user(e.uid) }
            });
        }
    }
    let cmp = |&a: &u32, &b: &u32| {
        let (x, y) = (&entries[a as usize], &entries[b as usize]);
        y.is_dir().cmp(&x.is_dir()).then_with(|| {
            let by_name = || natural(&x.name, &y.name);
            let ord = match key {
                SortKey::Name => by_name(),
                SortKey::Size => sizes[a as usize].cmp(&sizes[b as usize]).then_with(by_name),
                SortKey::Modified => x.mtime.cmp(&y.mtime).then_with(by_name),
                SortKey::Created => x.btime.cmp(&y.btime).then_with(by_name),
                SortKey::Accessed => x.atime.cmp(&y.atime).then_with(by_name),
                SortKey::Owner | SortKey::Group => natural(&names[&id(x)], &names[&id(y)]).then_with(by_name),
                SortKey::Mode => (x.mode & 0o7777).cmp(&(y.mode & 0o7777)).then_with(by_name),
                SortKey::Folder => l.dirs[x.dir as usize].cmp(&l.dirs[y.dir as usize]).then_with(by_name),
                SortKey::Kind => {
                    let ext = |e: &Entry| super::kinds::extension(e.name.as_bytes()).map(|s| s.to_ascii_lowercase());
                    (x.class as u8).cmp(&(y.class as u8)).then_with(|| ext(x).cmp(&ext(y))).then_with(by_name)
                }
            };
            let ord = if descending { ord.reverse() } else { ord };
            ord.then(a.cmp(&b))
        })
    };
    if rows.len() > 4000 {
        rows.par_sort_unstable_by(cmp)
    } else {
        rows.sort_unstable_by(cmp)
    }
    if l.tree { nest(l, &rows, &needle) } else { rows }
}

/// Put the contents of every opened folder right below it.
fn nest(l: &Listing, rows: &[u32], needle: &Needle) -> Vec<u32> {
    let mut inside: Vec<Vec<u32>> = vec![Vec::new(); l.dirs.len()];
    for &i in rows {
        inside[l.entries[i as usize].dir as usize].push(i);
    }
    let at: HashMap<&Path, usize> = l.dirs.iter().enumerate().map(|(i, d)| (d.as_path(), i)).collect();
    // By the folder it is in and its name, to not build a path for every row.
    let opened: HashMap<(usize, &OsStr), usize> = l
        .dirs
        .iter()
        .enumerate()
        .skip(1)
        .filter_map(|(i, d)| Some(((*at.get(d.parent()?)?, d.file_name()?), i)))
        .collect();
    fn add(
        dir: usize,
        l: &Listing,
        inside: &[Vec<u32>],
        opened: &HashMap<(usize, &OsStr), usize>,
        needle: &Needle,
        out: &mut Vec<u32>,
    ) {
        for &i in &inside[dir] {
            let e = &l.entries[i as usize];
            let start = out.len();
            out.push(i);
            if let Some(&d) = opened.get(&(dir, e.file_name())).filter(|_| e.is_dir()) {
                add(d, l, inside, opened, needle, out);
            }
            if out.len() == start + 1 && !needle.matches(&e.name) {
                out.pop();
            }
        }
    }
    let mut out = Vec::with_capacity(rows.len());
    add(0, l, &inside, &opened, needle, &mut out);
    out
}

/// A case-insensitive "contains all of these words" test.
pub struct Needle {
    words: Vec<Vec<u8>>,
}

impl Needle {
    /// Prepare a text to look for.
    pub fn new(text: &str) -> Self {
        Self { words: text.to_lowercase().split_whitespace().map(|w| w.as_bytes().to_vec()).collect() }
    }

    /// Matches everything.
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Is the text in this name, whatever the case?
    pub fn matches(&self, name: &str) -> bool {
        if self.words.is_empty() {
            return true;
        }
        if name.is_ascii() && name.len() <= 256 {
            let mut buf = [0u8; 256];
            let low = &mut buf[..name.len()];
            low.copy_from_slice(name.as_bytes());
            low.make_ascii_lowercase();
            return self.words.iter().all(|w| memchr::memmem::find(low, w).is_some());
        }
        let low = name.to_lowercase();
        self.words.iter().all(|w| memchr::memmem::find(low.as_bytes(), w).is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Ordering::*;

    #[test]
    fn natural_order() {
        assert_eq!(natural("file 9", "file 10"), Less);
        assert_eq!(natural("File 9", "file 9"), Less); // Same but for case: still a fixed order.
        assert_eq!(natural("a", "B"), Less);
        assert_eq!(natural("img007", "img7"), Less);
        assert_eq!(natural("img007", "img8"), Less);
        assert_eq!(natural("Émile", "émile2"), Less);
        assert_eq!(natural("99999999999999999999999", "100000000000000000000000"), Less);
        assert_eq!(natural("x", "x"), Equal);
    }

    #[test]
    fn natural_is_a_total_order() {
        let names = ["a1", "a01", "A1", "a001b", "a1b", "é", "É", "e", "", "0", "00", "日本", "a 2", "a10"];
        for a in names {
            for b in names {
                assert_eq!(natural(a, b), natural(b, a).reverse(), "{a:?} {b:?}");
                for c in names {
                    if natural(a, b) == Less && natural(b, c) == Less {
                        assert_eq!(natural(a, c), Less, "{a:?} {b:?} {c:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn lists_types_links_and_odd_names() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), b"hello").unwrap();
        std::fs::create_dir(d.path().join("sub")).unwrap();
        std::os::unix::fs::symlink("sub", d.path().join("to-dir")).unwrap();
        std::os::unix::fs::symlink("gone", d.path().join("broken")).unwrap();
        std::fs::write(d.path().join(OsStr::from_bytes(b"bad\xff.png")), b"").unwrap();
        let l = list(d.path(), |_| {});
        assert!(l.complete && l.error.is_none());
        assert_eq!(l.entries.len(), 5);
        let get = |n: &str| l.entries.iter().find(|e| &*e.name == n).unwrap();
        assert_eq!(get("a.txt").size, 5);
        assert!(get("sub").is_dir());
        assert!(get("to-dir").is_dir() && get("to-dir").has(LINK));
        assert!(get("broken").has(BROKEN));
        let odd = l.entries.iter().position(|e| e.raw.is_some()).unwrap();
        assert!(l.path_of(odd).exists());
    }

    #[test]
    fn large_folder_is_complete() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..5000 {
            std::fs::write(d.path().join(format!("f{i}")), b"x").unwrap();
        }
        let l = list(d.path(), |_| {});
        assert_eq!(l.entries.len(), 5000);
        assert!(l.entries.iter().all(|e| e.has(META) && e.size == 1));
        let rows = arrange(&l, SortKey::Name, false, false, "", &|_| None);
        assert_eq!(&*l.entries[rows[0] as usize].name, "f0");
        assert_eq!(&*l.entries[rows[4999] as usize].name, "f4999");
    }

    #[test]
    fn errors_are_reported() {
        assert!(list(Path::new("/no/such/place"), |_| {}).error.is_some());
    }

    #[test]
    fn arranging_filters_and_puts_folders_first() {
        let e = |n: &str, ty| Entry::from_bytes(n.as_bytes(), ty, 0);
        let v = vec![
            e("b.txt", FileType::RegularFile),
            e(".hidden", FileType::RegularFile),
            e("Zed", FileType::Directory),
            e("a.txt", FileType::RegularFile),
        ];
        let v = Listing { dirs: vec!["/".into()], entries: v, ..Default::default() };
        let names = |rows: Vec<u32>| rows.iter().map(|&i| v.entries[i as usize].name.to_string()).collect::<Vec<_>>();
        assert_eq!(names(arrange(&v, SortKey::Name, false, false, "", &|_| None)), ["Zed", "a.txt", "b.txt"]);
        assert_eq!(names(arrange(&v, SortKey::Name, true, false, "", &|_| None)), ["Zed", "b.txt", "a.txt"]);
        assert_eq!(names(arrange(&v, SortKey::Name, false, true, "TXT a", &|_| None)), ["a.txt"]);
    }

    #[test]
    fn opened_folders_are_shown_in_place() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s);
        std::fs::create_dir_all(p("b/deep/deeper")).unwrap();
        std::fs::create_dir_all(p("c/deep")).unwrap();
        for f in ["a.txt", "b/x.txt", "b/deep/y.txt", "c/hid.txt", "z.txt"] {
            std::fs::write(p(f), "").unwrap();
        }
        // One is gone, one is inside a folder that is not open.
        let open = [p("b/deep"), p("b"), p("gone"), p("c/deep")];
        let l = list_tree(d.path(), &open, |_| {});
        let names = |key, desc, filter: &str| {
            let rows = arrange(&l, key, desc, false, filter, &|_| None);
            rows.iter()
                .map(|&i| format!("{}{}", "-".repeat(l.depth(&l.entries[i as usize])), l.entries[i as usize].name))
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(names(SortKey::Name, false, ""), "b -deep --deeper --y.txt -x.txt c a.txt z.txt");
        assert_eq!(names(SortKey::Name, true, ""), "c b -deep --deeper --y.txt -x.txt z.txt a.txt");
        assert_eq!(names(SortKey::Name, false, "y.t"), "b -deep --y.txt");
        assert_eq!(count(&p("b")).unwrap(), (1, 1));
        // Nothing open: exactly what a plain listing gives.
        assert!(!list_tree(d.path(), &[], |_| {}).tree);
    }

    #[test]
    fn sorts_by_owner_and_date_made() {
        let e = |n: &str, uid, btime| Entry { uid, btime, ..Entry::from_bytes(n.as_bytes(), FileType::RegularFile, 0) };
        let l = Listing {
            dirs: vec!["/".into()],
            entries: vec![e("a", 0, 5), e("b", 4_000_000_001, 9), e("c", 0, 1)],
            ..Default::default()
        };
        let sorted = |k, d| arrange(&l, k, d, false, "", &|_| None);
        // By name; in the sandboxes that packages are built in, root has none.
        let root = &*crate::core::users::user(0) == "root";
        assert_eq!(sorted(SortKey::Owner, false), if root { [1, 0, 2] } else { [0, 2, 1] });
        assert_eq!(sorted(SortKey::Created, true), [1, 0, 2]);
        for k in SortKey::COLUMNS {
            assert_eq!(SortKey::from_id(k.id()), Some(k));
        }
    }
}
