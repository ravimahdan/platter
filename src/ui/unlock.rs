//! Asking for the password of an encrypted drive.

use eframe::egui::{self, RichText, TextEdit, Ui};

use super::dialogs::{Dialog, focus_new};
use super::theme::{primary, secondary, spoken, tick_box};
use super::{Action, App, Loc, Msg, PathBuf, thread};
use crate::core::archive::Secret;
use crate::core::drives::{self, NotOpened};
use crate::core::{apps, places};

pub struct Locked {
    /// The attempt whose answer it waits for.
    id: u64,
    waiting: bool,
    pub dev: String,
    pub name: String,
    password: Secret,
    show: bool,
    trouble: Option<NotOpened>,
    /// The last attempt was with this one, and not with a password.
    file: Option<PathBuf>,
    /// The window to choose one is open.
    choosing: bool,
}

impl App {
    pub(super) fn ask_to_unlock(&mut self, dev: String, name: String) {
        let password = Secret::default();
        let (file, trouble) = (None, None);
        let l = Locked { id: 0, waiting: false, dev, name, password, show: false, trouble, file, choosing: false };
        self.show(Dialog::Unlock(Box::new(l)));
    }

    pub(super) fn unlocked(&mut self, id: u64, dev: &str, r: Result<PathBuf, NotOpened>) {
        self.busy.remove(dev);
        self.drives.refresh();
        let here = match &mut self.dialog {
            Some(Dialog::Unlock(l)) if l.id == id => Some(l),
            _ => None,
        };
        match (r, here) {
            (Ok(p), Some(_)) => {
                self.dialog = None;
                self.actions.push(Action::Go(Loc::Folder(p)));
            }
            (Err(e), Some(l)) => {
                l.waiting = false;
                l.trouble = Some(e);
            }
            // Closed meanwhile. The drive is there now, or it is not.
            (Ok(_), None) | (Err(NotOpened::Password), None) => {}
            (Err(NotOpened::Other(e)), None) => self.say_error(format!("Could not open the drive: {e}")),
        }
    }

    /// Which key file it is to be, or why there is none.
    pub(super) fn key_file(&mut self, dev: &str, r: Result<Option<PathBuf>, String>) {
        let mut dialog = self.dialog.take();
        if let Some(Dialog::Unlock(l)) = &mut dialog
            && l.dev == dev
        {
            l.choosing = false;
            match r {
                Ok(Some(f)) if !l.waiting => {
                    l.file = Some(f.clone());
                    self.try_to_unlock(l, move |dev| drives::unlock_with_file(dev, &f));
                }
                Ok(_) => {}
                Err(e) => (l.file, l.trouble) = (None, Some(NotOpened::Other(e))),
            }
        }
        self.dialog = dialog;
    }

    fn try_to_unlock(
        &mut self,
        l: &mut Locked,
        with: impl FnOnce(&str) -> Result<PathBuf, NotOpened> + Send + 'static,
    ) {
        if self.busy.insert(l.dev.clone()) {
            self.next_id += 1;
            (l.id, l.waiting, l.trouble) = (self.next_id, true, None);
            let (out, id, dev) = (self.out.clone(), l.id, l.dev.clone());
            thread("unlock", move || {
                let r = with(&dev);
                out.send(Msg::Unlocked(id, dev, r));
            });
        }
    }

    /// `false` to close it.
    pub(super) fn ask_drive_password(&mut self, ui: &mut Ui, l: &mut Locked, enter: bool) -> bool {
        let t = self.t;
        ui.label(RichText::new("The password that was set when it was encrypted").color(t.dim).size(12.0));
        let before = l.password.clone();
        ui.add_enabled_ui(!l.waiting, |ui| {
            egui::Frame::NONE
                .fill(t.hover)
                .stroke(egui::Stroke::new(1.0, t.line))
                .corner_radius(7)
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    let r = ui.add(
                        TextEdit::singleline(&mut l.password.0)
                            .password(!l.show)
                            .frame(egui::Frame::NONE)
                            .hint_text("Password")
                            .desired_width(f32::INFINITY),
                    );
                    focus_new(ui, &r, "");
                });
            ui.horizontal(|ui| {
                ui.set_min_height(30.0); // Of the button, so that both are in line.
                tick_box(ui, t, &mut l.show, "Show what I type");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add_enabled_ui(!l.choosing, |ui| secondary(ui, "Use a key file…").clicked()).inner {
                        l.choosing = true;
                        let (out, dev) = (self.out.clone(), l.dev.clone());
                        thread("key-file", move || {
                            let r = apps::pick_file("the key file", places::home());
                            out.send(Msg::KeyFile(dev, r));
                        });
                    }
                });
            });
        });
        if l.password != before {
            l.trouble = None;
        }
        let said = match &l.trouble {
            _ if l.waiting => Some(("Unlocking…", t.dim)),
            Some(NotOpened::Password) if l.file.is_some() => Some(("This key file does not fit.", t.crit)),
            Some(NotOpened::Password) => Some(("This password does not fit.", t.crit)),
            Some(NotOpened::Other(e)) => Some((e.as_str(), t.crit)),
            None => None,
        };
        if let Some((s, ink)) = said {
            let r = ui.add(egui::Label::new(RichText::new(s).color(ink)).wrap());
            spoken(&r, s);
        }
        ui.add_space(8.0);
        let (mut go, mut keep) = (false, true);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let ready = !l.waiting && !l.password.0.is_empty();
            let clicked = ui.add_enabled_ui(ready, |ui| primary(ui, t, "Unlock", false).clicked()).inner;
            go = ready && (clicked || enter);
            keep = !secondary(ui, "Cancel").clicked();
        });
        if go {
            let password = l.password.clone();
            l.file = None;
            self.try_to_unlock(l, move |dev| drives::unlock(dev, &password));
        }
        keep
    }
}
