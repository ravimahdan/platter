//! Bookmarked folders, kept in the file that Nemo, Nautilus and every GTK file
//! dialog use, so a bookmark made in one shows up in all of them.

use std::io;
use std::path::{Path, PathBuf};

use super::{files, places, thumbs, trash};

/// One line of the file of bookmarks.
#[derive(Clone, Debug, PartialEq)]
pub struct Bookmark {
    pub uri: String,
    /// `None` for places on a server, such as `sftp://…`.
    pub path: Option<PathBuf>,
    /// A name given by the user.
    pub label: Option<String>,
}

impl Bookmark {
    /// A folder, with no name of its own.
    pub fn new(path: &Path) -> Self {
        Self { uri: thumbs::uri(path), path: Some(path.to_path_buf()), label: None }
    }

    /// What to call it: its label, or else its last part.
    pub fn name(&self) -> String {
        if let Some(l) = &self.label {
            return l.clone();
        }
        match &self.path {
            Some(p) => p.file_name().map_or_else(|| "System".into(), |n| n.to_string_lossy().into_owned()),
            None => trash::decode(self.uri.trim_end_matches('/'))
                .to_string_lossy()
                .split("://")
                .last()
                .unwrap_or_default()
                .to_string(),
        }
    }
}

/// The file that GTK programs share.
pub fn file() -> PathBuf {
    places::shared_config_dir().join("gtk-3.0/bookmarks")
}

/// One bookmark a line: an address and, after a space, a name.
pub fn parse(text: &str) -> Vec<Bookmark> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let (uri, label) =
                l.split_once(' ').map_or((l, None), |(u, n)| (u, Some(n.trim().to_string()).filter(|n| !n.is_empty())));
            Bookmark { uri: uri.into(), path: uri.strip_prefix("file://").map(trash::decode), label }
        })
        .collect()
}

fn text(list: &[Bookmark]) -> String {
    list.iter()
        .map(|b| match &b.label {
            Some(l) => format!("{} {}\n", b.uri, l.replace('\n', " ")),
            None => format!("{}\n", b.uri),
        })
        .collect()
}

/// All of them; none if there is no such file.
pub fn load(file: &Path) -> Vec<Bookmark> {
    parse(&std::fs::read_to_string(file).unwrap_or_default())
}

/// Read the file again, change it and write it back, so that a bookmark added
/// by another program in the meantime is not lost.
pub fn edit(file: &Path, change: impl FnOnce(&mut Vec<Bookmark>)) -> io::Result<Vec<Bookmark>> {
    let old = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        // Unreadable is not the same as empty: writing now would wipe it.
        Err(e) => return Err(e),
    };
    let mut list = parse(&old);
    change(&mut list);
    let new = text(&list);
    if new != old {
        files::write(file, new.as_bytes())?;
    }
    Ok(list)
}

/// Put folders in before position `at`. One that is already there moves.
pub fn insert(list: &mut Vec<Bookmark>, paths: &[PathBuf], at: usize) {
    let mut at = at.min(list.len());
    for p in paths {
        let item = match list.iter().position(|b| b.path.as_ref() == Some(p)) {
            Some(i) => {
                at -= usize::from(i < at);
                list.remove(i)
            }
            None => Bookmark::new(p),
        };
        list.insert(at, item);
        at += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_names_and_servers() {
        let t = "file:///home/me/My%20Files Work stuff\nsftp://me@box/srv\nfile:///a/%C3%BC\n";
        let l = parse(t);
        assert_eq!(l[0].path.as_deref(), Some(Path::new("/home/me/My Files")));
        assert_eq!((l[0].name(), l[1].name(), l[2].name()), ("Work stuff".into(), "me@box/srv".into(), "ü".into()));
        assert_eq!(l[1].path, None);
        assert_eq!(text(&l), t);
    }

    #[test]
    fn adds_reorders_and_never_repeats() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("sub/bookmarks");
        let p = |s: &str| PathBuf::from(s);
        edit(&f, |l| insert(l, &[p("/a"), p("/b"), p("/c")], 0)).unwrap();
        let names = |l: &[Bookmark]| l.iter().map(Bookmark::name).collect::<String>();
        assert_eq!(names(&edit(&f, |l| insert(l, &[p("/a")], 3)).unwrap()), "bca");
        assert_eq!(names(&edit(&f, |l| insert(l, &[p("/a")], 0)).unwrap()), "abc");
        assert_eq!(names(&edit(&f, |l| insert(l, &[p("/x"), p("/b")], 1)).unwrap()), "axbc");
        assert_eq!(names(&load(&f)), "axbc");
    }
}
