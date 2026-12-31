//! Going from place to place, and reading what is there.
//!
//! Folders are read on threads of their own. Each answer carries the number of
//! the question, so that one that comes too late is thrown away.

use super::*;

/// Where drives are mounted, each of which can have a Trash.
pub(super) fn mounted(disks: &[drives::Disk]) -> Vec<PathBuf> {
    disks.iter().flat_map(|d| &d.volumes).filter_map(|v| v.mount.clone()).collect()
}

impl App {
    pub(super) fn new_tab(&mut self, loc: Loc) {
        let id = self.next_id;
        self.next_id += 1;
        let at = if self.tabs.is_empty() { 0 } else { self.active + 1 };
        self.tabs.insert(at, Tab::new(id, loc));
        // The one that was shown has not moved: the new one is behind it.
        self.show_tab(at);
        self.load(at);
        self.load_marks(at);
    }

    /// Look for icons that were chosen for single files and folders. Only when
    /// a folder is opened, not each time something in it changes.
    pub(super) fn load_marks(&mut self, i: usize) {
        let tab = &self.tabs[i];
        if let Some(p) = tab.loc.folder() {
            self.ask_marks(std::iter::once(p.to_path_buf()).chain(tab.open.iter().cloned()).collect());
        }
    }

    pub(super) fn ask_marks(&mut self, dirs: Vec<PathBuf>) {
        if self.marked.len() > 200 {
            self.marked.clear();
        }
        let out = self.out.clone();
        thread("own-icons", move || {
            for d in dirs {
                let m = custom_icon::list(&d);
                out.send(Msg::Marks(d, m));
            }
        });
    }

    /// Ask for the contents of a tab. What it shows now stays until they come.
    pub(super) fn load(&mut self, i: usize) {
        let disks = self.snapshot();
        let tab = &mut self.tabs[i];
        tab.generation += 1;
        if let Some(s) = tab.search.take() {
            s.cancel.store(true, Relaxed);
        }
        let (id, generation, out) = (tab.id, tab.generation, self.out.clone());
        match tab.loc.clone() {
            Loc::Overview => {
                tab.loading = None;
                self.drives.refresh();
            }
            Loc::Space { root, .. } => {
                tab.loading = None;
                self.ensure_scan(&root, false);
            }
            Loc::Folder(p) => {
                tab.loading = Some(Instant::now());
                let (watcher, open) = (self.watcher.clone(), tab.open.clone());
                thread("list", move || {
                    // Watch first, so nothing is missed in between.
                    for p in std::iter::once(&p).chain(&open) {
                        watcher.add(p);
                    }
                    let o = out.clone();
                    let l =
                        listing::list_tree(&p, &open, |listing| o.send(Msg::Listing { tab: id, generation, listing }));
                    out.send(Msg::Listing { tab: id, generation, listing: l });
                });
            }
            Loc::Recent => {
                tab.loading = Some(Instant::now());
                let watcher = self.watcher.clone();
                thread("list-recent", move || {
                    let file = recent::file();
                    // Watch first, so nothing is missed in between.
                    if let Some(d) = file.parent() {
                        watcher.add(d);
                    }
                    let o = out.clone();
                    let listing = recent::list(&file, |listing| o.send(Msg::Listing { tab: id, generation, listing }));
                    out.send(Msg::Listing { tab: id, generation, listing });
                });
            }
            Loc::Trash => {
                tab.loading = Some(Instant::now());
                let mounts = mounted(&disks);
                thread("list-trash", move || {
                    let listing = trash::list(&trash::all_trashes(mounts.into_iter()));
                    out.send(Msg::Listing { tab: id, generation, listing });
                });
            }
            Loc::Search { root, text } => {
                tab.loading = Some(Instant::now());
                tab.listing = Default::default();
                tab.rows = Default::default();
                tab.clear_selection();
                let progress = Arc::new(search::Progress::default());
                tab.search = Some(progress.clone());
                let hidden = self.cfg.hidden;
                let slow = self.volume_of(&self.snapshot(), &root).is_some_and(|(d, _)| d.rotational);
                thread("search", move || {
                    let o = out.clone();
                    search::search(&root, &text, hidden, slow, &progress, &move |batch| {
                        o.send(Msg::Found { tab: id, generation, batch });
                    });
                    out.send(Msg::SearchDone { tab: id, generation });
                });
            }
        }
        self.settle(id, generation);
    }

