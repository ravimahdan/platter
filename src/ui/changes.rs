//! Changing files: quick changes, their results, and the clipboard.

use super::*;

/// For programs that only know text: one path to a line.
fn paths_as_text(items: &[PathBuf]) -> String {
    items.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n")
}

impl App {
    /// Bring up a dialog, after the one that is open, if there is one.
    pub(super) fn show(&mut self, d: Dialog) {
        let now = self.dialog.is_none() && !self.naming();
        if now { self.dialog = Some(d) } else { self.waiting.push_back(d) }
    }

    /// Bring up a dialog that the open one has a button for. That one comes back
    /// afterwards.
    pub(super) fn show_over(&mut self, d: Dialog) {
        if let Some(below) = self.dialog.take() {
            self.waiting.push_front(below);
        }
        self.show(d);
    }

    /// Whether something that has waited may come up now. Not with the key that
    /// ended what it has waited for, or that key would answer it, unread.
    pub(super) fn may_come_up(&self, ctx: &egui::Context) -> bool {
        let ending = ctx.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Escape));
        if ending {
            ctx.request_repaint();
        }
        !ending && !self.naming()
    }

    /// A name is being typed in the list. Nothing may take the keys away then,
    /// or half of it becomes the name.
    pub(super) fn naming(&self) -> bool {
        self.tab().rename.is_some()
    }

    /// Something that is quick on any healthy drive. Waiting a moment for it
    /// shows the result in the very next frame, and a slow drive still cannot
    /// hold up the window for long.
    pub(super) fn quickly(&mut self, name: &str, f: impl FnOnce() -> Did + Send + 'static) {
        let out = self.out.clone();
        thread(name, move || out.send(Msg::Did(f())));
        let until = Instant::now() + Duration::from_millis(40);
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            let Ok(m) = self.rx.recv_timeout(left) else { return };
            let done = matches!(m, Msg::Did(_));
            self.receive(m);
            if done {
                return;
            }
        }
    }

    pub(super) fn did(&mut self, d: Did) {
        match d {
            Did::Renamed(Ok(u)) => {
                let Some(to) = u.moved.first().map(|m| m.1.clone()) else { return };
                let from = u.moved[0].0.clone();
                self.undo.push(u);
                self.mention_odd(&to);
                // A click on another file ends the typing too. That one stays chosen.
                let chosen = self.tab().paths();
                if chosen.is_empty() || chosen == [from] {
                    self.tab_mut().want = vec![to];
                }
                // Results of a search are not watched, so look again.
                self.load(self.active);
            }
            Did::Renamed(Err(e)) => self.say_error(format!("Could not rename: {e}")),
            Did::RenamedMany { to, result: Ok(u) } => {
                self.say(format!("Renamed {}.", fmt::plural(u.moved.len() as u64, "item", "items")), true);
                self.tab_mut().want = to;
                self.undo.push(u);
                self.load(self.active);
            }
            Did::RenamedMany { result: Err(e), .. } => self.say_error(format!("Could not rename: {e}")),
            Did::Made { dir, result: Ok((p, u)) } => {
                self.undo.push(u);
                // Meanwhile another folder may have been opened.
                if self.tab().loc.folder() != Some(&dir) {
                    return self.say(format!("Made “{}” in {}.", fmt::name(&p), self.name_of(&dir)), true);
                }
                self.tab_mut().filter.clear();
                self.tab_mut().want = vec![p.clone()];
                self.tab_mut().unnamed = Some(p);
                self.load(self.active);
            }
            Did::Made { result: Err(e), .. } => self.say_error(format!("Could not create it here: {e}")),
            Did::Rights(r) => {
                match r {
                    Ok(u) => self.undo.push(u),
                    Err(e) => self.say_error(format!("Could not change the permissions: {e}")),
                }
                self.refresh_props();
                self.load(self.active);
            }
            Did::ToDelete { what, errors } => {
                if let Some((p, e)) = errors.first() {
                    self.say_error(format!("“{}” cannot be looked at, so it is not deleted: {e}", fmt::name(p)));
                }
                if !what.items.is_empty() {
                    let names = what.items.iter().map(|s| s.path.clone()).collect();
                    self.show(Dialog::Delete { what, names });
                } else if what.trash_of.is_some() && errors.is_empty() {
                    self.say("The Trash is empty.".into(), false);
                }
            }
            Did::Owner(r) => {
                if let Err(e) = r {
                    self.say_error(format!("Could not change the owner: {e}"));
                }
                self.refresh_props();
                self.load(self.active);
            }
            Did::Group(r) => {
                if let Err(e) = r {
                    self.say_error(format!("Could not change the group: {e}"));
                }
                self.refresh_props();
                self.load(self.active);
            }
        }
    }

    /// Any name is allowed, but some are easy to get wrong without noticing.
    pub(super) fn mention_odd(&mut self, p: &Path) {
        if let Some(hint) = p.file_name().and_then(OsStr::to_str).and_then(ops::odd_name) {
            self.say(hint.into(), true);
        }
    }

    pub(super) fn refresh_props(&mut self) {
        if let Some(Dialog::Props(p)) = &mut self.dialog {
            p.refresh(&self.out);
        }
    }

    pub(super) fn put_on_clipboard(&mut self, cut: bool) {
        let items = self.tab().paths();
        if items.is_empty() {
            return;
        }
        let text = paths_as_text(&items);
        self.clip = Some(Clip { items, cut, text, job: None });
        self.offer_clip();
    }

    /// Give other programs what is to be copied or moved.
    pub(super) fn offer_clip(&self) {
        let Some(c) = &self.clip else { return self.files.clear() };
        let ctx = self.out.ctx.clone();
        let text = paths_as_text(&c.items);
        self.files.offer(&c.items, c.cut, &text, move |text| {
            ctx.copy_text(text);
            ctx.request_repaint();
        });
    }

    /// What was copied or cut here, unless another program has put something else
    /// on the clipboard since.
    pub(super) fn own_clip(&self) -> Option<&Clip> {
        self.clip.as_ref().filter(|_| self.files.ours() != Some(false))
    }

    pub(super) fn paste(&mut self, text: Option<String>) {
        let Some(to) = self.tab().loc.folder().map(Path::to_path_buf) else { return };
        let same = |a: &str, b: &str| a.trim() == b.trim();
        // Where nobody can say whose it is, the text has to tell.
        if let Some(c) = self.own_clip()
            && (self.files.ours().is_some() || text.as_deref().is_none_or(|t| same(t, &c.text)))
        {
            if c.cut {
                return self.move_clip(&to);
            }
            let items = c.items.clone();
            return self.run(Action::Transfer { items, to, moving: false });
        }
        // Copied in another program, or in another Platter.
        let (out, reader) = (self.out.clone(), self.files.reader());
        thread("paste", move || {
            let there =
                |i: &[PathBuf]| !i.is_empty() && i.iter().all(|p| p.is_absolute() && p.symlink_metadata().is_ok());
            if let Some(f) = reader.and_then(|r| r()) {
                return match there(&f.items) {
                    true => out.send(Msg::Pasted { items: f.items, to, cut: f.cut }),
                    false => out.send(Msg::Say("What was copied is not there any more.".into())),
                };
            }
            // Only text: accept it if every line is a real file.
            let Some(text) = text else { return };
            let items: Vec<PathBuf> = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .take(100_000)
                .map(|l| l.strip_prefix("file://").map_or_else(|| PathBuf::from(l), trash::decode))
                .collect();
            if there(&items) {
                out.send(Msg::Pasted { items, to, cut: false });
            }
        });
    }

    pub(super) fn pasted(&mut self, items: Vec<PathBuf>, to: PathBuf, cut: bool) {
        if cut && items.iter().all(|p| p.parent() == Some(&to)) {
            return self.say("They are in this folder already.".into(), false);
        }
        self.run(Action::Transfer { items, to, moving: cut });
    }

    /// Move what was cut. It stays on the clipboard until that has worked.
    pub(super) fn move_clip(&mut self, to: &Path) {
        let Some(c) = &self.clip else { return };
        if c.job.is_some() {
            return self.say("These items are being moved already.".into(), false);
        }
        if c.items.iter().all(|p| p.parent() == Some(to)) {
            return self.say("They are in this folder already.".into(), false);
        }
        let id = self.transfer(c.items.clone(), to.into(), true);
        if let Some(c) = &mut self.clip {
            c.job = Some(id);
        }
    }

    pub(super) fn transfer(&mut self, items: Vec<PathBuf>, to: PathBuf, moving: bool) -> u64 {
        let rest = format!("{} to “{}”", what(&items), self.name_of(&to));
        let (title, done) = if moving {
            (format!("Move {rest}"), format!("Moved {rest}."))
        } else {
            (format!("Copy {rest}"), format!("Copied {rest}."))
        };
        let conflict = Conflict::Ask;
        self.begin(
            if moving { Op::Move { items, to, conflict } } else { Op::Copy { items, to, conflict } },
            title,
            done,
        )
    }
}
