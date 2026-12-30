//! Adds up what is using space. Every core walks a different part of the tree.
//!
//! Counts blocks really allocated, counts a hard-linked file once, and stays on
//! one file system, so the total agrees with `du -x`.

use super::sync::lock;
use std::cmp::Reverse;
use std::collections::HashSet;
use std::ffi::{CString, OsStr};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use rayon::prelude::*;
use rustix::fs::{AtFlags, FileType, Mode, OFlags, Statx, StatxFlags, openat, statx};

use super::kinds::{Class, classify};
use super::listing::{for_each, open_dir};

/// How many files to remember by name in each folder. The rest are summed.
const KEEP: usize = 48;

/// A large file.
#[derive(Debug)]
pub struct FileNode {
    pub name: Box<OsStr>,
    pub size: u64,
    pub class: Class,
}

/// A folder with everything below it added up.
#[derive(Debug, Default)]
pub struct Dir {
    pub name: Box<OsStr>,
    pub size: u64,
    pub files: u64,
    /// Bytes per entry of [`super::kinds::GROUPS`].
    pub groups: [u64; 6],
    /// Largest first.
    pub dirs: Vec<Dir>,
    /// The largest files directly inside, largest first.
    pub top: Vec<FileNode>,
    /// Number and total size of the files not in `top`.
    pub rest: (u64, u64),
    pub unreadable: bool,
}

impl Dir {
    /// Walk down by folder names.
    pub fn find(&self, rel: &[Box<OsStr>]) -> Option<&Dir> {
        rel.iter().try_fold(self, |d, name| d.dirs.iter().find(|c| c.name == *name))
    }
}

/// How far it is.
#[derive(Default)]
pub struct Progress {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    pub unreadable: AtomicU64,
    pub cancel: AtomicBool,
}

struct Ctx<'a> {
    progress: &'a Progress,
    dev: (u32, u32),
    links: [Mutex<HashSet<u64>>; 32],
}

const WANT: StatxFlags = StatxFlags::TYPE.union(StatxFlags::BLOCKS).union(StatxFlags::NLINK).union(StatxFlags::INO);

fn stat(fd: impl AsFd, name: &std::ffi::CStr) -> Option<Statx> {
    statx(fd, name, AtFlags::SYMLINK_NOFOLLOW | AtFlags::NO_AUTOMOUNT | AtFlags::STATX_DONT_SYNC, WANT).ok()
}

/// Scan a folder. `slow_seek` uses fewer threads, because a spinning disk gets
/// slower, not faster, when many readers pull its head around.
pub fn scan(path: &Path, slow_seek: bool, progress: &Progress) -> std::io::Result<Dir> {
    let fd = open_dir(path)?;
    let me = statx(&fd, c"", AtFlags::EMPTY_PATH, WANT)?;
    let ctx = Ctx { progress, dev: (me.stx_dev_major, me.stx_dev_minor), links: Default::default() };
    let pool = pool(slow_seek)?;
    let name: Box<OsStr> = Box::from(path.file_name().unwrap_or(path.as_os_str()));
    Ok(pool.install(|| walk(fd, name, me.stx_blocks * 512, 0, &ctx)))
}

/// Threads of its own for a long job, so that opening a folder meanwhile never
/// has to wait behind it.
pub(super) fn pool(slow_seek: bool) -> std::io::Result<rayon::ThreadPool> {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    rayon::ThreadPoolBuilder::new()
        .num_threads(if slow_seek { 4 } else { cores })
        .stack_size(16 << 20) // Only reserved, not used, unless folders nest very deeply.
        .thread_name(|i| format!("walk-{i}"))
        .build()
        .map_err(std::io::Error::other)
}

