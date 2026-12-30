//! Getting to a folder without being led astray.
//!
//! Something is put back where it was: out of the Trash, or by Undo. Meanwhile
//! a folder on the way there may have been swapped for a link to somewhere
//! else, or be missing. So the way is gone step by step, each folder opened
//! inside the one before and never through a link, and what is put there goes
//! into the folder that was opened, whatever its name leads to by then.

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

use rustix::fs::{AtFlags, CWD, Mode, OFlags, fstat, mkdirat, openat, unlinkat};
use rustix::io::Errno;

/// A folder that is open.
pub(super) struct Folder {
    dir: OwnedFd,
    /// Those that were missing and have been made, by their name in the one above.
    made: Vec<(OwnedFd, OsString)>,
}

fn open(dir: impl std::os::fd::AsFd, name: impl rustix::path::Arg) -> rustix::io::Result<OwnedFd> {
    openat(dir, name, OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty())
}

impl Folder {
    /// Go to a folder. Its path has to be a plain one from the root on.
    ///
    /// `make`: folders that are missing are made. Without it, this only finds
    /// out whether the way is free, and ends at the last folder that is there.
    /// `dev`: the drive it has to be on, before anything is made.
    pub fn reach(to: &Path, dev: Option<u64>, make: bool) -> io::Result<Self> {
        let mut steps = to.components();
        if steps.next() != Some(Component::RootDir) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut at = Self { dir: open(CWD, "/")?, made: Vec::new() };
        let r = at.walk(steps, dev, make);
        if r.is_err() {
            at.unmake();
        }
        r.map(|()| at)
    }

    fn walk(&mut self, steps: std::path::Components<'_>, dev: Option<u64>, make: bool) -> io::Result<()> {
        for s in steps {
            let Component::Normal(name) = s else { return Err(io::ErrorKind::InvalidInput.into()) };
            let next = match open(&self.dir, name) {
                Err(Errno::NOENT) => {
                    self.on(dev)?;
                    if !make {
                        return Ok(());
                    }
                    let new = match mkdirat(&self.dir, name, Mode::from_raw_mode(0o777)) {
                        Ok(()) => true,
                        // Somebody was quicker. It is theirs then.
                        Err(Errno::EXIST) => false,
                        Err(e) => return Err(e.into()),
                    };
                    let next = open(&self.dir, name).map_err(|e| led_away(e, name))?;
                    if new {
                        let above = std::mem::replace(&mut self.dir, next);
                        self.made.push((above, name.into()));
                        continue;
                    }
                    next
                }
                r => r.map_err(|e| led_away(e, name))?,
            };
            self.dir = next;
        }
        self.on(dev)
    }

    fn on(&self, dev: Option<u64>) -> io::Result<()> {
        match dev {
            Some(d) if fstat(&self.dir)?.st_dev != d => {
                Err(io::Error::other("The place it came from is on another drive now"))
            }
            _ => Ok(()),
        }
    }

    /// A path to something in this folder that stays right even if the folder
    /// gets another name, or another one takes its place.
    pub fn path_of(&self, name: &OsStr) -> PathBuf {
        PathBuf::from(format!("/proc/self/fd/{}", self.dir.as_raw_fd())).join(name)
    }

    /// Take away the folders that were made for nothing. Only if they are empty.
    pub fn unmake(&mut self) {
        while let Some((above, name)) = self.made.pop() {
            let _ = unlinkat(above, name, AtFlags::REMOVEDIR);
        }
    }
}

fn led_away(e: Errno, name: &OsStr) -> io::Error {
    match e {
        Errno::NOTDIR | Errno::LOOP => io::Error::other(format!(
            "“{}”, a folder on the way to where it was, is something else now, such as a link",
            name.to_string_lossy()
        )),
        e => e.into(),
    }
}

