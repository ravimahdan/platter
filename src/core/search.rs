//! Finding files by name below a folder, on all cores, with results arriving
//! as they are found.

use std::ffi::CString;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Instant;

use rustix::fs::{AtFlags, FileType, Mode, OFlags, StatxFlags, openat, statx};

use super::listing::{Entry, Needle, for_each, open_dir};

/// More results than anyone looks at.
pub const LIMIT: usize = 20_000;

/// How far it is, and the wish to stop.
#[derive(Default)]
pub struct Progress {
    pub seen: AtomicU64,
    pub found: AtomicU64,
    pub cancel: AtomicBool,
}

/// One folder's worth of matches.
pub struct Batch {
    pub dir: PathBuf,
    pub entries: Vec<Entry>,
}

struct Ctx<'a> {
    needle: Needle,
    hidden: bool,
    progress: &'a Progress,
    send: &'a (dyn Fn(Batch) + Sync),
}

/// Look for a text in all names below a folder. `send` gets the results as they
/// come, from many threads. Gives back how long it took.
pub fn search(
    root: &Path,
    text: &str,
    hidden: bool,
    slow_seek: bool,
    progress: &Progress,
    send: &(dyn Fn(Batch) + Sync),
) -> std::time::Duration {
    let start = Instant::now();
    let ctx = Ctx { needle: Needle::new(text), hidden, progress, send };
    if let Ok(fd) = open_dir(root)
        && !ctx.needle.is_empty()
        && let Ok(pool) = super::scan::pool(slow_seek)
    {
        pool.scope(|s| walk(s, fd, root.to_path_buf(), &ctx));
    }
    start.elapsed()
}

fn walk<'s>(scope: &rayon::Scope<'s>, fd: OwnedFd, path: PathBuf, ctx: &'s Ctx<'s>) {
    thread_local!(static BUF: std::cell::RefCell<Vec<u8>> = std::cell::RefCell::new(Vec::with_capacity(64 * 1024)));
    if ctx.progress.cancel.load(Relaxed) {
        return;
    }
    let mut subdirs: Vec<CString> = Vec::new();
    let mut hits: Vec<Entry> = Vec::new();
    let mut seen = 0;
    let _ = BUF.with_borrow_mut(|buf| {
        for_each(&fd, buf, |name, mut ty, _| {
            let bytes = name.to_bytes();
            if !ctx.hidden && bytes.first() == Some(&b'.') {
                return;
            }
            seen += 1;
            if ty == FileType::Unknown
                && let Ok(st) = statx(&fd, name, AtFlags::SYMLINK_NOFOLLOW, StatxFlags::TYPE)
            {
                ty = FileType::from_raw_mode(st.stx_mode as _);
            }
            let matched = match std::str::from_utf8(bytes) {
                Ok(s) => ctx.needle.matches(s),
                Err(_) => ctx.needle.matches(&String::from_utf8_lossy(bytes)),
            };
            if matched {
                hits.push(Entry::from_bytes(bytes, ty, 0));
            }
            if ty == FileType::Directory {
                subdirs.push(name.to_owned());
            }
        })
    });
    ctx.progress.seen.fetch_add(seen, Relaxed);
    if !hits.is_empty() {
        for h in &mut hits {
            h.stat(&fd);
        }
        let before = ctx.progress.found.fetch_add(hits.len() as u64, Relaxed);
        if before as usize >= LIMIT {
            ctx.progress.cancel.store(true, Relaxed);
            return;
        }
        (ctx.send)(Batch { dir: path.clone(), entries: hits });
    }
    for name in subdirs {
        let sub = path.join(std::ffi::OsStr::from_bytes(name.to_bytes()));
        // Views of the running system, endless and never what is searched for.
        if matches!(sub.as_os_str().as_bytes(), b"/proc" | b"/sys" | b"/dev" | b"/run") {
            continue;
        }
        // Opened inside the task, so waiting folders do not use up handles.
        scope.spawn(move |s| {
            let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
            if let Ok(fd) = openat(rustix::fs::CWD, &sub, flags, Mode::empty()) {
                walk(s, fd, sub, ctx);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn finds_by_words_and_respects_hidden() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("Projects/2026 budget")).unwrap();
        std::fs::create_dir_all(d.path().join(".cache")).unwrap();
        std::fs::write(d.path().join("Projects/2026 budget/Final Report.PDF"), b"x").unwrap();
        std::fs::write(d.path().join(".cache/report.pdf"), b"x").unwrap();
        let run = |q: &str, hidden| {
            let got = Mutex::new(Vec::new());
            search(d.path(), q, hidden, false, &Progress::default(), &|b: Batch| {
                got.lock().unwrap().extend(b.entries.iter().map(|e| b.dir.join(&*e.name)));
            });
            got.into_inner().unwrap()
        };
        assert_eq!(run("pdf report", false).len(), 1);
        assert_eq!(run("report", true).len(), 2);
        assert_eq!(run("budget", false), [d.path().join("Projects/2026 budget")]);
        assert!(run("   ", true).is_empty());
    }
}
