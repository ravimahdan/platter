//! How single folders are shown, for those where it was changed. All others are shown
//! in the usual way, which is in the settings.
//!
//! One line for each folder in `~/.local/state/platter/views`, the last one changed at
//! the end. Several windows share the file, so only the lines of the folders that were
//! changed here are touched.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use rustix::fs::{FlockOperation, flock};

use super::config::{Config, ICON_SIZES, LIST_SIZES, TILE_SIZES, View};
use super::listing::SortKey;
use super::{files, places, trash};

/// So many folders are remembered. Those that were changed longest ago go first.
const MOST: usize = 2000;

/// How the files of a folder are shown.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FolderView {
    pub view: View,
    pub sort: SortKey,
    pub descending: bool,
    pub list_size: f32,
    pub icon_size: f32,
    pub tile_size: f32,
}

impl FolderView {
    /// The usual one.
    pub fn usual(c: &Config) -> Self {
        Self {
            view: c.view,
            sort: c.sort,
            descending: c.descending,
            list_size: c.list_size,
            icon_size: c.icon_size,
            tile_size: c.tile_size,
        }
    }

    /// Make it the usual one.
    pub fn make_usual(self, c: &mut Config) {
        c.view = self.view;
        c.sort = self.sort;
        c.descending = self.descending;
        c.list_size = self.list_size;
        c.icon_size = self.icon_size;
        c.tile_size = self.tile_size;
    }

    /// The size of the icons in this view, and what it can be.
    pub fn size(&mut self) -> (&mut f32, RangeInclusive<f32>) {
        match self.view {
            View::Icons => (&mut self.icon_size, ICON_SIZES),
            View::Tiles => (&mut self.tile_size, TILE_SIZES),
            View::List | View::Columns | View::Compact => (&mut self.list_size, LIST_SIZES),
        }
    }
}

/// What is not in the file yet.
#[derive(Default)]
pub struct Changes {
    /// Everything was forgotten before the rest was changed.
    emptied: bool,
    /// `None`: shown in the usual way again.
    folders: BTreeMap<PathBuf, Option<FolderView>>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        !self.emptied && self.folders.is_empty()
    }
}

/// The folders that have a view of their own.
#[derive(Default)]
pub struct Views {
    known: HashMap<PathBuf, FolderView>,
    changes: Changes,
}

pub fn file() -> PathBuf {
    places::state_dir().join("platter/views")
}

/// The folder that a line is about.
fn folder(line: &str) -> Option<PathBuf> {
    line.split_whitespace().next().map(trash::decode)
}

fn parse(line: &str) -> Option<(PathBuf, FolderView)> {
    let (_, rest) = line.split_once(' ')?;
    // The same words as in the settings, so these know what makes sense.
    let settings = Config::parse(&rest.replace(' ', "\n"));
    Some((folder(line)?, FolderView::usual(&settings)))
}

fn text(folder: &Path, v: &FolderView) -> String {
    format!(
        "{} view={} sort={} descending={} list_size={} icon_size={} tile_size={}",
        trash::encode(folder),
        v.view.id(),
        v.sort.id(),
        v.descending,
        v.list_size,
        v.icon_size,
        v.tile_size
    )
}

impl Views {
    /// Those of last time.
    pub fn load(file: &Path) -> Self {
        let text = files::read(file).unwrap_or_else(|e| {
            log::warn!("the views of the folders could not be read: {}", e.kind());
            String::new()
        });
        Self { known: text.lines().filter_map(parse).collect(), ..Default::default() }
    }

    pub fn get(&self, folder: &Path) -> Option<FolderView> {
        self.known.get(folder).copied()
    }

    /// Give a folder a view of its own, or the usual one again.
    pub fn set(&mut self, folder: &Path, view: Option<FolderView>) {
        if self.get(folder) == view {
            return;
        }
        match view {
            Some(v) => self.known.insert(folder.to_path_buf(), v),
            None => self.known.remove(folder),
        };
        self.changes.folders.insert(folder.to_path_buf(), view);
    }

    /// How many folders have one.
    pub fn count(&self) -> usize {
        self.known.len()
    }

    pub fn forget_all(&mut self) {
        self.known.clear();
        self.changes = Changes { emptied: true, folders: BTreeMap::new() };
    }

    pub fn changed(&self) -> bool {
        !self.changes.is_empty()
    }

    /// What is still to be written, which is up to the caller from now on.
    pub fn take_changes(&mut self) -> Changes {
        std::mem::take(&mut self.changes)
    }

    /// These could not be written. What was changed after them counts more.
    pub fn give_back(&mut self, old: Changes) {
        if self.changes.emptied {
            return;
        }
        self.changes.emptied = old.emptied;
        for (folder, view) in old.folders {
            self.changes.folders.entry(folder).or_insert(view);
        }
    }
}