/// Where a folder really is, for a path that may have links in it. What is
/// missing at its end stays as it is.
///
/// `within`: a folder it must not lead out of. Without that only links made by
/// the user or the system are followed: in a folder that many can write to,
/// somebody else could have put one there.
pub(super) fn settle(dir: &Path, within: Option<&Path>) -> io::Result<PathBuf> {
    let mut there = PathBuf::new();
    let mut steps = dir.components();
    let mut missing = PathBuf::new();
    for s in steps.by_ref() {
        let next = there.join(s);
        match std::fs::symlink_metadata(&next) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                missing.push(s);
                break;
            }
            Err(e) => return Err(e),
            Ok(m) if m.is_symlink() && within.is_none() => {
                let me = rustix::process::geteuid().as_raw();
                if m.uid() != 0 && m.uid() != me {
                    return Err(led_away(Errno::LOOP, next.file_name().unwrap_or_default()));
                }
            }
            Ok(_) => {}
        }
        there = next;
    }
    missing.extend(steps);
    if missing.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let real = std::fs::canonicalize(&there)?;
    if let Some(top) = within
        && !real.starts_with(std::fs::canonicalize(top)?)
    {
        return Err(io::Error::other("The folder it was in leads to somewhere outside of this drive now"));
    }
    Ok(if missing.as_os_str().is_empty() { real } else { real.join(missing) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    fn real_temp() -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let p = fs::canonicalize(d.path()).unwrap();
        (d, p)
    }

    #[test]
    fn makes_what_is_missing_and_takes_it_away_again() {
        let (_d, p) = real_temp();
        let dev = fs::metadata(&p).unwrap().dev();
        let to = p.join("a/b/c");
        assert!(Folder::reach(&to, Some(dev), false).is_ok());
        assert!(!p.join("a").exists(), "only looking made something");
        let mut f = Folder::reach(&to, Some(dev), true).unwrap();
        assert!(to.is_dir());
        // The same folder, whatever happens to its name.
        fs::rename(p.join("a"), p.join("moved")).unwrap();
        fs::write(f.path_of(OsStr::new("x")), "1").unwrap();
        assert!(p.join("moved/b/c/x").exists());
        // Not empty any more.
        f.unmake();
        assert!(p.join("moved/b/c/x").exists());
        let mut f = Folder::reach(&p.join("n/m"), Some(dev), true).unwrap();
        f.unmake();
        assert!(!p.join("n").exists());
        assert!(Folder::reach(&p.join("n/m"), Some(dev + 1), true).is_err());
        assert!(!p.join("n").exists(), "made on the wrong drive");
        for bad in ["relative", "/a/../b"] {
            assert!(Folder::reach(Path::new(bad), None, true).is_err(), "{bad}");
        }
    }

    #[test]
    fn never_goes_through_a_link() {
        let (_d, p) = real_temp();
        fs::create_dir_all(p.join("out/in")).unwrap();
        symlink("out", p.join("l")).unwrap();
        fs::write(p.join("file"), "").unwrap();
        for to in ["l", "l/in", "l/new", "file", "file/x"] {
            for make in [false, true] {
                assert!(Folder::reach(&p.join(to), None, make).is_err(), "{to}");
            }
        }
        assert_eq!(fs::read_dir(p.join("out")).unwrap().count(), 1);
    }

    #[test]
    fn finds_out_where_a_path_leads() {
        let (_d, p) = real_temp();
        fs::create_dir_all(p.join("top/real")).unwrap();
        fs::create_dir_all(p.join("out")).unwrap();
        symlink("real", p.join("top/l")).unwrap();
        symlink("../out", p.join("top/bad")).unwrap();
        symlink("nowhere", p.join("top/broken")).unwrap();
        let top = p.join("top");
        let ok = |s: &str, want: &str| {
            assert_eq!(settle(&top.join(s), Some(&top)).unwrap(), p.join(want), "{s}");
        };
        ok("real", "top/real");
        ok("l/x/y", "top/real/x/y");
        ok("new/x", "top/new/x");
        assert!(settle(&top.join("bad/x"), Some(&top)).is_err());
        assert!(settle(&top.join("bad"), Some(&top)).is_err());
        assert!(settle(&top.join("broken/x"), Some(&top)).is_err());
        // The user's own links are fine where there is no such limit.
        assert_eq!(settle(&top.join("bad/x"), None).unwrap(), p.join("out/x"));
        assert!(settle(&top.join("new/../../x"), None).is_err());
    }
}
