//! The settings, in three parts. Every change shows at once.

use eframe::egui::{self, Align2, Color32, CornerRadius, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use egui_phosphor::regular as ph;

use super::dialogs::choice;
use super::menus::CLOCKS;
use super::theme::{DARK, LIGHT, Theme, bold, elided, font, secondary, text};
use super::{Action, App};
use crate::core::config::{Icons, Look};
use crate::core::desktop::Rgb;
use crate::core::{fmt, themes};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Part {
    #[default]
    Look,
    Files,
    More,
}

/// The name of a setting on the left, whatever changes it on the right.
fn row(ui: &mut Ui, t: &Theme, name: &str, note: &str, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(34.0);
        ui.vertical(|ui| {
            ui.set_width(ui.available_width() * 0.56);
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add_space(if note.is_empty() { 8.0 } else { 0.0 });
            ui.label(name);
            if !note.is_empty() {
                ui.add(egui::Label::new(RichText::new(note).color(t.dim).size(11.5)).wrap());
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control);
    });
}

/// On or off, the way it is on a phone.
fn switch(ui: &mut Ui, t: &Theme, on: &mut bool, name: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(38.0, 22.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    let k = ui.ctx().animate_bool_responsive(resp.id, *on);
    let back = if *on { t.accent } else { t.faint.gamma_multiply(0.6) };
    ui.painter().rect_filled(r, 11, back);
    ui.painter().circle_filled(pos2(egui::lerp(r.min.x + 11.0..=r.max.x - 11.0, k), r.center().y), 8.5, Color32::WHITE);
    if resp.has_focus() {
        ui.painter().rect_stroke(r.expand(2.0), 13, Stroke::new(1.5, t.accent), StrokeKind::Outside);
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, *on, name));
    resp.clicked()
}

fn heading(ui: &mut Ui, s: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(s).font(bold(13.0)));
}

/// A tiny window in the colours of a theme.
fn swatch(ui: &mut Ui, now: &Theme, look: &Theme, name: &str, on: bool, w: f32) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 82.0), Sense::click());
    let p = ui.painter();
    let pic = Rect::from_min_size(r.min, vec2(w, 56.0));
    let round = CornerRadius::same(8);
    p.rect_filled(pic, round, look.bg);
    let side = pic.with_max_x(pic.min.x + w * 0.3);
    p.rect_filled(side, CornerRadius { nw: 8, sw: 8, ne: 0, se: 0 }, look.side);
    for (k, (x, len, c)) in
        [(0.05, 0.18, look.accent), (0.05, 0.14, look.dim), (0.05, 0.17, look.dim)].into_iter().enumerate()
    {
        p.rect_filled(Rect::from_min_size(pic.min + vec2(w * x, 11.0 + 12.0 * k as f32), vec2(w * len, 4.0)), 2, c);
    }
    for (k, (len, c)) in [(0.5, look.text), (0.36, look.dim), (0.44, look.dim)].into_iter().enumerate() {
        p.rect_filled(Rect::from_min_size(pic.min + vec2(w * 0.38, 11.0 + 12.0 * k as f32), vec2(w * len, 4.0)), 2, c);
    }
    let edge = if on {
        Stroke::new(2.5, now.accent)
    } else {
        Stroke::new(1.0, if resp.hovered() || resp.has_focus() { now.dim } else { now.line })
    };
    p.rect_stroke(pic, round, edge, StrokeKind::Outside);
    let g = super::theme::layout(
        p,
        w,
        1,
        name,
        if on { bold(12.0) } else { font(12.0) },
        if on { now.text } else { now.dim },
        egui::Align::LEFT,
    );
    p.galley(pos2(r.center().x - g.size().x / 2.0, pic.max.y + 6.0), g, now.text);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, name));
    resp.clicked()
}