/// Write down what has changed.
pub fn save(file: &Path, changes: &Changes) -> io::Result<()> {
    if changes.is_empty() {
        return Ok(());
    }
    // Which folders somebody has is nobody else's business.
    files::make_private(file)?;
    // One window after the other, as the desktop may close all of them at once. The
    // folder is locked because the file itself is replaced. Not every drive can do
    // this, and then it has to go without.
    let folder_of_it = std::fs::File::open(file.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    let _ = flock(&folder_of_it, FlockOperation::LockExclusive);
    // Unreadable is not the same as empty: writing now would wipe it.
    let old = files::read(file)?;
    let mut lines: Vec<String> = Vec::new();
    if !changes.emptied {
        let stays = |l: &&str| folder(l).is_some_and(|f| !changes.folders.contains_key(&f));
        lines.extend(old.lines().filter(stays).map(str::to_string));
    }
    for (folder, view) in &changes.folders {
        if let Some(v) = view {
            lines.push(text(folder, v));
        }
    }
    let too_many = lines.len().saturating_sub(MOST);
    lines.drain(..too_many);
    let mut new = lines.join("\n");
    if !new.is_empty() {
        new.push('\n');
    }
    if new != old { files::write(file, new.as_bytes()) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icons() -> FolderView {
        let c = Config {
            view: View::Icons,
            sort: SortKey::Modified,
            descending: true,
            icon_size: 160.0,
            ..Config::default()
        };
        FolderView::usual(&c)
    }

    #[test]
    fn views_are_there_again_the_next_time() {
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("state/views");
        let odd = PathBuf::from(std::ffi::OsStr::from_bytes(b"/a b/100%=x\n\xff"));
        let mut v = Views::load(&f);
        assert!(v.count() == 0 && !v.changed());
        v.set(&odd, Some(icons()));
        v.set(Path::new("/b"), Some(FolderView { view: View::Tiles, ..icons() }));
        save(&f, &v.take_changes()).unwrap();
        assert!(!v.changed());
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
        let mut v = Views::load(&f);
        assert_eq!((v.count(), v.get(&odd)), (2, Some(icons())));
        // The usual one again.
        v.set(&odd, None);
        save(&f, &v.take_changes()).unwrap();
        assert_eq!((Views::load(&f).count(), Views::load(&f).get(&odd)), (1, None));
        v.forget_all();
        save(&f, &v.take_changes()).unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"");
    }

    #[test]
    fn two_windows_keep_the_views_of_each_other() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("views");
        let (mut a, mut b) = (Views::load(&f), Views::load(&f));
        a.set(Path::new("/a"), Some(icons()));
        b.set(Path::new("/b"), Some(icons()));
        save(&f, &a.take_changes()).unwrap();
        save(&f, &b.take_changes()).unwrap();
        assert_eq!(Views::load(&f).count(), 2);
    }

    #[test]
    fn what_could_not_be_written_is_written_the_next_time() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("views");
        let (a, b, c) = (Path::new("/a"), Path::new("/b"), Path::new("/c"));
        let tiles = FolderView { view: View::Tiles, ..icons() };
        let mut v = Views::default();
        v.set(a, Some(icons()));
        v.set(b, Some(icons()));
        let failed = v.take_changes();
        v.set(b, Some(tiles));
        v.set(c, Some(icons()));
        v.give_back(failed);
        save(&f, &v.take_changes()).unwrap();
        let l = Views::load(&f);
        assert_eq!((l.get(a), l.get(b), l.get(c)), (Some(icons()), Some(tiles), Some(icons())));
        // Forgotten in the meantime: they must not come back.
        v.set(a, Some(tiles));
        let failed = v.take_changes();
        v.forget_all();
        v.give_back(failed);
        save(&f, &v.take_changes()).unwrap();
        assert_eq!(Views::load(&f).count(), 0);
        // Nor must those in the file, if it was the forgetting that failed.
        save(&f, &{
            v.set(a, Some(tiles));
            v.take_changes()
        })
        .unwrap();
        v.forget_all();
        let failed = v.take_changes();
        v.set(b, Some(icons()));
        v.give_back(failed);
        save(&f, &v.take_changes()).unwrap();
        let l = Views::load(&f);
        assert_eq!((l.count(), l.get(b)), (1, Some(icons())));
    }

    /// As when the desktop closes all windows at once. Each one opens the file by
    /// itself, like a process of its own.
    #[test]
    fn windows_that_close_at_once_lose_nothing() {
        const WINDOWS: usize = 8;
        const EACH: usize = 10;
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("views");
        std::thread::scope(|s| {
            for w in 0..WINDOWS {
                let f = &f;
                s.spawn(move || {
                    for i in 0..EACH {
                        let mut v = Views::default();
                        v.set(&PathBuf::from(format!("/{w}/{i}")), Some(icons()));
                        save(f, &v.take_changes()).unwrap();
                    }
                });
            }
        });
        assert_eq!(Views::load(&f).count(), WINDOWS * EACH);
    }

    #[test]
    fn nonsense_and_too_many_lines() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("views");
        std::fs::write(&f, b"\n/x\n/y view=what icon_size=NaN list_size=9e9 pin=/z\n\0\xff\n").unwrap();
        let v = Views::load(&f);
        assert_eq!(v.get(Path::new("/x")), None);
        let usual = FolderView::usual(&Config::default());
        assert_eq!(v.get(Path::new("/y")), Some(FolderView { list_size: *LIST_SIZES.end(), ..usual }));

        // What a newer version has written stays, and the oldest go first.
        let many: String = (0..MOST).map(|i| format!("/{i} view=icons future={i}\n")).collect();
        std::fs::write(&f, many).unwrap();
        let mut v = Views::load(&f);
        v.set(Path::new("/new"), Some(icons()));
        save(&f, &v.take_changes()).unwrap();
        let text = std::fs::read_to_string(&f).unwrap();
        assert_eq!(text.lines().count(), MOST);
        assert!(text.starts_with("/1 view=icons future=1\n"));
        assert!(text.lines().last().unwrap().starts_with("/new "));

        // Something else that has the name.
        let folder = d.path().join("folder");
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(Views::load(&folder).count(), 0);
        v.set(Path::new("/new"), None);
        assert!(save(&folder, &v.take_changes()).is_err());
    }
}
