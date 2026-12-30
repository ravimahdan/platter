//! Connecting to a server: the address, the password if it wants one, and
//! whether a server that nobody here knows yet can be trusted.

use eframe::egui::{self, RichText, TextEdit, Ui};

use super::dialogs::{Dialog, field};
use super::theme::{primary, secondary, spoken, tick_box};
use super::{Action, App, Loc, Msg, PathBuf, thread};
use crate::core::servers::{self, Login, Trouble};

pub struct Asked {
    /// The attempt whose answer it waits for.
    id: u64,
    waiting: bool,
    login: Login,
    show: bool,
    trouble: Option<Trouble>,
}

impl App {
    pub(super) fn connect(&mut self, login: Login) {
        self.next_id += 1;
        let begin = !login.address.is_empty();
        let mut a = Asked { id: self.next_id, waiting: false, login, show: false, trouble: None };
        if begin {
            self.try_server(&mut a);
        }
        self.show(Dialog::Connect(Box::new(a)));
    }

    fn try_server(&mut self, a: &mut Asked) {
        self.next_id += 1;
        (a.id, a.waiting, a.trouble) = (self.next_id, true, None);
        let (out, id, login) = (self.out.clone(), a.id, a.login.clone());
        thread("connect", move || {
            let r = servers::connect(&login);
            out.send(Msg::Connected(id, r));
        });
    }

    pub(super) fn connected(&mut self, id: u64, r: Result<PathBuf, Trouble>) {
        if r.is_ok() {
            self.actions.push(Action::Rescan);
        }
        // Closed meanwhile, or tried again with something else.
        let Some(Dialog::Connect(a)) = &mut self.dialog else { return };
        if a.id != id {
            return;
        }
        a.waiting = false;
        match r {
            Ok(p) => {
                self.dialog = None;
                self.actions.push(Action::Go(Loc::Folder(p)));
            }
            Err(t) => a.trouble = Some(t),
        }
    }

    /// `false` to close it.
    pub(super) fn ask_server(&mut self, ui: &mut Ui, a: &mut Asked, enter: bool) -> bool {
        let t = self.t;
        let before = a.login.clone();
        let mut keep = true;
        ui.add_enabled_ui(!a.waiting, |ui| {
            ui.label(RichText::new("Address").color(t.dim).size(12.0));
            field(ui, t, &mut a.login.address, "sftp://server or smb://server/share", "server-address");
            ui.label(RichText::new("User name, if it is not the one you have here").color(t.dim).size(12.0));
            field(ui, t, &mut a.login.user, "", "server-user");
            ui.label(RichText::new("Password, if there is no key for it").color(t.dim).size(12.0));
            egui::Frame::NONE
                .fill(t.hover)
                .stroke(egui::Stroke::new(1.0, t.line))
                .corner_radius(7)
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.add(
                        TextEdit::singleline(&mut a.login.password)
                            .password(!a.show)
                            .frame(egui::Frame::NONE)
                            .hint_text("Password")
                            .desired_width(f32::INFINITY),
                    )
                });
            tick_box(ui, t, &mut a.show, "Show what I type");
        });
        if a.login != before {
            // What was said was about another address or password.
            a.trouble = None;
            a.login.trust = false;
        }
        let said = match &a.trouble {
            _ if a.waiting => Some(("Connecting…".to_string(), t.dim)),
            Some(Trouble::Password(true)) => Some(("That name and password do not fit.".into(), t.crit)),
            Some(Trouble::Password(false)) => Some(("The server wants a password.".into(), t.text)),
            Some(Trouble::Unknown(s)) => Some((
                format!("{s}\n\nOnly go on if you expected this. If in doubt, ask whoever looks after the server."),
                t.text,
            )),
            Some(Trouble::Other(s)) => Some((s.clone(), t.crit)),
            None => None,
        };
        if let Some((s, ink)) = said {
            let r = ui.add(egui::Label::new(RichText::new(&s).color(ink)).wrap());
            spoken(&r, &s);
        }
        ui.add_space(8.0);
        let mut go = false;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let unknown = matches!(a.trouble, Some(Trouble::Unknown(_)));
            let ready = !a.waiting && !a.login.address.trim().is_empty();
            let label = if unknown { "Trust it and connect" } else { "Connect" };
            let clicked = ui.add_enabled_ui(ready, |ui| primary(ui, t, label, unknown).clicked()).inner;
            // Trusting somebody is nothing for a key that is easy to hit.
            go = ready && (clicked || enter && !unknown);
            a.login.trust |= clicked && unknown;
            keep = !secondary(ui, "Cancel").clicked();
        });
        if go {
            let (mut l, trust) = (Login::read(&a.login.address), a.login.trust);
            if l.user.is_empty() {
                l.user = a.login.user.trim().into();
            }
            if l.password.is_empty() {
                l.password = std::mem::take(&mut a.login.password);
            }
            l.trust = trust;
            a.login = l;
            self.try_server(a);
        }
        keep
    }
}