    /// Most folders are read in under a millisecond. Waiting a moment for the
    /// answer lets the new folder appear in the very next frame, with no flash
    /// of an empty view in between.
    pub(super) fn settle(&mut self, id: u64, want: u64) {
        let until = Instant::now() + Duration::from_millis(8);
        if !self.tabs.iter().any(|t| t.id == id && t.loading.is_some()) {
            return;
        }
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            let Ok(m) = self.rx.recv_timeout(left) else { return };
            let done = matches!(&m, Msg::Listing { tab, generation, .. } | Msg::SearchDone { tab, generation } if *tab == id && *generation == want);
            self.receive(m);
            if done {
                return;
            }
        }
    }

    pub(super) fn go(&mut self, loc: Loc) {
        if self.tab().loc == loc {
            return self.load(self.active);
        }
        let tab = self.tab_mut();
        let old = std::mem::replace(&mut tab.loc, loc);
        // Typing a new search replaces the last one instead of piling up.
        if !(matches!(old, Loc::Search { .. }) && matches!(tab.loc, Loc::Search { .. })) {
            tab.back.push(old);
        }
        tab.forward.clear();
        self.arrive();
    }

    pub(super) fn arrive(&mut self) {
        let i = self.active;
        let tab = &mut self.tabs[i];
        if tab.loc.lists() {
            tab.listing = Default::default();
            tab.rows = Default::default();
        }
        tab.clear_selection();
        tab.chosen = None;
        tab.filter.clear();
        tab.rename = None;
        tab.unnamed = None;
        tab.open.clear();
        tab.lines = None;
        self.path_edit = None;
        self.quick = None;
        for p in self.thumb_maker.clear() {
            self.thumbs.remove(&p);
        }
        self.load(i);
        self.load_marks(i);
    }

    pub(super) fn step(&mut self, forward: bool) {
        let tab = self.tab_mut();
        let next = if forward { tab.forward.pop() } else { tab.back.pop() };
        let Some(next) = next else { return };
        let old = std::mem::replace(&mut tab.loc, next);
        // Coming back to a folder, select the one just left.
        if let (Loc::Folder(now), Loc::Folder(was)) = (&tab.loc, &old)
            && was.parent() == Some(now)
        {
            tab.want = vec![was.clone()];
        }
        if forward {
            tab.back.push(old)
        } else {
            tab.forward.push(old)
        }
        self.arrive();
    }

    pub(super) fn up(&mut self) {
        match self.tab().loc.clone() {
            Loc::Folder(p) => {
                // The top of a drive leads back to the drives.
                let top = self
                    .volume_at(&self.snapshot(), &p)
                    .is_some_and(|_| p != places::home() && p != Path::new("/home"));
                match p.parent() {
                    Some(up) if !top => {
                        self.tab_mut().want = vec![p.clone()];
                        self.go(Loc::Folder(up.into()));
                    }
                    _ => self.go(Loc::Overview),
                }
            }
            Loc::Space { root, mut rel } => {
                if rel.pop().is_some() {
                    self.go(Loc::Space { root, rel });
                } else {
                    self.go(Loc::Overview);
                }
            }
            Loc::Search { root, .. } => self.go(Loc::Folder(root)),
            Loc::Recent | Loc::Trash => self.go(Loc::Overview),
            Loc::Overview => {}
        }
    }

    pub(super) fn ensure_scan(&mut self, root: &Path, again: bool) {
        static ID: AtomicU64 = AtomicU64::new(0);
        if self.scans.get(root).is_some_and(|s| !again || s.took.is_none()) {
            return;
        }
        // Finished maps are large; keep only a few.
        while self.scans.values().filter(|s| s.took.is_some()).count() >= 4 {
            let oldest = self
                .scans
                .iter()
                .filter(|(p, s)| s.took.is_some() && *p != root)
                .min_by_key(|(_, s)| s.started)
                .map(|(p, _)| p.clone());
            match oldest {
                Some(p) => self.scans.remove(&p),
                None => break,
            };
        }
        let disks = self.snapshot();
        let slow = self.volume_of(&disks, root).is_some_and(|(d, _)| d.rotational);
        let expected = self.volume_at(&disks, root).and_then(|v| v.usage).map(|u| u.used);
        let id = ID.fetch_add(1, Relaxed);
        let progress = Arc::new(scan::Progress::default());
        // While scanning again, the last map stays up.
        let old = self.scans.remove(root).and_then(|s| s.result);
        self.scans.insert(
            root.to_path_buf(),
            Scan {
                id,
                progress: progress.clone(),
                started: Instant::now(),
                took: None,
                expected,
                result: old,
                error: None,
            },
        );
        let (out, root) = (self.out.clone(), root.to_path_buf());
        thread("scan", move || {
            let result = scan::scan(&root, slow, &progress).map_err(|e| e.to_string());
            out.send(Msg::Scanned { root, id, result });
        });
    }

    /// Sizes of the folders in a folder, for the size column.
    pub(super) fn ensure_sizes(&mut self, parent: &Path) {
        if self.sizes.contains_key(parent) {
            return;
        }
        self.sizes.insert(parent.to_path_buf(), None);
        let slow = self.volume_of(&self.snapshot(), parent).is_some_and(|(d, _)| d.rotational);
        let (out, parent) = (self.out.clone(), parent.to_path_buf());
        let progress = Arc::new(scan::Progress::default());
        self.sizing.insert(parent.clone(), progress.clone());
        thread("sizes", move || {
            let sizes = scan::scan(&parent, slow, &progress)
                .map(|d| d.dirs.into_iter().map(|c| (c.name.clone(), c.size)).collect())
                .unwrap_or_default();
            if !progress.cancel.load(Relaxed) {
                out.send(Msg::Sizes { parent, sizes });
            }
        });
    }

    /// Stop adding up folders nobody is looking at any more.
    pub(super) fn stop_unseen_sizes(&mut self) {
        let (tabs, sizes) = (&self.tabs, &mut self.sizes);
        self.sizing.retain(|p, progress| {
            let seen = tabs.iter().any(|t| t.loc.folder() == Some(p) || t.open.contains(p));
            if !seen {
                progress.cancel.store(true, Relaxed);
                sizes.remove(p);
            }
            seen
        });
    }

    pub(super) fn forget_sizes(&mut self) {
        for (_, progress) in self.sizing.drain() {
            progress.cancel.store(true, Relaxed);
        }
        self.sizes.clear();
    }

    pub(super) fn request_column(&mut self, dir: &Path) {
        if self.columns.contains_key(dir) {
            return;
        }
        self.columns.insert(dir.to_path_buf(), Column::default());
        self.reload_column(dir);
        self.ask_marks(vec![dir.to_path_buf()]);
    }

    pub(super) fn reload_column(&self, dir: &Path) {
        let (out, w, dir) = (self.out.clone(), self.watcher.clone(), dir.to_path_buf());
        thread("column", move || {
            w.add(&dir);
            let l = listing::list(&dir, |_| {});
            out.send(Msg::Column(dir, l));
        });
    }

    /// What the list of a place is sorted by, and whether downwards.
    pub(super) fn order(&self, loc: &Loc) -> (SortKey, bool) {
        if *loc == Loc::Recent { self.recent_order } else { (self.cfg.sort, self.cfg.descending) }
    }

    pub(super) fn arrange(&mut self, i: usize) {
        let tab = &self.tabs[i];
        let l = &tab.listing;
        // Nothing has been added up for the folders of a search.
        let known = if matches!(tab.loc, Loc::Folder(_)) { l.dirs.len() } else { 0 };
        let sizes: Vec<_> = l.dirs[..known].iter().map(|d| self.sizes.get(d).and_then(|s| s.as_ref())).collect();
        let find = |i: usize| {
            sizes
                .get(l.entries[i].dir as usize)
                .copied()
                .flatten()
                .and_then(|s| s.get(l.entries[i].file_name()).copied())
        };
        // Recent files, things in the Trash and results of a search are shown even if hidden.
        let hidden = self.cfg.hidden || !matches!(tab.loc, Loc::Folder(_));
        let (sort, descending) = self.order(&tab.loc);
        let rows = listing::arrange(l, sort, descending, hidden, &tab.filter, &find);
        let tab = &mut self.tabs[i];
        // Never act on something that is filtered out of sight.
        if !tab.selected.is_empty() {
            let shown: HashSet<u32> = rows.iter().copied().collect();
            tab.selected.retain(|i| shown.contains(i));
            tab.cursor = tab.cursor.filter(|i| shown.contains(i));
            tab.anchor = tab.anchor.filter(|i| shown.contains(i));
        }
        tab.rows = Arc::new(rows);
        tab.stale_rows = false;
    }

    pub(super) fn arrange_all(&mut self) {
        for t in &mut self.tabs {
            t.stale_rows = true;
        }
        self.columns.clear();
    }
}
