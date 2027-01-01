//! Keys, and which of them mean something at the moment.

use super::*;

/// How long after something else had the keys, or after Ctrl, V may come up.
const SOON: Duration = Duration::from_millis(300);

/// Notices a Ctrl+V that brought no text. The window library says nothing about
/// it, although there can be files on the clipboard. Only that V comes up again
/// is told, and then nobody had told that it went down.
#[derive(Default)]
pub(super) struct Silent {
    /// V went down, and that was told.
    said: bool,
    /// When Ctrl was last held.
    ctrl: Option<Instant>,
    /// When the keys last went to something else than the list.
    busy: Option<Instant>,
}

impl Silent {
    /// Whether there was one among these events. `busy` if the keys are not for
    /// the list now.
    fn look(&mut self, events: &[egui::Event], ctrl: bool, busy: bool, now: Instant) -> bool {
        let soon = |t: Option<Instant>| t.is_some_and(|t| now.duration_since(t) < SOON);
        let mut found = false;
        for e in events {
            match e {
                // Went down in another window, maybe.
                egui::Event::WindowFocused(_) => self.busy = Some(now),
                egui::Event::Paste(_) | egui::Event::Key { key: Key::V, pressed: true, .. } => self.said = true,
                egui::Event::Key { key: Key::V, pressed: false, modifiers, .. } => {
                    let said = std::mem::take(&mut self.said);
                    found |= !said && (modifiers.command || soon(self.ctrl));
                }
                _ => {}
            }
        }
        if ctrl {
            self.ctrl = Some(now);
        }
        if busy {
            self.busy = Some(now);
        }
        found && !soon(self.busy)
    }
}