impl App {
    pub(super) fn settings(&mut self, ui: &mut Ui, part: &mut Part, acts: &mut Vec<Action>) {
        let t = self.t;
        choice(ui, t, part, &[(Part::Look, "Appearance"), (Part::Files, "Files"), (Part::More, "More")]);
        ui.add_space(4.0);
        let tall = (ui.ctx().content_rect().height() - 210.0).clamp(160.0, 520.0);
        egui::ScrollArea::vertical()
            .id_salt(*part as u8)
            .max_height(tall)
            .min_scrolled_height(tall)
            .auto_shrink(false)
            .show(ui, |ui| {
                // Not under the scroll bar.
                egui::Frame::NONE.inner_margin(egui::Margin { left: 3, right: 12, top: 3, bottom: 3 }).show(ui, |ui| {
                    match part {
                        Part::Look => self.settings_look(ui, acts),
                        Part::Files => self.settings_files(ui, acts),
                        Part::More => self.settings_more(ui, acts),
                    }
                });
            });
    }

    fn settings_look(&mut self, ui: &mut Ui, acts: &mut Vec<Action>) {
        let t = self.t;
        heading(ui, "Theme");
        ui.label(RichText::new("Only for Platter. The rest of your desktop stays as it is.").color(t.dim).size(12.0));
        ui.add_space(4.0);
        let n = (ui.available_width() / 128.0).floor().clamp(2.0, 5.0);
        let w = ((ui.available_width() - 14.0 * (n - 1.0)) / n).floor();
        let mut all: Vec<(Look, &str, Theme)> = vec![
            (Look::System, "Same as desktop", self.system_theme().clone()),
            (Look::Light, "Light", LIGHT.clone()),
            (Look::Dark, "Dark", DARK.clone()),
        ];
        all.extend(themes::ALL.iter().map(|n| (Look::Named(n.id), n.name, Theme::from_palette(&n.palette))));
        all.push((Look::Custom, "Your own", self.custom_theme()));
        let mut pick = None;
        egui::Grid::new("themes").spacing(vec2(14.0, 12.0)).show(ui, |ui| {
            for (k, (look, name, theme)) in all.iter().enumerate() {
                if swatch(ui, t, theme, name, self.cfg.look == *look, w) {
                    pick = Some(*look);
                }
                if (k + 1) % n as usize == 0 {
                    ui.end_row();
                }
            }
        });
        if let Some(l) = pick {
            acts.push(Action::Look(l));
        }
        if self.cfg.look == Look::Custom {
            let mut c = self.cfg.colours;
            for (k, name) in ["Window and sidebar", "Behind files", "Text"].into_iter().enumerate() {
                row(ui, t, name, "", |ui| {
                    ui.color_edit_button_srgb(&mut c[k]);
                });
            }
            if c != self.cfg.colours {
                self.cfg.colours = c;
                self.apply_look();
            }
        }

        heading(ui, "Accent colour");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let mut now = self.cfg.accent;
            let dot = |ui: &mut Ui, c: Color32, name: &str, on: bool| {
                let (r, q) = ui.allocate_exact_size(vec2(26.0, 28.0), Sense::click());
                ui.painter().circle_filled(r.center(), 10.0, c);
                if on || q.hovered() || q.has_focus() {
                    ui.painter().circle_stroke(
                        r.center(),
                        12.5,
                        Stroke::new(if on { 2.0 } else { 1.0 }, if on { t.text } else { t.dim }),
                    );
                }
                q.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, name));
                q.on_hover_text(name).clicked()
            };
            let mut plain = self.plain_theme().accent;
            if self.cfg.look == Look::Custom {
                plain = LIGHT.accent;
            }
            if dot(ui, plain, "From the theme", now.is_none()) {
                now = None;
            }
            ui.painter().vline(ui.cursor().min.x, ui.max_rect().y_range().shrink(5.0), Stroke::new(1.0, t.line));
            ui.add_space(1.0);
            for (name, c) in themes::ACCENTS {
                if dot(ui, Color32::from_rgb(c[0], c[1], c[2]), name, now == Some(c)) {
                    now = Some(c);
                }
            }
            let mut own: Rgb = now.unwrap_or([plain.r(), plain.g(), plain.b()]);
            if ui.color_edit_button_srgb(&mut own).on_hover_text("Any other colour").changed() {
                now = Some(own);
            }
            if now != self.cfg.accent {
                self.cfg.accent = now;
                self.apply_look();
            }
        });

        let mut tint = self.cfg.tint;
        row(ui, t, "Folders in this colour", "In the style of the icons you chose. Off: as the icons come.", |ui| {
            if switch(ui, t, &mut tint, "Folders in this colour") {
                self.cfg.tint = tint;
                self.apply_look();
            }
        });

        heading(ui, "Window");
        self.app_size_row(ui, false);
        row(ui, t, "Icons", "", |ui| self.icon_choice(ui, acts));
        row(
            ui,
            t,
            "App icon in the colours of the desktop",
            "In the panel and the menu, once they look again.",
            |ui| {
                if switch(ui, t, &mut self.cfg.icon_follows, "App icon in the colours of the desktop") {
                    acts.push(Action::AppIcon);
                }
            },
        );
        let mut own = self.cfg.own_frame;
        row(
            ui,
            t,
            "Title bar in the toolbar, with round corners",
            "Off: the frame and corners your desktop gives every window.",
            |ui| {
                if switch(ui, t, &mut own, "Title bar in the toolbar") {
                    acts.push(Action::OwnFrame(own));
                }
            },
        );
        if own && !self.edge.composed() {
            ui.label(
                RichText::new("The corners are square because your desktop has its window effects turned off.")
                    .color(t.dim)
                    .size(11.5),
            );
        }
    }

    fn icon_choice(&mut self, ui: &mut Ui, acts: &mut Vec<Action>) {
        let desk = if self.desktop.icons.is_empty() {
            "Same as desktop".into()
        } else {
            format!("Same as desktop ({})", self.desktop.icons)
        };
        let now = match &self.cfg.icons {
            Icons::Desktop => desk.clone(),
            Icons::Own => "Platter's own".into(),
            Icons::Theme(n) => n.clone(),
        };
        let list =
            egui::ComboBox::from_id_salt("icons").selected_text(&now).width(210.0).height(320.0).show_ui(ui, |ui| {
                let mut line = |ui: &mut Ui, i: Icons, n: &str| {
                    if ui.selectable_label(self.cfg.icons == i, n).clicked() {
                        acts.push(Action::Icons(i));
                    }
                };
                line(ui, Icons::Desktop, &desk);
                line(ui, Icons::Own, "Platter's own");
                ui.separator();
                // Looked up when this opens, which takes a moment the first time.
                match self.wanted_icon_themes() {
                    None => drop(ui.label("Looking for others…")),
                    Some(all) => {
                        for n in all {
                            if ui.selectable_label(self.cfg.icons == Icons::Theme(n.clone()), &n).clicked() {
                                acts.push(Action::Icons(Icons::Theme(n)));
                            }
                        }
                    }
                }
            });
        super::theme::named_list(&list.response, "Icons", &now);
    }

    fn settings_files(&mut self, ui: &mut Ui, acts: &mut Vec<Action>) {
        let t = self.t;
        ui.add_space(4.0);
        row(ui, t, "Begin with", "What a new window and a new tab show.", |ui| {
            choice(ui, t, &mut self.cfg.home_first, &[(false, "Overview"), (true, "Home")]);
        });
        let mut c = self.cfg.clone();
        row(
            ui,
            t,
            "Remember the view of each folder",
            "List or icons, their size and the order. Off: all folders are shown in the same way.",
            |ui| {
                if switch(ui, t, &mut c.folder_views, "Remember the view of each folder") {
                    acts.push(Action::FolderViews(c.folder_views));
                }
            },
        );
        let own = self.views.count();
        if own > 0 {
            let note = format!("{} now.", fmt::plural(own as u64, "folder has one", "folders have one"));
            row(ui, t, "Views that differ from the usual one", &note, |ui| {
                if secondary(ui, "Forget them").clicked() {
                    acts.push(Action::ForgetViews);
                }
            });
        }
        row(ui, t, "Show hidden files", "Files whose name starts with a dot.", |ui| {
            if switch(ui, t, &mut c.hidden, "Show hidden files") {
                acts.push(Action::ToggleHidden);
            }
        });
        row(ui, t, "Show folder sizes", "Adds up everything inside each folder.", |ui| {
            if switch(ui, t, &mut c.folder_sizes, "Show folder sizes") {
                acts.push(Action::ToggleSizes);
            }
        });
        row(ui, t, "Show the preview pane", "Next to the files, on the right.", |ui| {
            if switch(ui, t, &mut c.preview, "Show the preview pane") {
                acts.push(Action::TogglePreview);
            }
        });
        row(ui, t, "Say what a file is when I point at it", "", |ui| {
            switch(ui, t, &mut self.cfg.tips, "Say what a file is when I point at it");
        });
        row(ui, t, "Open the same folders next time", "", |ui| {
            switch(ui, t, &mut self.cfg.reopen, "Open the same folders next time");
        });

        heading(ui, "Dates");
        let mut d = self.cfg.dates;
        let styles = self.date_styles();
        let now = styles.iter().find(|s| s.0 == d.style).map_or("", |s| &s.2);
        row(ui, t, "How dates look", "", |ui| {
            let list = egui::ComboBox::from_id_salt("dates").selected_text(now).width(250.0).show_ui(ui, |ui| {
                for (style, name, example) in &styles {
                    if ui.add(egui::Button::selectable(d.style == *style, *name).shortcut_text(example)).clicked() {
                        d.style = *style;
                    }
                }
            });
            super::theme::named_list(&list.response, "How dates look", now);
        });
        row(ui, t, "Day of the week", "", |ui| {
            switch(ui, t, &mut d.weekday, "Day of the week");
        });
        row(ui, t, "Seconds", "", |ui| {
            switch(ui, t, &mut d.seconds, "Seconds");
        });
        row(ui, t, "Clock", "", |ui| {
            let name = CLOCKS.iter().find(|c| c.0 == d.clock).map_or("", |c| c.1);
            let list = egui::ComboBox::from_id_salt("clock").selected_text(name).width(250.0).show_ui(ui, |ui| {
                for (clock, name) in CLOCKS {
                    ui.selectable_value(&mut d.clock, clock, name);
                }
            });
            super::theme::named_list(&list.response, "Clock", name);
        });
        if d != self.cfg.dates {
            acts.push(Action::Dates(d));
        }
    }

    fn settings_more(&mut self, ui: &mut Ui, acts: &mut Vec<Action>) {
        let t = self.t;
        ui.add_space(4.0);
        let mut button = |ui: &mut Ui, name: &str, note: &str, label: &str, a: Action| {
            row(ui, t, name, note, |ui| {
                if secondary(ui, label).clicked() {
                    acts.push(a);
                }
            });
        };
        button(
            ui,
            "Right-click menu",
            "Open files in an app you choose, or run a command.",
            "Change…",
            Action::ManageActions,
        );
        button(
            ui,
            "Types of new files",
            "Any file you put into this folder shows up under “New”.",
            "Open folder",
            Action::OpenTemplates,
        );
        button(ui, "Keyboard shortcuts", "", "Show", Action::Shortcuts);
        ui.add_space(8.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        elided(
            ui.painter(),
            pos2(r.min.x, r.center().y),
            r.width(),
            &format!("Platter {}", env!("CARGO_PKG_VERSION")),
            font(11.5),
            t.dim,
        );
        text(ui.painter(), pos2(r.max.x, r.center().y), Align2::RIGHT_CENTER, ph::HARD_DRIVES, font(14.0), t.faint);
    }
}