fn walk(fd: OwnedFd, name: Box<OsStr>, own: u64, depth: u32, ctx: &Ctx) -> Dir {
    thread_local!(static BUF: std::cell::RefCell<Vec<u8>> = std::cell::RefCell::new(Vec::with_capacity(64 * 1024)));

    let mut dir = Dir { name, size: own, ..Default::default() };
    if ctx.progress.cancel.load(Relaxed) {
        return dir;
    }
    let mut names: Vec<(u64, CString, FileType)> = Vec::new();
    let read = BUF.with_borrow_mut(|buf| for_each(&fd, buf, |n, ty, ino| names.push((ino, n.to_owned(), ty))));
    dir.unreadable = read.is_err();
    // Inode order is close to disk order, which matters a lot on a hard disk.
    names.sort_unstable_by_key(|n| n.0);

    let look = |(_, name, ty): &(u64, CString, FileType)| -> Option<(Statx, bool)> {
        let st = stat(&fd, name)?;
        let ty = if *ty == FileType::Unknown { FileType::from_raw_mode(st.stx_mode as _) } else { *ty };
        Some((st, ty == FileType::Directory))
    };
    let stats: Vec<Option<(Statx, bool)>> = if names.len() > 1024 {
        names.par_iter().with_min_len(128).map(look).collect()
    } else {
        names.iter().map(look).collect()
    };

    let mut subdirs: Vec<(CString, u64)> = Vec::new();
    let mut files: Vec<FileNode> = Vec::new();
    for ((ino, name, _), st) in names.into_iter().zip(stats) {
        let Some((st, is_dir)) = st else { continue };
        let size = st.stx_blocks * 512;
        if is_dir {
            if (st.stx_dev_major, st.stx_dev_minor) == ctx.dev {
                subdirs.push((name, size));
            }
            continue;
        }
        if st.stx_nlink > 1 && !lock(&ctx.links[(ino % 32) as usize]).insert(ino) {
            continue;
        }
        let class = classify(name.to_bytes());
        dir.size += size;
        dir.files += 1;
        dir.groups[class.group()] += size;
        files.push(FileNode { name: Box::from(OsStr::from_bytes(name.to_bytes())), size, class });
    }
    ctx.progress.files.fetch_add(dir.files, Relaxed);
    ctx.progress.bytes.fetch_add(dir.size, Relaxed);

    files.sort_unstable_by_key(|f| Reverse(f.size));
    if files.len() > KEEP {
        dir.rest = ((files.len() - KEEP) as u64, files[KEEP..].iter().map(|f| f.size).sum());
        files.truncate(KEEP);
    }
    files.shrink_to_fit();
    dir.top = files;

    let enter = |(name, own): (CString, u64)| -> Dir {
        let shown: Box<OsStr> = Box::from(OsStr::from_bytes(name.to_bytes()));
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
        match openat(&fd, &name, flags, Mode::empty()) {
            Ok(child) if depth < 2000 => walk(child, shown, own, depth + 1, ctx),
            _ => {
                ctx.progress.unreadable.fetch_add(1, Relaxed);
                ctx.progress.bytes.fetch_add(own, Relaxed);
                Dir { name: shown, size: own, unreadable: true, ..Default::default() }
            }
        }
    };
    let mut dirs: Vec<Dir> = if subdirs.len() > 1 {
        subdirs.into_par_iter().map(enter).collect()
    } else {
        subdirs.into_iter().map(enter).collect()
    };
    for d in &dirs {
        dir.size += d.size;
        dir.files += d.files;
        for (sum, g) in dir.groups.iter_mut().zip(d.groups) {
            *sum += g;
        }
    }
    dirs.sort_unstable_by_key(|d| Reverse(d.size));
    dirs.shrink_to_fit();
    dir.dirs = dirs;
    dir
}

