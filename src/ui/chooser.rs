//! Choosing a folder to copy, move or extract to.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Align2, Key, RichText, Sense, Ui, pos2, vec2};
use egui_phosphor::regular as ph;

use super::dialogs::{buttons, field, focus_new};
use super::theme::{elided, font, primary, secondary, text};
use super::{Action, App, Msg, Sender, icons, thread};
use crate::core::drives::Role;
use crate::core::{listing, ops, places};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Purpose {
    Copy,
    Move,
    Extract,
}

impl Purpose {
    fn verb(self) -> &'static str {
        match self {
            Purpose::Copy => "Copy",
            Purpose::Move => "Move",
            Purpose::Extract => "Extract",
        }
    }
}

pub struct Where {
    id: u64,
    purpose: Purpose,
    items: Vec<PathBuf>,
    /// Only these, out of one archive.
    names: Vec<String>,
    path: PathBuf,
    typed: String,
    folders: Option<Result<Vec<String>, String>>,
    /// The button was pressed with another folder typed: do it there, as soon
    /// as that folder turns out to exist.
    then: bool,
    out: Sender,
}

impl Where {
    pub(super) fn new(
        id: u64,
        purpose: Purpose,
        items: Vec<PathBuf>,
        names: Vec<String>,
        path: PathBuf,
        out: &Sender,
    ) -> Self {
        let mut w = Self {
            id,
            purpose,
            items,
            names,
            path: PathBuf::new(),
            typed: String::new(),
            folders: None,
            then: false,
            out: out.clone(),
        };
        w.go(path);
        w
    }

    /// What has been typed and not been opened yet.
    fn typed_path(&self) -> Option<PathBuf> {
        let s = self.typed.trim();
        if s == self.path.display().to_string() {
            return None;
        }
        let p = s
            .strip_prefix('~')
            .map_or_else(|| PathBuf::from(s), |rest| places::home().join(rest.trim_start_matches('/')));
        (p != self.path).then_some(p)
    }

    fn go(&mut self, p: PathBuf) {
        self.then = false;
        self.typed = p.display().to_string();
        self.path = p.clone();
        self.folders = None;
        if !p.is_absolute() {
            self.folders = Some(Err("write the whole path, starting with / or ~".into()));
            return;
        }
        let (out, id) = (self.out.clone(), self.id);
        thread("folders", move || {
            let found = std::fs::read_dir(&p).map_err(|e| ops::why(&e)).map(|l| {
                // Links to folders count as folders here.
                let mut v: Vec<String> = l
                    .flatten()
                    .filter(|e| e.path().is_dir())
                    .filter_map(|e| e.file_name().into_string().ok())
                    .collect();
                v.sort_by(|a, b| listing::natural(a, b));
                v
            });
            out.send(Msg::Folders(id, p, found));
        });
    }

    pub(super) fn accept(&mut self, id: u64, path: PathBuf, found: Result<Vec<String>, String>) {
        if self.id == id && self.path == path {
            self.folders = Some(found);
        }
    }

    pub(super) fn title(&self) -> String {
        format!("{} {} to", self.purpose.verb(), super::what(&self.items))
    }
}

