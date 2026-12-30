//! Changing files: quick changes, their results, and the clipboard.

use super::*;

impl App {
    /// Bring up a dialog, after the one that is open, if there is one.
    pub(super) fn show(&mut self, d: Dialog) {
        if self.dialog.is_none() { self.dialog = Some(d) } else { self.waiting.push_back(d) }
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
                self.undo.push(u);
                self.mention_odd(&to);
                self.tab_mut().want = vec![to];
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
        let text = items.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n");
        self.out.ctx.copy_text(text.clone());
        self.clip = Some(Clip { items, cut, text, job: None });
    }

    pub(super) fn paste(&mut self, text: Option<String>) {
        let Some(to) = self.tab().loc.folder().map(Path::to_path_buf) else { return };
        let same = |a: &str, b: &str| a.trim() == b.trim();
        if let Some(c) = &self.clip
            && text.as_deref().is_none_or(|t| same(t, &c.text))
        {
            if c.cut {
                return self.move_clip(&to);
            }
            let items = c.items.clone();
            return self.run(Action::Transfer { items, to, moving: false });
        }
        // Copied in another program: accept it if every line is a real file.
        let Some(text) = text else { return };
        let out = self.out.clone();
        thread("paste", move || {
            let items: Vec<PathBuf> = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .take(100_000)
                .map(|l| l.strip_prefix("file://").map_or_else(|| PathBuf::from(l), trash::decode))
                .collect();
            if !items.is_empty() && items.iter().all(|p| p.is_absolute() && p.symlink_metadata().is_ok()) {
                out.send(Msg::Pasted { items, to });
            }
        });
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
