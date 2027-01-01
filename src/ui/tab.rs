//! One tab: where it is, what it shows and what is selected.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use crate::core::listing::Listing;
use crate::core::search;

/// Where a tab is.
#[derive(Clone, PartialEq, Debug)]
pub enum Loc {
    /// Every drive and how full it is.
    Overview,
    Folder(PathBuf),
    /// The files that were used last, wherever they are.
    Recent,
    Trash,
    Search {
        root: PathBuf,
        text: String,
    },
    /// The space map of `root`, looking at the folder `rel` below it.
    Space {
        root: PathBuf,
        rel: Vec<Box<OsStr>>,
    },
}

impl Loc {
    /// The folder that is shown, if it is one.
    pub fn folder(&self) -> Option<&Path> {
        match self {
            Loc::Folder(p) => Some(p),
            _ => None,
        }
    }
    /// The name under which its view is remembered. Those that are no folder have one
    /// that no folder can have, as it does not begin with a slash.
    pub fn view_name(&self) -> Option<&Path> {
        match self {
            Loc::Folder(p) => Some(p),
            Loc::Recent => Some(Path::new("recent")),
            Loc::Trash => Some(Path::new("trash")),
            Loc::Search { .. } => Some(Path::new("search")),
            Loc::Overview | Loc::Space { .. } => None,
        }
    }
    /// The folder that is open in the map of used space.
    pub fn space_path(&self) -> Option<PathBuf> {
        match self {
            Loc::Space { root, rel } => Some(rel.iter().fold(root.clone(), |p, n| p.join(&**n))),
            _ => None,
        }
    }
    /// The views that show a list of files.
    pub fn lists(&self) -> bool {
        matches!(self, Loc::Folder(_) | Loc::Recent | Loc::Trash | Loc::Search { .. })
    }
}

pub struct Rename {
    pub entry: u32,
    pub text: String,
    pub focused: bool,
    /// When its field was drawn last, as egui counts.
    pub drawn: u64,
}

/// One tab.
pub struct Tab {
    pub id: u64,
    pub loc: Loc,
    pub back: Vec<Loc>,
    pub forward: Vec<Loc>,
    pub listing: Arc<Listing>,
    /// Indices into the listing, filtered and in order.
    pub rows: Arc<Vec<u32>>,
    pub loading: Option<Instant>,
    /// Goes up with every request, so late answers to old ones are ignored.
    pub generation: u64,
    pub selected: HashSet<u32>,
    pub cursor: Option<u32>,
    pub anchor: Option<u32>,
    pub filter: String,
    /// Columns go along a path. Once chosen they stay in this tab from folder to
    /// folder, until another view is chosen.
    pub columns: bool,
    /// Folders opened in place in the list.
    pub open: Vec<PathBuf>,
    /// How far the list is scrolled, and the height of a line and the number of
    /// files in it when that was noted.
    pub scroll: f32,
    pub lines: Option<(f32, usize)>,
    /// Select these as soon as they are listed.
    pub want: Vec<PathBuf>,
    /// When something was last chosen in this place by hand.
    pub chosen: Option<Instant>,
    /// Has just been made: ask for its name as soon as it is listed.
    pub unnamed: Option<PathBuf>,
    pub reveal: bool,
    pub rename: Option<Rename>,
    pub stale_rows: bool,
    pub search: Option<Arc<search::Progress>>,
}

impl Tab {
    /// A tab that has not read anything yet.
    pub fn new(id: u64, loc: Loc) -> Self {
        Self {
            id,
            loc,
            back: Vec::new(),
            forward: Vec::new(),
            listing: Default::default(),
            rows: Default::default(),
            loading: None,
            generation: 0,
            selected: HashSet::new(),
            cursor: None,
            anchor: None,
            filter: String::new(),
            columns: false,
            open: Vec::new(),
            scroll: 0.0,
            lines: None,
            want: Vec::new(),
            chosen: None,
            unnamed: None,
            reveal: false,
            rename: None,
            stale_rows: false,
            search: None,
        }
    }

    /// Something is chosen by hand. What was still to be selected must not take its
    /// place, or the next key would be for another file than the one clicked on.
    pub fn by_hand(&mut self) {
        self.want.clear();
        self.chosen = Some(Instant::now());
    }

