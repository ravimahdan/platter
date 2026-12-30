//! Places that must not be deleted, moved or put into the Trash as a whole.

use std::path::{Path, PathBuf};

use crate::core::{drives, places};

/// Folders of the system, directly below `/`. Things inside them can be
/// changed by whoever has the right to.
const SYSTEM: &[&str] = &[
    "bin", "boot", "dev", "efi", "etc", "gnu", "home", "lib", "lib32", "lib64", "libx32", "media", "mnt", "nix", "opt",
    "proc", "root", "run", "sbin", "snap", "srv", "sys", "tmp", "usr", "var",
];

/// The real place of an item. Only the folder it is in is resolved: if the item
/// itself is a link, the link is what is meant.
pub(super) fn real(p: &Path) -> PathBuf {
    match (p.parent(), p.file_name()) {
        (Some(d), Some(n)) => std::fs::canonicalize(d).unwrap_or_else(|_| d.into()).join(n),
        _ => p.into(),
    }
}

/// Why this must stay where it is, or `None` if it may go.
pub fn protected(p: &Path) -> Option<String> {
    Guard::new().why(p)
}

/// The same for many items: looks up only once what is protected.
pub(super) struct Guard {
    mounts: Vec<PathBuf>,
    home: PathBuf,
    /// The last folder and where it really is. Mostly they are all in one.
    last: Option<(PathBuf, PathBuf)>,
}

impl Guard {
    pub fn new() -> Self {
        Self {
            mounts: drives::mounts().into_iter().map(|m| m.point).collect(),
            home: std::fs::canonicalize(places::home()).unwrap_or_else(|_| places::home()),
            last: None,
        }
    }

    pub fn why(&mut self, p: &Path) -> Option<String> {
        let (Some(d), Some(n)) = (p.parent(), p.file_name()) else { return check(p, &self.home, &self.mounts) };
        if self.last.as_ref().is_none_or(|l| l.0 != d) {
            self.last = Some((d.into(), std::fs::canonicalize(d).unwrap_or_else(|_| d.into())));
        }
        check(&self.last.as_ref()?.1.join(n), &self.home, &self.mounts)
    }
}

fn check(p: &Path, home: &Path, mounts: &[PathBuf]) -> Option<String> {
    if p.file_name().is_none() {
        return Some("This is the root of the whole system. It cannot be removed.".into());
    }
    if p == home {
        return Some("This is your home folder. Select the things inside it instead.".into());
    }
    if home.starts_with(p) {
        return Some("Your home folder is inside it.".into());
    }
    let top = p.strip_prefix("/").ok().and_then(Path::to_str);
    if top.is_some_and(|t| {
        SYSTEM.contains(&t) || t.strip_prefix("usr/").is_some_and(|u| SYSTEM.contains(&u) || u == "share")
    }) {
        return Some("This folder belongs to the system, which would not work without it.".into());
    }
    // Deleting would go on inside the drive.
    match mounts.iter().find(|m| m.starts_with(p)) {
        Some(m) if m == p => Some("This is a drive that is in use. Unmount it first.".into()),
        Some(m) => Some(format!(
            "The drive “{}” is mounted inside it. Unmount that first.",
            m.file_name().unwrap_or(m.as_os_str()).to_string_lossy()
        )),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_what_must_stay() {
        let mounts = ["/", "/boot/efi", "/media/me/USB", "/home/me/remote"].map(PathBuf::from);
        let no = |p: &str| check(Path::new(p), Path::new("/home/me"), &mounts).is_some();
        for p in [
            "/",
            "/home",
            "/home/me",
            "/usr",
            "/usr/bin",
            "/usr/lib",
            "/usr/share",
            "/etc",
            "/var",
            "/boot",
            "/media/me/USB",
            "/media/me",
            "/home/me/remote",
        ] {
            assert!(no(p), "{p} must stay");
        }
        for p in [
            "/home/me/Documents",
            "/home/me/usr",
            "/home/you",
            "/usr/local/x",
            "/etc/hosts",
            "/media/me/USB/a",
            "/home/me/remote2",
            "/data",
            "/tmp/x",
        ] {
            assert!(!no(p), "{p} may go");
        }
        assert!(protected(Path::new("/")).is_some());
        assert!(protected(Path::new("/proc")).is_some());
    }

    #[test]
    fn a_link_to_a_protected_place_may_go() {
        let d = tempfile::tempdir().unwrap();
        let l = d.path().join("link");
        std::os::unix::fs::symlink("/usr", &l).unwrap();
        assert_eq!(protected(&l), None);
        // But not the place itself, reached through a link.
        let root = d.path().join("root");
        std::os::unix::fs::symlink("/", &root).unwrap();
        assert!(protected(&root.join("usr")).is_some());
    }
}