impl App {
    /// Gives back what to do once a folder has been chosen, and whether to
    /// close.
    pub(super) fn choose_folder(&mut self, ui: &mut Ui, w: &mut Where, enter: bool) -> (Option<Action>, bool) {
        let t = self.t;
        let resp = field(ui, t, &mut w.typed, "Type a folder, or choose one below", "where");
        focus_new(ui, &resp, &w.typed);
        let typed = resp.has_focus() || resp.lost_focus();
        if typed
            && enter
            && let Some(p) = w.typed_path()
        {
            w.go(p);
            return (None, false);
        }
        let mut to = None;
        let height = 260.0f32.min(ui.ctx().content_rect().height() - 260.0).max(90.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let line = |ui: &mut Ui, id: &str, name: &str, on: bool, icon: &dyn Fn(&egui::Painter, egui::Rect)| {
                let (r, q) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
                q.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                if on {
                    ui.painter().rect_filled(r, 6, t.accent_soft);
                } else if q.hovered() || q.has_focus() {
                    ui.painter().rect_filled(r, 6, t.hover);
                }
                icon(ui.painter(), egui::Rect::from_center_size(pos2(r.min.x + 16.0, r.center().y), vec2(17.0, 17.0)));
                elided(ui.painter(), pos2(r.min.x + 32.0, r.center().y), r.width() - 38.0, name, font(12.5), t.text);
                let _ = id;
                q.clicked()
            };
            // The usual places, what was kept by hand, and the drives.
            ui.vertical(|ui| {
                ui.set_width(150.0);
                egui::ScrollArea::vertical().id_salt("where-places").max_height(height).auto_shrink(false).show(
                    ui,
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        let glyph = |g: &'static str| {
                            move |p: &egui::Painter, r: egui::Rect| {
                                text(p, r.center(), Align2::CENTER_CENTER, g, font(15.0), t.dim);
                            }
                        };
                        for p in &self.places {
                            if line(ui, "place", &p.name, p.path == w.path, &glyph(icons::place_glyph(p.kind))) {
                                to = Some(p.path.clone());
                            }
                        }
                        let kept = self.cfg.pinned.iter().map(|p| (self.name_of(p), p.clone())).chain(
                            self.bookmarks.iter().filter(|b| b.1).filter_map(|b| Some((b.0.name(), b.0.path.clone()?))),
                        );
                        for (name, p) in kept.collect::<Vec<_>>() {
                            if line(ui, "kept", &name, p == w.path, &glyph(ph::BOOKMARK_SIMPLE)) {
                                to = Some(p);
                            }
                        }
                        for v in self.snapshot().iter().flat_map(|d| &d.volumes).filter(|v| v.role == Role::Data) {
                            if let Some(m) = &v.mount
                                && line(ui, "drive", &v.name, *m == w.path, &glyph(ph::HARD_DRIVE))
                            {
                                to = Some(m.clone());
                            }
                        }
                    },
                );
            });
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            ui.painter().rect_filled(r, 8, t.page);
            // From top to bottom, and not side by side like the two halves.
            let inner = egui::UiBuilder::new().max_rect(r.shrink(6.0)).layout(egui::Layout::top_down(egui::Align::Min));
            ui.scope_builder(inner, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let hidden = self.cfg.hidden;
                let colour = self.folder_colour();
                let up = w.path.parent().map(Path::to_path_buf);
                egui::ScrollArea::vertical().id_salt(("where", &w.path)).auto_shrink(false).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if let Some(up) = up
                        && line(ui, "up", "Up", false, &|p, r| {
                            text(p, r.center(), Align2::CENTER_CENTER, ph::ARROW_UP, font(14.0), t.dim);
                        })
                    {
                        to = Some(up);
                    }
                    match &w.folders {
                        None => drop(ui.label(RichText::new("Looking…").color(t.dim))),
                        Some(Err(e)) => drop(
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("This folder cannot be opened: {e}")).color(t.dim),
                                )
                                .wrap(),
                            ),
                        ),
                        Some(Ok(v)) => {
                            let shown: Vec<&String> = v.iter().filter(|n| hidden || !n.starts_with('.')).collect();
                            if shown.is_empty() {
                                ui.label(RichText::new("No folders in here.").color(t.dim));
                            }
                            for n in shown {
                                if line(ui, n, n, false, &|p, r| icons::folder(p, r, colour)) {
                                    to = Some(w.path.join(n));
                                }
                            }
                        }
                    }
                });
            });
        });
        if let Some(p) = to {
            w.go(p);
        }
        ui.add_space(8.0);
        let mut out = (None, false);
        let ready = matches!(w.folders, Some(Ok(_)));
        buttons(ui, |ui| {
            let go = ui
                .add_enabled_ui(ready || w.typed_path().is_some(), |ui| {
                    primary(ui, t, &format!("{} here", w.purpose.verb()), false).clicked()
                })
                .inner;
            // After typing, the first Enter opens the folder.
            let now = go || enter || ui.input(|i| i.modifiers.command && super::theme::struck(i, Key::Enter));
            if let Some(p) = w.typed_path().filter(|_| now) {
                // Never into the folder shown before.
                w.go(p);
                w.then = true;
            } else if now && w.folders.is_none() {
                // It is still being read. Pressing the key again is not needed.
                w.then = true;
            } else if ready && (now || w.then) {
                let (items, to) = (std::mem::take(&mut w.items), w.path.clone());
                out = (
                    Some(match w.purpose {
                        Purpose::Copy => Action::Transfer { items, to, moving: false },
                        Purpose::Move => Action::Transfer { items, to, moving: true },
                        Purpose::Extract if !w.names.is_empty() => Action::TakeOut {
                            archive: items.into_iter().next().unwrap_or_default(),
                            names: std::mem::take(&mut w.names),
                            to: Some(to),
                        },
                        Purpose::Extract => Action::Extract { items, to, own_folder: false },
                    }),
                    true,
                );
            }
            if secondary(ui, "Cancel").clicked() {
                out.1 = true;
            }
        });
        out
    }
}