    /// Select nothing.
    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.cursor = None;
        self.anchor = None;
    }

    /// Select one item and nothing else.
    pub fn select_only(&mut self, i: u32) {
        self.by_hand();
        self.selected.clear();
        self.selected.insert(i);
        self.cursor = Some(i);
        self.anchor = Some(i);
    }

    /// Select an item, or no longer.
    pub fn toggle(&mut self, i: u32) {
        self.by_hand();
        if !self.selected.remove(&i) {
            self.selected.insert(i);
        }
        self.cursor = Some(i);
        self.anchor = Some(i);
    }

    /// The row an item is in, if it is shown.
    pub fn row_of(&self, i: u32) -> Option<usize> {
        self.rows.iter().position(|&r| r == i)
    }

    /// Select everything between the anchor and this entry.
    pub fn extend_to(&mut self, i: u32) {
        let from = self.anchor.and_then(|a| self.row_of(a)).unwrap_or(0);
        let Some(to) = self.row_of(i) else { return };
        self.by_hand();
        let (a, b) = (from.min(to), from.max(to));
        self.selected = self.rows[a..=b].iter().copied().collect();
        self.cursor = Some(i);
        if self.anchor.is_none() {
            self.anchor = self.rows.first().copied();
        }
    }

    /// Selected paths, in the order they are shown.
    pub fn paths(&self) -> Vec<PathBuf> {
        self.rows.iter().filter(|i| self.selected.contains(i)).map(|&i| self.listing.path_of(i as usize)).collect()
    }

    /// The one selected item, if there is just one.
    pub fn single(&self) -> Option<u32> {
        self.selected.iter().next().copied().filter(|_| self.selected.len() == 1)
    }

    /// Put in a new listing and keep the same items selected.
    pub fn replace_listing(&mut self, new: Listing) {
        let old = self.listing.clone();
        let mut keep: HashSet<PathBuf> = self
            .selected
            .iter()
            .filter_map(|&i| old.entries.get(i as usize).map(|_| old.path_of(i as usize)))
            .collect();
        let cursor = self.cursor.filter(|&i| (i as usize) < old.entries.len()).map(|i| old.path_of(i as usize));
        let anchor = self.anchor.filter(|&i| (i as usize) < old.entries.len()).map(|i| old.path_of(i as usize));
        let renaming = self.rename.as_ref().map(|r| old.path_of(r.entry as usize));
        let mut wanted = false;
        if !self.want.is_empty() {
            let want: HashSet<PathBuf> = self.want.iter().cloned().collect();
            if (0..new.entries.len()).any(|i| want.contains(&new.path_of(i))) {
                keep = want;
                wanted = true;
            }
        }
        self.clear_selection();
        if !keep.is_empty() || cursor.is_some() || renaming.is_some() {
            for i in 0..new.entries.len() {
                let p = new.path_of(i);
                if keep.contains(&p) {
                    self.selected.insert(i as u32);
                    if wanted && self.cursor.is_none() {
                        self.cursor = Some(i as u32);
                        self.anchor = self.cursor;
                    }
                }
                if !wanted {
                    if cursor.as_deref() == Some(&p) {
                        self.cursor = Some(i as u32);
                    }
                    if anchor.as_deref() == Some(&p) {
                        self.anchor = Some(i as u32);
                    }
                }
                if renaming.as_deref() == Some(&p)
                    && let Some(r) = &mut self.rename
                {
                    r.entry = i as u32;
                }
            }
        }
        if wanted {
            self.reveal = true;
            self.want.clear();
        }
        // The name that is being typed stays in sight.
        if let Some(r) = &self.rename {
            self.cursor = Some(r.entry);
            self.reveal = true;
        }
        if renaming.is_some_and(|p| !new.entries.iter().enumerate().any(|(i, _)| new.path_of(i) == p)) {
            self.rename = None;
        }
        self.listing = Arc::new(new);
        self.stale_rows = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::listing::Entry;
    use rustix::fs::FileType;

    fn listing(names: &[&str]) -> Listing {
        Listing {
            dirs: vec!["/d".into()],
            entries: names.iter().map(|n| Entry::from_bytes(n.as_bytes(), FileType::RegularFile, 0)).collect(),
            complete: true,
            ..Default::default()
        }
    }

    #[test]
    fn selection_survives_a_reload() {
        let mut t = Tab::new(1, Loc::Folder("/d".into()));
        t.replace_listing(listing(&["a", "b", "c"]));
        t.rows = Arc::new(vec![0, 1, 2]);
        t.select_only(1);
        t.extend_to(2);
        t.replace_listing(listing(&["c", "new", "b"]));
        t.rows = Arc::new(vec![2, 0, 1]);
        assert_eq!(t.paths(), [PathBuf::from("/d/b"), "/d/c".into()]);
        assert_eq!((t.cursor, t.anchor), (Some(0), Some(2)));
        // A selected item that is gone is no longer selected.
        t.replace_listing(listing(&["c"]));
        assert_eq!(t.selected.len(), 1);
    }

    #[test]
    fn wanted_items_are_selected_once_they_appear() {
        let mut t = Tab::new(1, Loc::Folder("/d".into()));
        t.want = vec!["/d/late".into()];
        t.replace_listing(listing(&["a"]));
        assert!(t.selected.is_empty() && !t.want.is_empty());
        t.replace_listing(listing(&["a", "late"]));
        assert_eq!(t.cursor, Some(1));
        assert!(t.reveal && t.want.is_empty());
        // Not if something else has been chosen before they appear.
        t.want = vec!["/d/later".into()];
        t.select_only(0);
        t.replace_listing(listing(&["a", "late", "later"]));
        assert_eq!((t.cursor, t.selected.len()), (Some(0), 1));
    }
}
