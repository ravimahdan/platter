//! What the threads send back, and what is said to the user.

use super::*;

impl App {
    pub(super) fn receive(&mut self, m: Msg) {
        match m {
            Msg::Listing { tab, generation, listing } => {
                let Some(i) = self.tabs.iter().position(|t| t.id == tab && t.generation == generation) else { return };
                let tab = &mut self.tabs[i];
                let complete = listing.complete;
                if complete {
                    tab.loading = None;
                }
                tab.replace_listing(listing);
                self.links.clear();
                self.arrange(i);
                self.prune_watches();
                let tab = &mut self.tabs[i];
                let there = tab.single().map(|n| tab.listing.path_of(n as usize));
                let found = tab.unnamed.is_some() && tab.unnamed == there;
                if found || complete {
                    tab.unnamed = None;
                }
                // Unless something else is being typed by now.
                if found && i == self.active && self.path_edit.is_none() && self.dialog.is_none() {
                    self.run(Action::StartRename);
                }
            }
            Msg::Column(p, l) => {
                let (sort, descending) = self.order(&Loc::Folder(p.clone()));
                let rows = listing::arrange(&l, sort, descending, self.cfg.hidden, "", &|_| None);
                let mut folders: Vec<u32> = rows.iter().copied().filter(|&i| l.entries[i as usize].is_dir()).collect();
                if sort != SortKey::Name || descending {
                    folders
                        .sort_by(|&a, &b| listing::natural(&l.entries[a as usize].name, &l.entries[b as usize].name));
                }
                let folders = Some(Arc::new(folders));
                self.columns.insert(p, Column { listing: Arc::new(l), rows: Arc::new(rows), folders });
            }
            Msg::Changed(p) => {
                let recent = recent::file().parent() == Some(&p);
                for i in 0..self.tabs.len() {
                    let t = &self.tabs[i];
                    if t.loc.folder() == Some(&p) || t.open.contains(&p) || (recent && t.loc == Loc::Recent) {
                        self.load(i);
                    }
                }
                if self.columns.contains_key(&p) {
                    self.reload_column(&p);
                }
            }
            Msg::Drives => {
                self.look_at_kept();
                // A tab on a drive that was unplugged goes back to the start.
                for i in 0..self.tabs.len() {
                    if let Loc::Folder(p) = &self.tabs[i].loc
                        && self.tabs[i].listing.error.is_some()
                    {
                        let (out, id, p) = (self.out.clone(), self.tabs[i].id, p.clone());
                        thread("gone", move || {
                            if !p.exists() {
                                out.send(Msg::Gone(id, p));
                            }
                        });
                    }
                }
            }
            Msg::Desktop(d) => {
                if d != self.desktop {
                    self.desktop = d;
                    self.apply_look();
                }
                self.fit_app_icon();
            }
            Msg::Looks(l) => self.follow(&l),
            Msg::Icon(d) => self.sys.accept(&self.out.ctx, d),
            Msg::IconThemes(v) => self.icon_themes = Lookup::Done(v),
            Msg::Programs(v) => self.all_programs = Lookup::Done(Arc::new(v)),
            Msg::Kept { id, bookmarks, missing } => {
                // An answer from before the last change would undo it.
                if id == self.kept_id {
                    (self.bookmarks, self.missing) = (bookmarks, missing);
                }
            }
            Msg::Actions(v) => self.custom = v,
            Msg::MenuAsked(id, more) => {
                if id == self.menu.id {
                    self.more_in_menu(more);
                }
            }
            Msg::Failed(e) => self.say_error(e),
            Msg::Connected(id, r) => self.connected(id, r),
            Msg::KeyFile(dev, r) => self.key_file(&dev, r),
            Msg::Unlocked(id, dev, r) => self.unlocked(id, &dev, r),
            Msg::NamesBack(t) => {
                // Two messages would hide one another, and this one needs a look.
                if let Some((was, now)) = t.renamed_else.first() {
                    self.say_error(format!(
                        "Platter was cut short the last time. “{}” is called “{}” now, as its name was taken.",
                        fmt::name(was),
                        fmt::name(now)
                    ));
                } else if let Some(p) = t.kept.first() {
                    let more = match t.kept.len() {
                        1 => String::new(),
                        n => format!(" The same goes for {} more.", n - 1),
                    };
                    self.say_error(format!(
                        "Platter was cut short the last time. Another program had put something into an unfinished copy, or changed it. It was kept: {}.{more}",
                        p.display()
                    ));
                } else {
                    let n = what(&t.renamed);
                    self.say(format!("Platter was cut short the last time. {n} got the old name back."), false);
                }
            }
            Msg::Unsaved(e, v) => {
                self.views.give_back(v);
                // Said once: it would come again with every setting.
                if !self.told_unsaved {
                    self.told_unsaved = true;
                    self.say_error(format!("Your settings could not be saved: {e}"));
                }
            }
            Msg::Found { tab, generation, batch } => {
                let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab && t.generation == generation) else { return };
                let l = Arc::make_mut(&mut t.listing);
                let dir = l.dirs.len() as u32;
                l.dirs.push(batch.dir);
                l.entries.extend(batch.entries.into_iter().map(|mut e| {
                    e.dir = dir;
                    e
                }));
                t.stale_rows = true;
            }
            Msg::SearchDone { tab, generation } => {
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab && t.generation == generation) {
                    t.loading = None;
                    Arc::make_mut(&mut t.listing).complete = true;
                }
            }
            Msg::Scanned { root, id, result } => {
                if let Some(s) = self.scans.get_mut(&root).filter(|s| s.id == id) {
                    s.took = Some(s.started.elapsed());
                    match result {
                        Ok(d) => s.result = Some(Arc::new(d)),
                        Err(e) => s.error = Some(e),
                    }
                }
            }
            Msg::Sizes { parent, sizes } => {
                self.sizing.remove(&parent);
                self.sizes.insert(parent.clone(), Some(sizes));
                for t in &mut self.tabs {
                    t.stale_rows |= t.loc.folder() == Some(&parent) || t.open.contains(&parent);
                }
            }
            Msg::Thumb(t) => {
                let state = match t.image {
                    Some((w, h, px)) => {
                        let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px);
                        let tex = self.out.ctx.load_texture(
                            "thumb",
                            img,
                            egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
                        );
                        Thumb::Ready { tex, size: egui::vec2(w as f32, h as f32), mtime: t.mtime, used: self.frame }
                    }
                    None => Thumb::Nothing(t.mtime),
                };
                self.thumbs.insert(t.path, state);
                self.trim_thumbs();
            }
            Msg::Preview { path, mtime, loaded } => {
                if let Some(v) = self.previews.get_mut(&path).filter(|v| v.mtime == mtime) {
                    v.accept(&self.out.ctx, loaded);
                }
            }
            Msg::Mounted { dev, open, result } => {
                self.busy.remove(&dev);
                self.drives.refresh();
                match result {
                    Ok(p) if open => self.go(Loc::Folder(p)),
                    Ok(_) => {}
                    Err(e) => self.say_error(format!("Could not open the drive: {e}")),
                }
            }
            Msg::Released { dev, said } => {
                self.busy.remove(&dev);
                self.drives.refresh();
                match said {
                    Ok(s) => self.say(s, false),
                    Err(e) => self.say_error(e),
                }
            }
            Msg::Say(s) => self.say(s, false),
            Msg::Pasted { items, to, cut } => self.pasted(items, to, cut),
            Msg::Job(e) => self.job_event(e),
            Msg::Did(d) => self.did(d),
            Msg::Gone(id, p) => {
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id && t.loc.folder() == Some(&p)) {
                    t.loc = Loc::Overview;
                    t.listing = Default::default();
                }
            }
            Msg::Folders(id, path, found) => {
                if let Some(Dialog::Where(w)) = &mut self.dialog {
                    w.accept(id, path, found);
                }
            }
            Msg::Apps(key, v) => {
                self.programs.insert(key, Some(v));
            }
            Msg::NewFiles(v) => self.new_files = Some(v),
            Msg::LinkTo(p, to) => drop(self.links.insert(p, to)),
            Msg::Counted(p, mtime, n) => {
                self.counts.insert(p, (mtime, Some(n)));
            }
            Msg::Marks(d, m) => {
                if m.is_empty() {
                    self.marked.remove(&d);
                } else {
                    self.marked.insert(d, m);
                }
            }
            Msg::Props(id, found) => {
                let Some(Dialog::Props(p)) = &mut self.dialog else { return };
                if let Some(picture) = p.accept(id, found) {
                    let to = p.items[0].clone();
                    self.run(Action::SetIcon(to, picture.to_str().map(String::from)));
                }
            }
            Msg::Look(id, s) => self.quick_accept(id, s),
            Msg::AppsChanged => self.programs.clear(),
        }
    }

    pub(super) fn trim_thumbs(&mut self) {
        const MOST: usize = 500;
        if self.thumbs.len() <= MOST + 100 {
            return;
        }
        let mut ages: Vec<u64> = self
            .thumbs
            .values()
            .filter_map(|t| if let Thumb::Ready { used, .. } = t { Some(*used) } else { None })
            .collect();
        if ages.len() > MOST {
            ages.sort_unstable();
            let cut = ages[ages.len() - MOST];
            self.thumbs.retain(|_, t| !matches!(t, Thumb::Ready { used, .. } if *used < cut));
        }
    }

    pub(super) fn prune_watches(&self) {
        let mut keep: HashSet<PathBuf> =
            self.tabs.iter().filter_map(|t| t.loc.folder().map(Path::to_path_buf)).collect();
        keep.extend(self.tabs.iter().flat_map(|t| t.open.iter().cloned()));
        keep.extend(self.columns.keys().cloned());
        if self.tabs.iter().any(|t| t.loc == Loc::Recent) {
            keep.extend(recent::file().parent().map(Path::to_path_buf));
        }
        self.watcher.retain(&keep);
    }

    pub(super) fn say(&mut self, text: String, undo: bool) {
        self.toast = Some(Toast { text, undo, error: false, until: Instant::now() + Duration::from_secs(6) });
    }
    pub(super) fn say_error(&mut self, text: String) {
        self.toast = Some(Toast { text, undo: false, error: true, until: Instant::now() + Duration::from_secs(9) });
    }
}
