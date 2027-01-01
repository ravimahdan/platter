//! Everything the user can do, carried out in one place.
//!
//! While the window is painted nothing is changed. A click or a key only adds
//! an [`Action`] to a list, and `App::run` goes through it afterwards.

use super::*;

/// Files that were opened show up under Recent, here and in other programs. Not as
/// root, whose list nobody looks at, and not if the desktop is not to remember them.
fn note_recent(root: bool, paths: &[PathBuf]) {
    if !root
        && desktop::remembers_files()
        && let Err(e) = recent::add(&recent::file(), paths)
    {
        log::warn!("the list of recent files was left as it is: {}", e.kind());
    }
}

impl App {
    fn ask_where(&mut self, purpose: Purpose, items: Vec<PathBuf>, names: Vec<String>) {
        let here = self
            .tab()
            .loc
            .folder()
            .map(Path::to_path_buf)
            .or_else(|| items.first()?.parent().map(Path::to_path_buf))
            .unwrap_or_else(places::home);
        self.next_id += 1;
        let w = chooser::Where::new(self.next_id, purpose, items, names, here, &self.out);
        self.show(Dialog::Where(Box::new(w)));
    }

    pub(super) fn run(&mut self, a: Action) {
        match a {
            Action::Go(l) => self.go(l),
            Action::GoSelect(p) => {
                if let Some(d) = p.parent() {
                    let d = d.to_path_buf();
                    self.tab_mut().want = vec![p];
                    self.go(Loc::Folder(d));
                }
            }
            Action::NewTab(l) => self.new_tab(l),
            Action::CloseTab(i) => {
                if self.tabs.len() == 1 {
                    return self.out.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                let t = self.tabs.remove(i);
                if let Some(s) = t.search {
                    s.cancel.store(true, Relaxed);
                }
                // One of two sides: the other one now has all the room.
                if let Some(p) = self.panes.take_if(|p| p.contains(&t.id)) {
                    let other = self.tabs.iter().position(|q| p.contains(&q.id)).unwrap_or(0);
                    self.active = other;
                    return self.prune_watches();
                }
                if self.active > i || self.active == self.tabs.len() {
                    self.active -= 1;
                }
                self.prune_watches();
            }
            Action::SwitchTab(i) => {
                if i < self.tabs.len() {
                    self.show_tab(i);
                    self.path_edit = None;
                }
            }
            Action::Back => self.step(false),
            Action::Forward => self.step(true),
            Action::Up => self.up(),
            Action::Reload => {
                if let Loc::Space { root, .. } = self.tab().loc.clone() {
                    self.ensure_scan(&root, true);
                } else {
                    self.forget_sizes();
                    self.columns.clear();
                    self.load(self.active);
                    self.load_marks(self.active);
                }
            }
            Action::Rescan => {
                if let Loc::Space { root, .. } = self.tab().loc.clone() {
                    self.ensure_scan(&root, true);
                }
            }
            Action::OpenSelection => {
                let tab = self.tab();
                if matches!(tab.loc, Loc::Trash) {
                    return self.say("Restore an item to open it.".into(), false);
                }
                let picked: Vec<(PathBuf, bool)> = tab
                    .rows
                    .iter()
                    .filter(|i| tab.selected.contains(i))
                    .map(|&i| (tab.listing.path_of(i as usize), tab.listing.entries[i as usize].is_dir()))
                    .collect();
                if let [(p, true)] = &picked[..] {
                    return self.go(Loc::Folder(p.clone()));
                }
                if picked.len() > 20 {
                    return self
                        .say_error(format!("That would open {} windows. Select 20 items or fewer.", picked.len()));
                }
                for (p, dir) in picked {
                    if dir { self.new_tab(Loc::Folder(p)) } else { self.run(Action::OpenPath(p)) }
                }
            }
            Action::OpenPath(p) => {
                let (out, root) = (self.out.clone(), self.is_root);
                thread("open", move || match apps::open(&p) {
                    Ok(()) => note_recent(root, &[p]),
                    Err(e) => out.send(Msg::Failed(format!("Could not open “{}”: {e}", fmt::name(&p)))),
                });
            }
            Action::OpenWith(app, paths) => {
                let (out, root) = (self.out.clone(), self.is_root);
                thread("open", move || match apps::open_with(&app, &paths) {
                    Ok(()) => note_recent(root, &paths),
                    Err(e) => out.send(Msg::Failed(format!("Could not start {}: {e}", app.name))),
                });
            }
            Action::Terminal(p) => {
                if let Err(e) = apps::terminal(&p) {
                    self.say_error(e.to_string());
                }
            }
            Action::Mount { dev, open } => {
                if self.busy.insert(dev.clone()) {
                    let out = self.out.clone();
                    thread("mount", move || {
                        let result = drives::mount(&dev);
                        out.send(Msg::Mounted { dev, open, result });
                    });
                }
            }
            Action::Unlock { dev, name } => self.ask_to_unlock(dev, name),
            Action::Unmount(dev) => {
                self.leave_drive(|v| v.dev == dev);
                if self.busy.insert(dev.clone()) {
                    let out = self.out.clone();
                    thread("unmount", move || {
                        let said = drives::unmount(&dev)
                            .map(|()| "Unmounted.".into())
                            .map_err(|e| format!("Could not unmount: {e}"));
                        out.send(Msg::Released { dev, said });
                    });
                }
            }
            Action::Eject(disk) => {
                self.leave_drive(|v| disk.volumes.iter().any(|w| w.dev == v.dev));
                if self.busy.insert(disk.id.clone()) {
                    let out = self.out.clone();
                    thread("eject", move || {
                        let said = drives::eject(&disk)
                            .map(|()| format!("{} can be unplugged now.", disk.model))
                            .map_err(|e| format!("Could not eject {}: {e}", disk.model));
                        out.send(Msg::Released { dev: disk.id, said });
                    });
                }
            }
            Action::Copy => self.put_on_clipboard(false),
            Action::Cut => self.put_on_clipboard(true),
            Action::Paste => self.paste(None),
            Action::PastePaths(items) => {
                if let Some(to) = self.tab().loc.folder().map(Path::to_path_buf) {
                    self.transfer(items, to, false);
                }
            }
            Action::Drop { items, to } => {
                // As on a Mac: move within a drive, copy to another one.
                let disks = self.snapshot();
                let dev = |p: &Path| self.volume_of(&disks, p).map(|(_, v)| v.dev.clone());
                let m = self.out.ctx.input(|i| i.modifiers);
                let same = items.first().is_some_and(|p| dev(p) == dev(&to));
                let moving = if m.ctrl { false } else { m.shift || same };
                let items: Vec<PathBuf> = items.into_iter().filter(|p| *p != to && p.parent() != Some(&to)).collect();
                if !items.is_empty() {
                    self.transfer(items, to, moving);
                }
            }
            Action::Transfer { items, to, moving } => {
                if !items.is_empty() {
                    self.transfer(items, to, moving);
                }
            }
            Action::Duplicate(items) => {
                let n = what(&items);
                let pairs: Vec<(PathBuf, PathBuf)> =
                    items.into_iter().filter_map(|p| Some((p.clone(), p.parent()?.to_path_buf()))).collect();
                if !pairs.is_empty() {
                    self.begin(
                        Op::Transfer { pairs, moving: false, conflict: Conflict::KeepBoth },
                        format!("Duplicate {n}"),
                        format!("Duplicated {n}."),
                    );
                }
            }
            Action::Link { items, to } => {
                if !items.is_empty() {
                    let n = what(&items);
                    self.begin(Op::Link { items, to }, format!("Make a link to {n}"), format!("Made a link to {n}."));
                }
            }
            Action::Extract { items, to, own_folder } => {
                if !items.is_empty() {
                    let n = what(&items);
                    let done = format!("Extracted {n} to {}.", self.name_of(&to));
                    self.begin(Op::Unpack { items, to, own_folder }, format!("Extract {n}"), done);
                }
            }
            Action::TakeOut { archive, names, to: Some(to) } => {
                if !names.is_empty() {
                    let n = match &names[..] {
                        [one] => format!("“{}”", one.rsplit('/').next().unwrap_or(one)),
                        many => fmt::plural(many.len() as u64, "item", "items"),
                    };
                    let done = format!("Extracted {n} to {}.", self.name_of(&to));
                    self.begin(Op::TakeOut { archive, names, to }, format!("Extract {n}"), done);
                }
            }
            Action::TakeOut { archive, names, to: None } => self.ask_where(Purpose::Extract, vec![archive], names),
            Action::AskCompress(items) => {
                if let Some(p) = dialogs::Packing::new(items, self.cfg.archive) {
                    self.show(Dialog::Compress(Box::new(p)));
                }
            }
            Action::Compress(m) => {
                self.cfg.archive = m.format;
                let (n, name) = (what(&m.items), fmt::name(&m.to));
                self.begin(Op::Pack(*m), format!("Compress {n}"), format!("Compressed {n} into “{name}”."));
            }
            Action::AskWhere(purpose, items) => self.ask_where(purpose, items, Vec::new()),
            Action::TryAgain(id) => self.try_again(id),
            Action::ShowJobs => {
                self.jobs_open = !self.jobs_open;
                self.jobs_hidden = false;
            }
            Action::Trash(items) => {
                if !items.is_empty() {
                    self.select_neighbour();
                    let n = what(&items);
                    self.begin(Op::Trash(items), format!("Move {n} to Trash"), format!("Moved {n} to Trash."));
                }
            }
            // The answer will be about the items that are there now, not about
            // whatever has their names by then. So look at them first.
            Action::AskDelete(items) => {
                if !items.is_empty() {
                    // In the Trash, only what really is in it.
                    let look = if matches!(self.tab().loc, Loc::Trash) { trash::seen } else { Seen::at };
                    self.quickly("look", move || {
                        let (mut seen, mut errors) = (Vec::new(), Vec::new());
                        for p in items {
                            match look(p.clone()) {
                                Ok(s) => seen.push(s),
                                Err(e) => errors.push((p, ops::explain(&e))),
                            }
                        }
                        Did::ToDelete { what: Deleting { items: seen, trash_of: None }, errors }
                    });
                }
            }
            Action::Delete(Deleting { items, trash_of }) => {
                let n = what(&items.iter().map(|s| s.path.clone()).collect::<Vec<_>>());
                let op = match trash_of {
                    Some(drives) => Op::EmptyTrash { items, drives },
                    None => Op::DeleteThese(items),
                };
                self.begin(op, format!("Delete {n}"), format!("Deleted {n}."));
            }
            Action::Restore(items) => {
                if !items.is_empty() {
                    let n = what(&items);
                    self.begin(
                        Op::Restore { items, conflict: Conflict::Ask },
                        format!("Restore {n}"),
                        format!("Restored {n}."),
                    );
                }
            }
            // Can be asked for from anywhere, so what is in this tab says nothing
            // about the Trash.
            Action::AskEmptyTrash => {
                let mounts = loading::mounted(&self.snapshot());
                self.quickly("look", move || {
                    let (items, errors) = trash::everything(&trash::all_trashes(mounts.iter().cloned()));
                    Did::ToDelete { what: Deleting { items, trash_of: Some(mounts) }, errors }
                });
            }
            Action::StartRename => {
                let tab = self.tab_mut();
                if matches!(tab.loc, Loc::Trash) {
                    return;
                }
                if tab.selected.len() > 1 {
                    let names =
                        tab.rows.iter().filter(|i| tab.selected.contains(i)).map(|&i| &tab.listing.entries[i as usize]);
                    let names = names.map(|e| (e.file_name().to_string_lossy().into_owned(), e.is_dir())).collect();
                    let items = tab.paths();
                    self.show(Dialog::Rename(Box::new(dialogs::Many { items, names, plan: Default::default() })));
                } else if let Some(i) = tab.single() {
                    let text = tab.listing.entries[i as usize].name.to_string();
                    tab.rename = Some(tab::Rename { entry: i, text, focused: false, drawn: 0 });
                    tab.reveal = true;
                }
            }
            Action::FinishRename(path, name, sure) => {
                self.tab_mut().rename = None;
                let name = name.trim_end_matches('\n').to_string();
                if !sure && let Some((old, new)) = dialogs::other_ending(&fmt::name(&path), &name) {
                    return self.show(Dialog::Ending { path, name, old, new });
                }
                self.quickly("rename", move || Did::Renamed(ops::rename(&path, &name)));
            }
            Action::RenameMany(list) => self.quickly("rename", move || {
                let to = list.iter().map(|(p, n)| p.with_file_name(n)).collect();
                Did::RenamedMany { to, result: ops::rename_many(&list) }
            }),
            Action::NewFolder => self.create(|dir| ops::create_free(dir, "New folder", true, b"", false)),
            Action::NewFile(f) => self.create(move |dir| {
                let b = f.read().map_err(|e| format!("the template cannot be read: {}", ops::why(&e)))?;
                ops::create_free(dir, &f.name, false, &b, f.program)
            }),
            Action::OpenTemplates => match places::user_dir("XDG_TEMPLATES_DIR", "Templates") {
                Some(d) => match std::fs::create_dir_all(&d) {
                    Ok(()) => {
                        // The settings have a button for it, and would cover the folder.
                        self.dialog.take_if(|d| matches!(d, Dialog::Settings(_)));
                        self.new_tab(Loc::Folder(d));
                        self.say("Put any file into this folder, and it shows up under “New”.".into(), false);
                    }
                    Err(e) => self.say_error(format!("Could not make the Templates folder: {e}")),
                },
                None => self.say_error("Your desktop has no Templates folder set.".into()),
            },
            Action::Undo => match self.undo.pop() {
                Some(u) => {
                    self.toast = None;
                    let label = u.label.to_lowercase();
                    self.begin(Op::Undo(u), format!("Undo {label}"), format!("Undone: {label}."));
                }
                None => self.say("Nothing to undo.".into(), false),
            },
            Action::SelectAll => {
                let tab = self.tab_mut();
                tab.by_hand();
                tab.selected = tab.rows.iter().copied().collect();
                tab.cursor = tab.cursor.or(tab.rows.first().copied());
            }
            Action::CopyText(s) => self.out.ctx.copy_text(s),
            Action::Pin(p) => {
                let at = self.cfg.pinned.len();
                self.run(Action::Place { section: Section::Pinned, at, what: Placed::Folders(vec![p]) });
            }
            Action::Bookmark(p) => {
                let uri = thumbs::uri(&p);
                if self.bookmarks.iter().any(|b| b.0.path.as_ref() == Some(&p)) {
                    self.run(Action::Unplace(Section::Bookmarks, uri));
                } else {
                    let at = self.bookmarks.len();
                    self.run(Action::Place { section: Section::Bookmarks, at, what: Placed::Folders(vec![p]) });
                }
            }
            Action::Place { section, at, what } => {
                let key = if section == Section::Pinned { "pinned" } else { "bookmarks" };
                if let Placed::Folders(p) = &what {
                    // Folded away, nobody would see that it worked.
                    self.cfg.closed.remove(key);
                    let word = if section == Section::Pinned { "Pinned" } else { "Bookmarked" };
                    let name = if let [one] = &p[..] { format!("“{}”", self.name_of(one)) } else { self::what(p) };
                    self.say(format!("{word} {name}."), false);
                }
                match section {
                    Section::Pinned => {
                        let mut l: Vec<Bookmark> = self.cfg.pinned.iter().map(|p| Bookmark::new(p)).collect();
                        put(&mut l, at, what);
                        self.cfg.pinned = l.into_iter().filter_map(|b| b.path).collect();
                        self.look_at_kept();
                    }
                    Section::Bookmarks => {
                        let names: HashMap<PathBuf, String> = if let Placed::Folders(p) = &what {
                            p.iter().map(|p| (p.clone(), self.name_of(p))).collect()
                        } else {
                            HashMap::new()
                        };
                        self.change_bookmarks(|l| {
                            put(l, at, what);
                            // A drive's folder is often called 4A16-6EAB. Other
                            // programs should show its real name as well.
                            for b in l.iter_mut().filter(|b| b.label.is_none()) {
                                b.label =
                                    b.path.as_ref().and_then(|p| names.get(p)).filter(|n| **n != b.name()).cloned();
                            }
                        });
                    }
                }
            }
            Action::Unplace(Section::Pinned, uri) => self.cfg.pinned.retain(|p| thumbs::uri(p) != uri),
            Action::Unplace(Section::Bookmarks, uri) => self.change_bookmarks(|l| l.retain(|b| b.uri != uri)),
            Action::LabelBookmark(uri, name) => self.show(Dialog::Label { uri, name }),
            Action::SetLabel(uri, name) => self.change_bookmarks(|l| {
                for b in l.iter_mut().filter(|b| b.uri == uri) {
                    b.label = None;
                    // Called the same as the folder, it follows the folder.
                    b.label = Some(name.clone()).filter(|n| !n.is_empty() && *n != b.name());
                }
            }),
            Action::OpenUri(u) if servers::knows(&u) => self.connect(Login::read(&u)),
            Action::Connect(l) => self.connect(l),
            Action::OpenUri(u) => {
                let out = self.out.clone();
                thread("open", move || {
                    if let Err(e) = apps::open_uri(&u) {
                        out.send(Msg::Failed(format!("Could not open the address: {e}")));
                    }
                });
            }
            Action::Sort(k) => {
                let (sort, descending) = self.order(&self.tab().loc);
                let new = (k, if sort == k { !descending } else { k.starts_descending() });
                if self.tab().loc == Loc::Recent {
                    self.recent_order = new;
                } else {
                    (self.cfg.sort, self.cfg.descending) = new;
                }
                self.arrange_all();
            }
            Action::View(v) => {
                self.cfg.view = v;
                self.tab_mut().reveal = true;
                if v != View::List {
                    // Only a list can show a folder inside a folder.
                    for i in 0..self.tabs.len() {
                        if !std::mem::take(&mut self.tabs[i].open).is_empty() {
                            self.load(i);
                        }
                    }
                }
            }
            Action::Look(l) => {
                self.look = None;
                self.cfg.look = l;
                self.apply_look();
            }
            Action::Icons(i) => {
                self.cfg.icons = i;
                self.apply_look();
            }
            Action::AppIcon => self.fit_app_icon(),
            Action::Dates(d) => {
                self.cfg.dates = d;
                self.apply_look();
                self.fit_dates();
            }
            Action::Zoom(by) => {
                let (steps, usual): (&[f32], _) = match self.cfg.view {
                    View::Icons => (&[32.0, 48.0, 64.0, 80.0, 96.0, 128.0, 160.0, 192.0, 224.0, 256.0], 96.0),
                    View::Tiles => (&[32.0, 40.0, 48.0, 64.0, 80.0, 96.0, 128.0], 48.0),
                    _ => (&[16.0, 18.0, 24.0, 32.0, 48.0, 64.0, 80.0, 96.0], 18.0),
                };
                let (v, _) = self.cfg.size();
                let next = match by {
                    0 => Some(usual),
                    1.. => steps.iter().copied().find(|s| *s > *v + 0.5),
                    _ => steps.iter().copied().rfind(|s| *s < *v - 0.5),
                };
                *v = next.unwrap_or(*v);
            }
            Action::OpenInPlace(p, open) => {
                let tab = self.tab_mut();
                tab.open.retain(|q| *q != p);
                if open {
                    tab.open.push(p.clone());
                    self.ask_marks(vec![p]);
                }
                self.load(self.active);
            }
            Action::Split => match self.panes {
                Some(p) => {
                    let me = self.tab().id;
                    if let Some(i) = self.tabs.iter().position(|t| t.id != me && p.contains(&t.id)) {
                        self.run(Action::CloseTab(i));
                    }
                    self.panes = None;
                }
                None => {
                    let left = self.active;
                    self.new_tab(self.tabs[left].loc.clone());
                    self.panes = Some([self.tabs[left].id, self.tabs[self.active].id]);
                    self.active = left;
                }
            },
            Action::PasteInto { items, to, moving } => {
                if moving {
                    self.move_clip(&to);
                } else {
                    self.transfer(items, to, false);
                }
            }
            Action::Send { items, to, moving } => {
                self.transfer(items, to, moving);
            }
            Action::NewWindow => {
                let here = self.tab().loc.folder().map(Path::to_path_buf);
                if let Err(e) = apps::another_window(here.as_deref()) {
                    self.say_error(format!("Could not open another window: {e}"));
                }
            }
            Action::FullScreen => {
                let on = self.out.ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                self.out.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!on));
            }
            Action::SearchBelow => {
                self.search_below();
                for a in std::mem::take(&mut self.actions) {
                    self.run(a);
                }
            }
            Action::AsRoot(p) => {
                let (out, dark) = (self.out.clone(), self.t.dark);
                let (tx, looks) = mpsc::channel();
                let _ = tx.send(self.looks(true));
                self.followed = self.looks(false);
                self.followers.push(tx);
                thread("root", move || {
                    if let Err(e) = apps::open_as_root(&p, dark, looks) {
                        out.send(Msg::Failed(format!("Could not open as root: {e}")));
                    }
                });
            }
            Action::OtherApp(paths) => self.show(Dialog::OtherApp { paths, find: String::new() }),
            Action::Custom(a, sel, here) => {
                let out = self.out.clone();
                thread("action", move || {
                    if let Err(e) = a.run(&sel, &here) {
                        out.send(Msg::Failed(format!("{}: {e}", a.name)));
                    }
                });
            }
            Action::EditAction(a) => self.show(Dialog::Action(Box::new(dialogs::Editor::new(Some(*a))))),
            Action::NewAction { space } => {
                let mut e = dialogs::Editor::new(None);
                e.a.on_space = space;
                self.show(Dialog::Action(Box::new(e)));
            }
            Action::ManageActions => self.show_over(Dialog::Actions),
            Action::SaveAction(a) => match actions::save(&a) {
                Ok(_) => {
                    self.load_actions();
                    self.say(format!("Saved. “{}” is in the right-click menu now.", a.name), false);
                }
                Err(e) => self.say_error(format!("Could not save it: {e}")),
            },
            Action::RemoveAction(f) => match trash::trash(&f) {
                Ok(_) => {
                    self.custom.retain(|a| a.file != f);
                    self.load_actions();
                }
                Err(e) => self.say_error(format!("Could not remove it: {e}")),
            },
            Action::NemoActions(on) => {
                self.cfg.nemo_actions = on;
                self.load_actions();
            }
            Action::ToggleHidden => {
                self.cfg.hidden = !self.cfg.hidden;
                self.arrange_all();
                if matches!(self.tab().loc, Loc::Search { .. }) {
                    self.load(self.active);
                }
            }
            Action::TogglePreview => self.cfg.preview = !self.cfg.preview,
            Action::ToggleSizes => {
                self.cfg.folder_sizes = !self.cfg.folder_sizes;
                if !self.cfg.folder_sizes {
                    self.forget_sizes();
                    self.arrange_all();
                }
            }
            Action::QuickLook => self.toggle_quick(),
            Action::ToggleSide => {
                if self.narrow {
                    self.side_peek = !self.side_peek;
                } else {
                    self.cfg.side_shown = !self.cfg.side_shown;
                }
            }
            Action::Properties(items) => {
                let Some(first) = items.first().cloned() else { return };
                if let Some(d) = first.parent().filter(|d| !self.marked.contains_key(*d)) {
                    self.ask_marks(vec![d.to_path_buf()]);
                }
                let slow = self.volume_of(&self.snapshot(), &first).is_some_and(|(d, _)| d.rotational);
                self.next_id += 1;
                self.show(Dialog::Props(Box::new(props::Props::new(items, self.next_id, slow, &self.out))));
            }
            Action::Settings => self.show(Dialog::Settings(Default::default())),
            Action::Shortcuts => self.show_over(Dialog::Shortcuts),
            Action::AppSize(by) => {
                let now = self.cfg.app_size;
                self.cfg.app_size = match by {
                    0 => 1.0,
                    1.. => APP_SIZES.into_iter().find(|s| *s > now + 0.01).unwrap_or(now),
                    _ => APP_SIZES.into_iter().rfind(|s| *s < now - 0.01).unwrap_or(now),
                };
                self.out.ctx.set_zoom_factor(self.cfg.app_size);
                self.say(format!("App size {:.0} %", self.cfg.app_size * 100.0), false);
                if let Some(t) = &mut self.toast {
                    t.until = Instant::now() + Duration::from_millis(1500);
                }
            }
            Action::OwnFrame(on) => {
                self.cfg.own_frame = on;
                self.out.ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(!on));
            }
            Action::SetMode(p, mode) => self.quickly("rights", move || {
                let label = format!("Change permissions of {}", what(std::slice::from_ref(&p)));
                Did::Rights(ops::set_mode(&p, mode, &label).map_err(|e| ops::why(&e)))
            }),
            Action::SetGroup(p, gid) => {
                self.quickly("group", move || Did::Group(perms::set_group(&p, gid).map_err(|e| ops::why(&e))))
            }
            Action::SetOwner(p, id, uid) => {
                self.quickly("owner", move || Did::Owner(perms::set_owner(&p, &id, uid)));
            }
            Action::Spread(root) => {
                let n = what(std::slice::from_ref(&root));
                self.begin(
                    Op::Access { root },
                    format!("Change permissions in {n}"),
                    format!("Everything in {n} has the same permissions now."),
                );
            }
            Action::DefaultApp(mime, app) => {
                let out = self.out.clone();
                thread("default-app", move || {
                    out.send(match apps::set_default(&mime, &app) {
                        Ok(()) => Msg::AppsChanged,
                        Err(e) => Msg::Failed(format!("Could not choose {}: {e}", app.name)),
                    })
                });
            }
            Action::SetIcon(p, icon) => {
                let (Some(dir), Some(name)) = (p.parent(), p.file_name()) else { return };
                let here = self.marked.entry(dir.into()).or_default();
                match &icon {
                    Some(i) => here.insert(name.into(), i.clone()),
                    None => here.remove(name),
                };
                let out = self.out.clone();
                thread("own-icon", move || {
                    if let Err(e) = custom_icon::set(&p, icon.as_deref()) {
                        out.send(Msg::Failed(format!("Could not change the icon: {e}")));
                    }
                });
            }
        }
    }

    /// Make something new here and let its name be typed right away.
    pub(super) fn create(&mut self, f: impl FnOnce(&Path) -> Result<(PathBuf, Undo), String> + Send + 'static) {
        let Some(dir) = self.tab().loc.folder().map(Path::to_path_buf) else { return };
        self.quickly("create", move || Did::Made { result: f(&dir), dir });
    }

    /// After removing items, continue from the one below, not from the top.
    pub(super) fn select_neighbour(&mut self) {
        let tab = self.tab_mut();
        let Some(last) = tab.rows.iter().rposition(|i| tab.selected.contains(i)) else { return };
        let next =
            tab.rows[last + 1..].first().or_else(|| tab.rows[..last].iter().rev().find(|i| !tab.selected.contains(i)));
        if let Some(&n) = next {
            tab.want = vec![tab.listing.path_of(n as usize)];
        }
    }

    /// Step out of a drive before it is unmounted, or it would be "in use".
    pub(super) fn leave_drive(&mut self, which: impl Fn(&Volume) -> bool) {
        let disks = self.snapshot();
        let mounts: Vec<PathBuf> =
            disks.iter().flat_map(|d| &d.volumes).filter(|v| which(v)).filter_map(|v| v.mount.clone()).collect();
        for t in &mut self.tabs {
            let on = match &t.loc {
                Loc::Folder(p) | Loc::Search { root: p, .. } | Loc::Space { root: p, .. } => {
                    mounts.iter().any(|m| p.starts_with(m))
                }
                _ => false,
            };
            if on {
                t.loc = Loc::Overview;
                t.open.clear();
                t.listing = Default::default();
                t.rows = Default::default();
                t.clear_selection();
                if let Some(s) = t.search.take() {
                    s.cancel.store(true, Relaxed);
                }
            }
        }
        for (p, s) in &self.scans {
            if mounts.iter().any(|m| p.starts_with(m)) {
                s.progress.cancel.store(true, Relaxed);
            }
        }
        self.scans.retain(|p, _| !mounts.iter().any(|m| p.starts_with(m)));
        self.columns.retain(|p, _| !mounts.iter().any(|m| p.starts_with(m)));
        self.tree.open.retain(|p| !mounts.iter().any(|m| p.starts_with(m)));
        self.previews.clear();
        self.prune_watches();
    }
}