impl App {
    pub(super) fn keys(&mut self, ctx: &egui::Context) {
        let busy = self.dialog.is_some()
            || self.asking.is_some()
            || self.quick.is_some()
            || egui::Popup::is_any_open(ctx)
            || ctx.text_edit_focused();
        if ctx.input(|i| self.silent.look(&i.events, i.modifiers.command, busy, Instant::now())) {
            self.paste(None);
        }
        if self.dialog.is_some() || self.asking.is_some() || egui::Popup::is_any_open(ctx) {
            return;
        }
        let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        // For what must not happen again and again while a key is held down.
        let once = |m: Modifiers, k: Key| ctx.input_mut(|i| theme::struck(i, k) & i.consume_key(m, k));
        const CS: Modifiers = Modifiers { shift: true, ..Modifiers::COMMAND };
        let c = Modifiers::COMMAND;
        let typing = ctx.text_edit_focused();
        let first = self.first_place();
        let mut act = |a: Action| self.actions.push(a);

        // These work even while typing.
        if once(c, Key::T) {
            act(Action::NewTab(first));
        }
        if once(c, Key::W) {
            act(Action::CloseTab(self.active));
        }
        let n = self.tabs.len();
        if hit(CS, Key::Tab) {
            act(Action::SwitchTab((self.active + n - 1) % n));
        } else if hit(c, Key::Tab) {
            act(Action::SwitchTab((self.active + 1) % n));
        }
        if hit(c, Key::L)
            && let Some(p) = self.tabs[self.active]
                .loc
                .folder()
                .map(Path::to_path_buf)
                .or_else(|| self.tabs[self.active].loc.space_path())
                .or(Some(places::home()))
        {
            let mut s = p.to_string_lossy().into_owned();
            if !s.ends_with('/') {
                s.push('/');
            }
            self.path_edit = Some((s, false));
            // It would cover what is typed.
            self.quick = None;
        }
        if hit(c, Key::F) {
            self.focus_search = true;
            self.quick = None;
        }
        // Before the ones with only Ctrl, which would answer to these as well.
        const CA: Modifiers = Modifiers { alt: true, ..Modifiers::COMMAND };
        if hit(CA, Key::Plus) || hit(CA, Key::Equals) {
            act(Action::AppSize(1));
        }
        if hit(CA, Key::Minus) {
            act(Action::AppSize(-1));
        }
        if hit(CA, Key::Num0) {
            act(Action::AppSize(0));
        }
        if once(c, Key::Comma) {
            act(Action::Settings);
        }
        if once(Modifiers::NONE, Key::F9) {
            act(Action::ToggleSide);
        }
        if once(Modifiers::NONE, Key::F11) {
            act(Action::FullScreen);
        }
        if hit(Modifiers::ALT, Key::Home) {
            act(Action::Go(Loc::Folder(places::home())));
        }
        if hit(Modifiers::ALT, Key::ArrowLeft) {
            act(Action::Back);
        }
        if hit(Modifiers::ALT, Key::ArrowRight) {
            act(Action::Forward);
        }
        if hit(Modifiers::ALT, Key::ArrowUp) {
            act(Action::Up);
        }
        if once(Modifiers::NONE, Key::F5) || once(c, Key::R) {
            act(Action::Reload);
        }
        ctx.input(|i| {
            if i.pointer.button_pressed(egui::PointerButton::Extra1) {
                act(Action::Back);
            }
            if i.pointer.button_pressed(egui::PointerButton::Extra2) {
                act(Action::Forward);
            }
        });
        // A name whose field was scrolled out of sight can be finished too.
        let pass = ctx.cumulative_pass_nr();
        let tab = &mut self.tabs[self.active];
        if tab.rename.as_ref().is_some_and(|r| r.focused && r.drawn + 1 < pass) {
            let (done, no) =
                ctx.input(|i| (i.pointer.any_pressed() || i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
            if let Some(r) = tab.rename.take_if(|_| done || no).filter(|_| done) {
                let e = &tab.listing.entries[r.entry as usize];
                act(Action::FinishRename(tab.listing.path_of(r.entry as usize), r.text, e.is_dir()));
            }
        }
        // The field with the name comes later in the frame, and has to see for
        // itself that Escape was pressed.
        if typing || self.path_edit.is_some() || self.tabs[self.active].rename.is_some() {
            return;
        }

        if self.quick.is_some() {
            return self.quick_keys(ctx);
        }

        let lists = self.tabs[self.active].loc.lists();
        let in_trash = self.tabs[self.active].loc == Loc::Trash;
        if once(Modifiers::ALT, Key::Enter) {
            // What is selected, or the folder that is open.
            let tab = &self.tabs[self.active];
            let picked = if tab.loc == Loc::Trash { Vec::new() } else { tab.paths() };
            let here = || tab.loc.folder().map(Path::to_path_buf).into_iter().collect();
            act(Action::Properties(if picked.is_empty() { here() } else { picked }));
        }
        if once(CS, Key::N) {
            act(Action::NewFolder);
        }
        if once(c, Key::N) {
            act(Action::NewWindow);
        }
        if once(c, Key::J) {
            act(Action::ShowJobs);
        }
        if hit(c, Key::Num1) {
            act(Action::View(View::List));
        }
        if hit(c, Key::Num2) {
            act(Action::View(View::Icons));
        }
        if hit(c, Key::Num3) {
            act(Action::View(View::Columns));
        }
        if hit(c, Key::Num4) {
            act(Action::View(View::Compact));
        }
        if hit(c, Key::Num5) {
            act(Action::View(View::Tiles));
        }
        if once(c, Key::H) {
            act(Action::ToggleHidden);
        }
        if hit(c, Key::Plus) || hit(c, Key::Equals) {
            act(Action::Zoom(1));
        }
        if hit(c, Key::Minus) {
            act(Action::Zoom(-1));
        }
        if hit(c, Key::Num0) {
            act(Action::Zoom(0));
        }
        if once(Modifiers::NONE, Key::F3) {
            act(Action::Split);
        }
        if hit(Modifiers::NONE, Key::F6)
            && let Some(p) = self.panes
            && let Some(i) = self.tabs.iter().position(|t| t.id != self.tabs[self.active].id && p.contains(&t.id))
        {
            act(Action::SwitchTab(i));
        }
        if once(c, Key::D) {
            // The selected folder, or the one that is open.
            let tab = &self.tabs[self.active];
            let picked = tab
                .single()
                .filter(|&i| tab.listing.entries[i as usize].is_dir() && tab.loc != Loc::Trash)
                .map(|i| tab.listing.path_of(i as usize));
            if let Some(p) = picked.or_else(|| tab.loc.folder().map(Path::to_path_buf)) {
                act(Action::Bookmark(p));
            }
        }
        if once(c, Key::I) || once(Modifiers::NONE, Key::F4) {
            act(Action::TogglePreview);
        }
        if once(c, Key::Z) {
            act(Action::Undo);
        }
        if once(c, Key::U)
            && let Some(p) = self.tabs[self.active].loc.folder()
        {
            act(Action::Go(Loc::Space { root: p.to_path_buf(), rel: Vec::new() }));
        }
        if hit(c, Key::A) {
            act(Action::SelectAll);
        }
        if once(Modifiers::NONE, Key::F1) {
            act(Action::Shortcuts);
        }
        if hit(Modifiers::NONE, Key::Backspace) {
            act(Action::Up);
        }
        if !lists {
            return;
        }
        let paths = |s: &Self| s.tabs[s.active].paths();
        let on_button = theme::on_button(ctx);
        if once(Modifiers::SHIFT, Key::Delete) {
            let p = paths(self);
            self.actions.push(Action::AskDelete(p));
        } else if once(Modifiers::NONE, Key::Delete) {
            let p = paths(self);
            self.actions.push(if in_trash { Action::AskDelete(p) } else { Action::Trash(p) });
        }
        if once(Modifiers::NONE, Key::Menu) || once(Modifiers::SHIFT, Key::F10) {
            self.menu_key = true;
            self.tab_mut().reveal = true;
        }
        if once(Modifiers::NONE, Key::F2) {
            self.actions.push(Action::StartRename);
        }
        if once(c, Key::Enter) {
            let tab = self.tab();
            let dirs: Vec<PathBuf> = tab
                .selected
                .iter()
                .filter(|&&i| tab.listing.entries[i as usize].is_dir())
                .map(|&i| tab.listing.path_of(i as usize))
                .collect();
            self.actions.extend(dirs.into_iter().take(10).map(|p| Action::NewTab(Loc::Folder(p))));
        } else if !on_button && once(Modifiers::NONE, Key::Enter) {
            self.actions.push(Action::OpenSelection);
        }
        if hit(Modifiers::NONE, Key::Escape) {
            if !self.tab().filter.is_empty() {
                self.tab_mut().filter.clear();
                self.tab_mut().stale_rows = true;
            } else {
                self.tab_mut().by_hand();
                self.tab_mut().clear_selection();
            }
        }

        let view = self.folder_view().view;
        let columns = view == View::Columns && matches!(self.tab().loc, Loc::Folder(_));
        let line = if view.is_grid() { self.per_line as isize } else { 1 };
        let page = (self.page_rows as isize).max(1) * line;
        for (key, by) in [
            (Key::ArrowDown, line),
            (Key::ArrowUp, -line),
            (Key::PageDown, page),
            (Key::PageUp, -page),
            (Key::Home, isize::MIN / 2),
            (Key::End, isize::MAX / 2),
        ] {
            if hit(Modifiers::SHIFT, key) {
                self.walk(by, true);
            } else if hit(Modifiers::NONE, key) {
                self.walk(by, false);
            }
        }
        if columns {
            if hit(Modifiers::NONE, Key::ArrowLeft) {
                self.actions.push(Action::Up);
            }
            if hit(Modifiers::NONE, Key::ArrowRight) {
                let tab = self.tab();
                if let Some(i) = tab.single().filter(|&i| tab.listing.entries[i as usize].is_dir()) {
                    let p = tab.listing.path_of(i as usize);
                    self.actions.push(Action::Go(Loc::Folder(p)));
                }
            }
        } else if view == View::List && matches!(self.tab().loc, Loc::Folder(_)) {
            let (right, left) = (hit(Modifiers::NONE, Key::ArrowRight), hit(Modifiers::NONE, Key::ArrowLeft));
            let tab = self.tab();
            if (right || left)
                && let Some(i) = tab.single()
            {
                let e = &tab.listing.entries[i as usize];
                let path = tab.listing.path_of(i as usize);
                let open = tab.open.contains(&path);
                if e.is_dir() && open != right {
                    self.actions.push(Action::OpenInPlace(path, right));
                } else if right && open {
                    self.walk(1, false);
                } else if left && e.dir > 0 {
                    // Up to the folder this is in.
                    let dir = &tab.listing.dirs[e.dir as usize];
                    if let Some(up) = tab.rows.iter().copied().find(|&r| tab.listing.path_of(r as usize) == *dir) {
                        let tab = self.tab_mut();
                        tab.select_only(up);
                        tab.reveal = true;
                    }
                }
            }
        } else if view.is_grid() {
            for (key, by) in [(Key::ArrowLeft, -1), (Key::ArrowRight, 1)] {
                if hit(Modifiers::SHIFT, key) {
                    self.walk(by, true);
                } else if hit(Modifiers::NONE, key) {
                    self.walk(by, false);
                }
            }
        }

        let events = ctx.input(|i| i.events.clone());
        for e in events {
            match e {
                egui::Event::Copy => self.actions.push(Action::Copy),
                egui::Event::Cut if !in_trash => self.actions.push(Action::Cut),
                egui::Event::Paste(s) => {
                    // Nothing tells a key that is held down from one pressed
                    // again, except that nobody presses it this fast.
                    let fast = self.pasted.is_some_and(|p| p.elapsed() < Duration::from_millis(120));
                    self.pasted = Some(Instant::now());
                    if !fast {
                        self.paste(Some(s));
                    }
                }
                egui::Event::Text(s) if s == " " && on_button => {}
                egui::Event::Text(s) if s == " " && self.tab().filter.is_empty() => {
                    self.actions.push(Action::QuickLook)
                }
                // Just start typing to narrow the list down.
                egui::Event::Text(s) if !s.chars().any(char::is_control) => {
                    let tab = self.tab_mut();
                    tab.filter.push_str(&s);
                    tab.stale_rows = true;
                    self.focus_search = true;
                }
                _ => {}
            }
        }
    }

    /// While quick look is open, the arrows go through the files behind it.
    pub(super) fn quick_keys(&mut self, ctx: &egui::Context) {
        use quick::Go;
        let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        let once = |m: Modifiers, k: Key| ctx.input_mut(|i| theme::struck(i, k) & i.consume_key(m, k));
        let (n, c) = (Modifiers::NONE, Modifiers::COMMAND);
        if once(c, Key::A) {
            self.quick_all();
        }
        // The arrows, Enter and Space are for the line or button that Tab led to.
        if self.quick.as_ref().is_some_and(|q| q.focus) && !ctx.input(|i| i.key_pressed(Key::Escape)) {
            return;
        }
        if once(n, Key::Enter) {
            self.actions.push(Action::OpenSelection);
            self.quick = None;
            return;
        }
        if hit(n, Key::Escape) || once(n, Key::Space) {
            self.quick = None;
            return;
        }
        for (key, by) in [(Key::ArrowDown, 1), (Key::ArrowRight, 1), (Key::ArrowUp, -1), (Key::ArrowLeft, -1)] {
            if hit(n, key) {
                self.quick_step(by);
            }
        }
        for (key, go) in
            [(Key::PageDown, Go::By(1.0)), (Key::PageUp, Go::By(-1.0)), (Key::Home, Go::Start), (Key::End, Go::End)]
        {
            if hit(n, key) {
                self.quick_go(go);
            }
        }
        for (key, by) in [(Key::Plus, 1.25), (Key::Equals, 1.25), (Key::Minus, 0.8), (Key::Num0, 0.0)] {
            if hit(c, key) {
                self.quick_zoom(by);
            }
        }
        if once(n, Key::Delete) {
            let p = self.tab().paths();
            self.actions.push(if self.tab().loc == Loc::Trash { Action::AskDelete(p) } else { Action::Trash(p) });
        }
        if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) {
            self.actions.push(Action::Copy);
        }
    }

    pub(super) fn walk(&mut self, by: isize, extend: bool) {
        if self.tab().rows.is_empty() {
            return;
        }
        // As with a click on a file, the next key is for the list.
        self.out.ctx.memory_mut(|m| {
            if let Some(f) = m.focused() {
                m.surrender_focus(f);
            }
        });
        let tab = self.tab_mut();
        let last = tab.rows.len() as isize - 1;
        let to = match tab.cursor.and_then(|c| tab.row_of(c)) {
            Some(r) => (r as isize).saturating_add(by).clamp(0, last),
            None if by < 0 && by > isize::MIN / 4 => last,
            None if by > isize::MAX / 4 => last,
            None => 0,
        };
        let i = tab.rows[to as usize];
        if extend {
            tab.extend_to(i)
        } else {
            tab.select_only(i)
        }
        tab.reveal = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(pressed: bool, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key { key: Key::V, physical_key: None, pressed, repeat: false, modifiers }
    }

    #[test]
    fn ctrl_v_without_any_text_is_noticed_once_v_comes_up() {
        let (c, n) = (Modifiers::COMMAND, Modifiers::NONE);
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut s = Silent::default();
        assert!(!s.look(&[], true, false, at(0)));
        assert!(s.look(&[v(false, c)], true, false, at(50)));
        // Ctrl came up first.
        assert!(!s.look(&[], true, false, at(1000)));
        assert!(s.look(&[v(false, n)], false, false, at(1050)));
        // With text it was told already, also if both come at once.
        assert!(!s.look(&[egui::Event::Paste("a".into())], true, false, at(2000)));
        assert!(!s.look(&[v(false, c)], true, false, at(2050)));
        assert!(!s.look(&[egui::Event::Paste("a".into()), v(false, c)], true, false, at(2100)));
        // Only a letter.
        assert!(!s.look(&[v(true, n)], false, false, at(3000)));
        assert!(!s.look(&[v(false, n)], false, false, at(3050)));
        assert!(!s.look(&[v(false, n)], false, false, at(4000)));
    }

    #[test]
    fn a_v_that_went_down_elsewhere_pastes_nothing() {
        let c = Modifiers::COMMAND;
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut s = Silent::default();
        // In a field or a window that has closed since.
        assert!(!s.look(&[v(false, c)], true, true, at(0)));
        assert!(!s.look(&[v(false, c)], true, false, at(100)));
        assert!(!s.look(&[egui::Event::WindowFocused(true)], true, false, at(1000)));
        assert!(!s.look(&[v(false, c)], true, false, at(1100)));
        // Later it counts again.
        assert!(s.look(&[v(false, c)], true, false, at(2000)));
    }
}