/// Lay out a treemap with tiles as square as possible (Bruls, Huizing and van
/// Wijk). `sizes` must be largest first. Rectangles are `[x, y, width, height]`.
pub fn squarify(sizes: &[f64], rect: [f32; 4]) -> Vec<[f32; 4]> {
    let mut out = Vec::with_capacity(sizes.len());
    let [mut x, mut y, mut w, mut h] = rect.map(|v| v as f64);
    let total: f64 = sizes.iter().sum();
    if total <= 0.0 || w <= 0.0 || h <= 0.0 {
        return vec![[rect[0], rect[1], 0.0, 0.0]; sizes.len()];
    }
    let scale = w * h / total;
    let mut i = 0;
    while i < sizes.len() {
        let side = w.min(h);
        // Grow the row while its worst tile keeps getting squarer.
        let mut sum = 0.0;
        let mut best = f64::INFINITY;
        let mut end = i;
        while end < sizes.len() {
            let a = sizes[end] * scale;
            let s = sum + a;
            let (big, small) = (sizes[i] * scale, a);
            let worst = if small <= 0.0 || s <= 0.0 {
                f64::INFINITY
            } else {
                (side * side * big / (s * s)).max(s * s / (side * side * small))
            };
            if worst > best {
                break;
            }
            best = worst;
            sum = s;
            end += 1;
        }
        end = end.max(i + 1);
        let thick = if side > 0.0 { (sum / side).min(w.max(h)) } else { 0.0 };
        let mut at = 0.0;
        for s in &sizes[i..end] {
            let len = if sum > 0.0 { side * (s * scale / sum) } else { 0.0 };
            out.push(if w >= h { [x, y + at, thick, len] } else { [x + at, y, len, thick] }.map(|v| v as f32));
            at += len;
        }
        if w >= h {
            x += thick;
            w = (w - thick).max(0.0);
        } else {
            y += thick;
            h = (h - thick).max(0.0);
        }
        i = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agrees_with_du() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        for i in 0..20 {
            let sub = p.join(format!("d{i}/inner"));
            std::fs::create_dir_all(&sub).unwrap();
            for j in 0..70 {
                std::fs::write(sub.join(format!("f{j}.mp4")), vec![1u8; 100 + 997 * j]).unwrap();
            }
        }
        std::fs::hard_link(p.join("d0/inner/f69.mp4"), p.join("again.mp4")).unwrap();
        std::os::unix::fs::symlink("/usr", p.join("link")).unwrap();
        let progress = Progress::default();
        let t = scan(p, false, &progress).unwrap();
        let du = std::process::Command::new("du").args(["-xs", "--block-size=1"]).arg(p).output().unwrap();
        let du: u64 = String::from_utf8_lossy(&du.stdout).split_whitespace().next().unwrap().parse().unwrap();
        assert_eq!(t.size, du);
        assert_eq!(t.files, 20 * 70 + 1); // The second name of the hard link is not counted.
        assert_eq!(progress.bytes.load(Relaxed), t.size);
        let inner = t.find(&[Box::from(OsStr::new("d3")), Box::from(OsStr::new("inner"))]).unwrap();
        assert_eq!(inner.top.len(), KEEP);
        assert_eq!(inner.rest.0, 70 - KEEP as u64);
        assert!(inner.groups[0] > 0 && inner.groups[1..].iter().all(|g| *g == 0));
    }

    #[test]
    fn treemap_fills_the_space_without_overlap() {
        let sizes = [60.0, 25.0, 10.0, 4.0, 1.0, 0.0];
        let r = squarify(&sizes, [10.0, 20.0, 300.0, 200.0]);
        assert_eq!(r.len(), sizes.len());
        for (s, t) in sizes.iter().zip(&r) {
            let want = s / 100.0 * 60_000.0;
            assert!(((t[2] * t[3]) as f64 - want).abs() < 1.0, "{t:?} should cover {want}");
            assert!(t[0] >= 9.99 && t[1] >= 19.99 && t[0] + t[2] <= 310.1 && t[1] + t[3] <= 220.1);
        }
        for (i, a) in r.iter().enumerate() {
            for b in &r[i + 1..] {
                let over = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
                let down = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
                assert!(over <= 0.01 || down <= 0.01, "{a:?} overlaps {b:?}");
            }
        }
        assert_eq!(squarify(&[0.0, 0.0], [0.0, 0.0, 5.0, 5.0]).len(), 2);
        assert!(squarify(&[], [0.0, 0.0, 5.0, 5.0]).is_empty());
    }
}
