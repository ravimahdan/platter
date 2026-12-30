//! Asking for the password of an encrypted drive.

use eframe::egui::{self, RichText, TextEdit, Ui};

use super::dialogs::{Dialog, focus_new};
use super::theme::{primary, secondary, spoken, tick_box};
use super::{Action, App, Loc, Msg, PathBuf, thread};
use crate::core::archive::Secret;
use crate::core::drives::{self, NotOpened};

pub struct Locked {
    /// The attempt whose answer it waits for.
    id: u64,
    waiting: bool,
    pub dev: String,
    pub name: String,
    password: Secret,
    show: bool,
    trouble: Option<NotOpened>,
}

impl App {
    pub(super) fn ask_to_unlock(&mut self, dev: String, name: String) {
        let password = Secret::default();
        let l = Locked { id: 0, waiting: false, dev, name, password, show: false, trouble: None };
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
            tick_box(ui, t, &mut l.show, "Show what I type");
        });
        if l.password != before {
            l.trouble = None;
        }
        let said = match &l.trouble {
            _ if l.waiting => Some(("Unlocking…", t.dim)),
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
        if go && self.busy.insert(l.dev.clone()) {
            self.next_id += 1;
            (l.id, l.waiting, l.trouble) = (self.next_id, true, None);
            let (out, id, dev, password) = (self.out.clone(), l.id, l.dev.clone(), l.password.clone());
            thread("unlock", move || {
                let r = drives::unlock(&dev, &password);
                out.send(Msg::Unlocked(id, dev, r));
            });
        }
        keep
    }
}
