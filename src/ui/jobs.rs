//! File jobs in the window: starting them, showing how far they are, passing
//! on what they ask, and saying how they ended.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use eframe::egui::{self, Align2, Color32, Key, Rect, RichText, Sense, TextEdit, Ui, pos2, vec2};
use egui_phosphor::regular as ph;

use super::dialogs::{Dialog, Report, buttons, focus_new};
use super::theme::{Theme, bold, elided, font, icon_button_at, meter, primary, secondary, text, tick_box, width};
use super::{Action, App, Loc, icons, thread};
use crate::core::apps;
use crate::core::dates::Days;
use crate::core::drives::Bus;
use crate::core::fmt;
use crate::core::jobs::{Event, State};
use crate::core::kinds::{Class, classify};
use crate::core::ops::{Choice, Clash, ClashSort, Kind, Op, Outcome, Question, Reply, Side, valid_name};

/// A job that took this long is worth a message if nobody is looking.
const LONG: f64 = 10.0;

/// The answer being given to a job.
pub struct Asking {
    job: u64,
    question: Question,
    all: bool,
    /// Another name being typed.
    name: Option<String>,
    password: String,
    show: bool,
}

impl App {
    // -------------------------------------------------------- start and end

    /// Start a job, or line it up behind others.
    pub(super) fn begin(&mut self, op: Op, title: String, done: String) -> u64 {
        let disks = self.snapshot();
        let to = op.places().1;
        self.jobs_hidden = false;
        // On these, everything has to be written before saying that it is done.
        let flush =
            to.and_then(|p| self.volume_of(&disks, &p)).is_some_and(|(d, _)| d.external() || d.bus == Bus::Network);
        self.jobs.add(op, title, done, flush)
    }

    pub(super) fn job_event(&mut self, e: Event) {
        if let Event::Ended(id) = e {
            self.job_done(id);
        }
    }

    fn job_done(&mut self, id: u64) {
        let Some((i, mut o)) = self.jobs.finish(id) else { return };
        let job = &self.jobs.all()[i];
        let (title, done, after, asked) = (job.title.clone(), job.done.clone(), job.after, job.asked);
        let (took, again) = job.end.as_ref().map_or((0.0, false), |e| (e.took, e.again.is_some()));
        let delete = job.end.as_ref().and_then(|e| e.again.as_ref()).map_or(Vec::new(), |op| op.trashes().to_vec());
        self.after_cut(id, &o);
        let undoable = o.undo.is_some();
        if let Some(u) = o.undo.take().filter(|u| !u.label.is_empty()) {
            self.undo.push(u);
            if self.undo.len() > 50 {
                self.undo.remove(0);
            }
        }
        let failed = o.errors.len();
        if failed > 0 {
            let say = format!("{title}: {} did not work.", fmt::plural(failed as u64, "item", "items"));
            self.notify(took, "Not everything worked", &say);
            self.show(Dialog::Errors(Box::new(Report {
                title,
                errors: std::mem::take(&mut o.errors),
                after,
                again: again.then_some(id),
                delete,
                worked: undoable || !o.results.is_empty(),
            })));
        } else if o.cancelled {
            self.say(format!("{title}: stopped. Nothing unfinished was left behind."), undoable);
        } else {
            let mut done = done;
            if o.skipped > 0 {
                done += &format!(" {} left out.", fmt::plural(o.skipped, "item was", "items were"));
            }
            if o.apart > 0 {
                done += &format!(
                    " {} hard-linked to others in it, and {} now.",
                    fmt::plural(o.apart, "file was", "files were"),
                    if o.apart == 1 { "is a separate copy" } else { "are separate copies" }
                );
            }
            self.notify(took, "Done", &done);
            if !done.is_empty() {
                self.say(done, undoable);
            }
        }
        if let Loc::Folder(here) = &self.tab().loc {
            let mine: Vec<PathBuf> = o.results.into_iter().filter(|p| p.parent() == Some(here)).collect();
            // What has been chosen since then is what the next key is meant for.
            if !mine.is_empty() && self.tab().chosen.is_none_or(|c| c < asked) {
                self.tab_mut().want = mine;
            }
        }
        // Some drives send no change events, so look again regardless.
        for i in 0..self.tabs.len() {
            if matches!(self.tabs[i].loc, Loc::Folder(_) | Loc::Recent | Loc::Trash) {
                self.load(i);
            }
        }
        self.forget_sizes();
        self.refresh_props();
        self.drives.refresh();
        if std::mem::take(&mut self.remeasure)
            && let Loc::Space { root, .. } = self.tab().loc.clone()
        {
            self.ensure_scan(&root, true);
        }
    }

    /// What was cut stays on the clipboard until it has really been moved.
    fn after_cut(&mut self, id: u64, o: &Outcome) {
        let offered = self.files.ours() == Some(true);
        let Some(c) = self.clip.as_mut().filter(|c| c.job == Some(id)) else { return };
        c.job = None;
        if o.errors.is_empty() && !o.cancelled {
            self.clip = None;
        } else if let Some(u) = &o.undo {
            c.items.retain(|p| !u.moved.iter().any(|m| m.0 == *p));
            if c.items.is_empty() {
                self.clip = None;
            }
        }
        // Others must not get what is not there any more.
        if offered {
            self.offer_clip();
        }
    }

    /// Tell the desktop, if somebody is waiting for this in another window.
    fn notify(&self, took: f64, head: &str, body: &str) {
        if self.was_focused || took < LONG {
            return;
        }
        let (head, body) = (head.to_string(), body.to_string());
        thread("notify", move || apps::notify(&head, &body));
    }

    /// Do once more what has not worked.
    pub(super) fn try_again(&mut self, id: u64) {
        if let Some((op, title, done, flush)) = self.jobs.take_again(id) {
            self.jobs.add(op, title, done, flush);
        }
    }

    // ------------------------------------------------------------ the panel

    /// The button in the toolbar. Always there: what has ended can be looked up
    /// as well.
    pub(super) fn jobs_button(&mut self, ui: &Ui, at: Rect) {
        let t = self.t;
        let active = self.jobs.active();
        let trouble = self.jobs.all().iter().any(|j| matches!(j.state(), State::Failed | State::CompletedWithErrors));
        let tip = if active > 0 {
            format!("{} running", fmt::plural(active as u64, "file job", "file jobs"))
        } else {
            "File jobs  (Ctrl+J)".into()
        };
        let glyph = if active > 0 {
            ""
        } else if trouble {
            ph::WARNING_CIRCLE
        } else {
            ph::CLOCK_COUNTER_CLOCKWISE
        };
        self.jobs_at = at;
        let q = icon_button_at(ui, t, at, glyph, &tip, true, self.jobs_open);
        if active > 0 {
            // A ring that fills up: all running jobs together.
            let known: Vec<f32> =
                self.jobs.all().iter().filter(|j| j.end.is_none()).filter_map(|j| j.progress.fraction()).collect();
            let done = if known.is_empty() { None } else { Some(known.iter().sum::<f32>() / known.len() as f32) };
            ring(ui.painter(), at.center(), 7.5, done, ui.input(|i| i.time) as f32, (t.accent, t.track));
        }
        if q.clicked() {
            self.jobs_open = !self.jobs_open;
            self.jobs_hidden = !self.jobs_open;
        }
    }

    pub(super) fn show_jobs(&mut self, ctx: &egui::Context) {
        let active = self.jobs.active();
        if active == 0 {
            self.jobs_hidden = false;
        } else {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        // Quick ones end before anyone could read about them.
        let slow = |j: &crate::core::jobs::Job| j.end.is_none() && j.progress.started.elapsed().as_millis() > 350;
        let shown: Vec<u64> = self
            .jobs
            .all()
            .iter()
            .rev()
            .filter(|j| self.jobs_open || (!self.jobs_hidden && slow(j)))
            .map(|j| j.id)
            .collect();
        if !self.jobs_open && (shown.is_empty() || self.jobs_hidden) {
            return;
        }
        let t = self.t;
        let screen = ctx.content_rect();
        let w = 372.0f32.min(screen.width() - 36.0);
        let tall = (screen.height() - 170.0).max(90.0);
        let frame = egui::Frame::NONE
            .fill(t.card)
            .corner_radius(12)
            .inner_margin(egui::Margin::symmetric(16, 10))
            .stroke(egui::Stroke::new(1.0, t.line))
            .shadow(ctx.global_style().visuals.popup_shadow);
        let panel = egui::Area::new(egui::Id::unique("jobs"))
            .order(egui::Order::Middle)
            .anchor(Align2::RIGHT_BOTTOM, vec2(-18.0, -44.0))
            .show(ctx, |ui| {
                frame.show(ui, |ui| {
                    ui.set_width(w - 32.0);
                    ui.spacing_mut().item_spacing.y = 5.0;
                    let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
                    let name = if active > 0 {
                        fmt::plural(active as u64, "file job", "file jobs")
                    } else {
                        "File jobs".into()
                    };
                    text(ui.painter(), pos2(head.min.x, head.center().y), Align2::LEFT_CENTER, name, bold(13.0), t.dim);
                    let b = |k: f32| {
                        Rect::from_center_size(pos2(head.max.x - 12.0 - 28.0 * k, head.center().y), vec2(26.0, 24.0))
                    };
                    if icon_button_at(ui, t, b(0.0), ph::CARET_DOWN, "Hide. The work goes on.", true, false).clicked() {
                        (self.jobs_open, self.jobs_hidden) = (false, true);
                    }
                    if self.jobs_open
                        && self.jobs.all().len() > active
                        && icon_button_at(ui, t, b(1.0), ph::BROOM, "Clear what has ended", true, false).clicked()
                    {
                        self.jobs.forget_ended();
                    }
                    if shown.is_empty() {
                        ui.label(
                            RichText::new(
                                "Nothing is running. Copying, moving, compressing and deleting show up here.",
                            )
                            .color(t.dim)
                            .size(12.0),
                        );
                    }
                    // Without the smallest height it could never become taller again.
                    egui::ScrollArea::vertical().max_height(tall).min_scrolled_height(tall).show(ui, |ui| {
                        for (k, id) in shown.into_iter().enumerate() {
                            if k > 0 {
                                ui.add_space(3.0);
                                ui.separator();
                            }
                            ui.push_id(id, |ui| self.job_row(ui, id));
                        }
                    });
                });
            })
            .response
            .rect;
        // Out of the way as soon as somebody goes on with something else. While
        // work goes on, a ring in the toolbar shows it.
        let beside = |i: &egui::InputState| {
            i.pointer.any_pressed()
                && i.pointer.interact_pos().is_some_and(|p| !panel.contains(p) && !self.jobs_at.contains(p))
        };
        if self.quick.is_none() && self.dialog.is_none() && ctx.input(beside) {
            (self.jobs_open, self.jobs_hidden) = (false, active > 0);
        }
    }

    fn job_row(&mut self, ui: &mut Ui, id: u64) {
        let t = self.t;
        let Some(i) = self.jobs.all().iter().position(|j| j.id == id) else { return };
        let state = self.jobs.state(i);
        let (speed, left) = self.jobs.all_mut()[i].pace();
        let job = &self.jobs.all()[i];
        let g = job.progress.clone();
        let (title, to) = (job.title.clone(), job.to.clone());
        let (done, total) = (g.done_bytes.load(Relaxed), g.total_bytes.load(Relaxed));
        let (items, all) = (g.done_items.load(Relaxed), g.total_items.load(Relaxed));
        let again = job.end.as_ref().is_some_and(|e| e.again.is_some());
        let errors = job.end.as_ref().map_or(0, |e| e.errors.len());

        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
        let mut x = head.max.x - 12.0;
        let mut button = |ui: &Ui, glyph: &str, tip: &str| {
            let r = Rect::from_center_size(pos2(x, head.center().y), vec2(26.0, 24.0));
            x -= 28.0;
            icon_button_at(ui, t, r, glyph, tip, true, false).clicked()
        };
        match &state {
            State::Cancelled | State::Completed | State::CompletedWithErrors | State::Failed => {
                if let Some(d) = to.clone().filter(|_| state != State::Failed)
                    && button(ui, ph::FOLDER_OPEN, "Show the folder")
                {
                    self.actions.push(Action::Go(Loc::Folder(d)));
                }
                if again && button(ui, ph::ARROW_CLOCKWISE, "Try again what did not work") {
                    self.actions.push(Action::TryAgain(id));
                }
            }
            State::Cancelling | State::Finishing => {}
            _ => {
                if button(ui, ph::X, "Stop") {
                    self.jobs.cancel(id);
                }
                if matches!(state, State::Running | State::Paused | State::Preparing) {
                    let paused = state == State::Paused;
                    if button(ui, if paused { ph::PLAY } else { ph::PAUSE }, if paused { "Go on" } else { "Pause" }) {
                        g.pause.store(!paused, Relaxed);
                    }
                }
                if matches!(state, State::Running)
                    && total > 0
                    && self.jobs.all()[i].copies
                    && button(ui, ph::SKIP_FORWARD, "Leave out the file it is at")
                {
                    g.skip.store(true, Relaxed);
                }
            }
        }
        elided(ui.painter(), pos2(head.min.x, head.center().y), x - head.min.x + 8.0, &title, bold(12.5), t.text);

        let bar = |ui: &mut Ui, f: Option<f32>| {
            let (r, q) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
            q.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::ProgressIndicator,
                    true,
                    f.map_or_else(|| title.clone(), |f| format!("{title}, {:.0} %", f * 100.0)),
                )
            });
            match f {
                Some(f) => meter(ui.painter(), r, f, (t.accent, t.track)),
                None => {
                    // Something moves, but nobody says how far it is.
                    ui.painter().rect_filled(r, 3, t.track);
                    let at = (ui.input(|i| i.time) as f32 * 0.6).fract() * 1.3 - 0.3;
                    let part =
                        Rect::from_min_size(pos2(r.min.x + r.width() * at, r.min.y), vec2(r.width() * 0.3, r.height()));
                    ui.painter().rect_filled(part.intersect(r), 3, t.accent);
                }
            }
        };
        let of = || {
            if total > 0 {
                format!("{} of {}", fmt::bytes(done.min(total)), fmt::bytes(total))
            } else if all > 0 {
                format!("{} of {}", fmt::count(items.min(all)), fmt::plural(all, "item", "items"))
            } else {
                String::new()
            }
        };
        let took = |e: &crate::core::jobs::End| fmt::duration(e.took);
        let end = self.jobs.all()[i].end.as_ref();
        let line = match &state {
            State::Queued(Some(n)) => format!("Waits for “{n}”"),
            State::Queued(None) => "Waits for its turn".into(),
            State::Preparing => format!("Preparing: {}", fmt::plural(all, "item", "items")),
            State::Running => {
                let mut s = of();
                if let Some(v) = speed {
                    s += &format!(", {}/s", fmt::bytes(v as u64));
                }
                if let Some(l) = left {
                    s += &format!(", {} left", fmt::duration(l));
                }
                if s.is_empty() { "Working…".into() } else { s }
            }
            State::Paused => format!("Paused. {}", of()),
            State::Waiting => "Waits for your answer".into(),
            State::Finishing => "Writing the last of it to the drive. Do not unplug it yet.".into(),
            State::Checking => "Comparing the copies with the originals, which are then removed".into(),
            State::Cancelling => "Stopping…".into(),
            State::Cancelled => "Stopped".into(),
            State::Completed => format!("Done in {}", end.map(took).unwrap_or_default()),
            State::CompletedWithErrors => {
                format!("Done, but {} did not work", fmt::plural(errors as u64, "item", "items"))
            }
            State::Failed => "Did not work".into(),
        };
        if !state.ended() && !matches!(state, State::Queued(_)) {
            bar(ui, if state == State::Finishing { Some(0.99) } else { g.fraction() });
        }
        let detailed = self.jobs_detailed.contains(&id);
        let ink = if matches!(state, State::Failed | State::CompletedWithErrors) { t.crit } else { t.dim };
        ui.horizontal(|ui| {
            let more = if detailed { ph::CARET_DOWN } else { ph::CARET_RIGHT };
            let label = format!("{more}  {line}");
            let q = ui
                .add(egui::Button::new(RichText::new(label).size(12.0).color(ink)).frame(false).truncate())
                .on_hover_text(if detailed { "Less" } else { "More about this" });
            if q.clicked() && !self.jobs_detailed.remove(&id) {
                self.jobs_detailed.insert(id);
            }
        });
        if !detailed {
            return;
        }
        let job = &self.jobs.all()[i];
        let mut rows: Vec<(&str, String)> = Vec::new();
        if let Some(p) = &job.from {
            rows.push(("From", p.display().to_string()));
        }
        if let Some(p) = &job.to {
            rows.push(("To", p.display().to_string()));
        }
        let now = g.current();
        if !state.ended() && !now.as_os_str().is_empty() {
            rows.push(("Now", fmt::name(&now)));
        }
        if all > 0 {
            rows.push(("Items", format!("{} of {}", fmt::count(items.min(all)), fmt::count(all))));
        }
        if total > 0 {
            rows.push(("Size", format!("{} of {}", fmt::bytes(done.min(total)), fmt::bytes(total))));
        }
        if let Some(e) = &job.end {
            if e.skipped > 0 {
                rows.push(("Left out", fmt::count(e.skipped)));
            }
        } else if !matches!(state, State::Queued(_)) {
            rows.push(("Time", format!("{} so far", fmt::duration(g.worked()))));
        }
        egui::Grid::new("details").num_columns(2).spacing([12.0, 3.0]).show(ui, |ui| {
            for (k, v) in rows {
                ui.label(RichText::new(k).color(t.dim).size(11.5));
                ui.add(egui::Label::new(RichText::new(&v).size(11.5)).truncate()).on_hover_text(v);
                ui.end_row();
            }
        });
        for (p, msg) in job.end.iter().flat_map(|e| &e.errors).take(5) {
            ui.add(egui::Label::new(RichText::new(format!("{}: {msg}", fmt::name(p))).color(t.dim).size(11.5)).wrap());
        }
        if errors > 5 {
            ui.label(RichText::new(format!("and {} more", fmt::count(errors as u64 - 5))).color(t.dim).size(11.5));
        }
    }

    // ------------------------------------------------------------ questions

    /// What a running job wants to know. Comes after any other dialog.
    pub(super) fn show_question(&mut self, ctx: &egui::Context) {
        let Some((job, question)) = self.jobs.question().filter(|_| self.dialog.is_none() && !self.naming()) else {
            self.asking = None;
            return;
        };
        if self.asking.is_none() && !self.may_come_up(ctx) {
            return;
        }
        let mut a = match self.asking.take() {
            Some(a) if a.job == job && a.question == question => a,
            _ => Asking { job, question, all: false, name: None, password: String::new(), show: false },
        };
        let t = self.t;
        let frame = egui::Frame::NONE
            .fill(t.card)
            .corner_radius(14)
            .inner_margin(22)
            .stroke(egui::Stroke::new(1.0, t.line))
            .shadow(ctx.global_style().visuals.window_shadow);
        let enter = super::theme::usual_answer(ctx);
        let esc = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut reply = None;
        egui::Modal::new(egui::Id::unique("question")).frame(frame).show(ctx, |ui| {
            let wide = if matches!(a.question, Question::Clash(_)) { 556.0f32 } else { 460.0 };
            ui.set_width(wide.min(ctx.content_rect().width() - 76.0));
            ui.spacing_mut().item_spacing.y = 8.0;
            reply = match a.question.clone() {
                Question::Clash(c) => self.ask_clash(ui, &mut a, &c, enter),
                Question::Password { archive, wrong } => ask_password(ui, t, &mut a, &archive, wrong, enter),
                Question::Huge { archive, packed, unpacked } => ask_huge(ui, t, &archive, packed, unpacked, enter),
            };
        });
        if esc && reply.is_none() {
            // Out of the name first, then out of the question.
            if a.name.take().is_none() {
                reply = Some(Reply::Cancel);
            }
        }
        if let Some(r) = reply {
            if let Some(j) = self.jobs.get(job) {
                j.progress.reply(r);
            }
            ctx.request_repaint();
        } else {
            self.asking = Some(a);
        }
    }

    fn ask_clash(&mut self, ui: &mut Ui, a: &mut Asking, c: &Clash, enter: bool) -> Option<Reply> {
        let t = self.t;
        let sort = c.sort();
        let name = fmt::name(&c.existing.path);
        let kind = match c.existing.kind {
            Kind::Folder => "A folder",
            Kind::File => "A file",
            Kind::Link => "A link",
        };
        let place = c.existing.path.parent().map(|p| self.name_of(p)).unwrap_or_default();
        ui.add(
            egui::Label::new(RichText::new(format!("{kind} called “{name}” is already in “{place}”")).font(bold(16.0)))
                .wrap(),
        );
        let (new, old) = (&c.incoming, &c.existing);
        ui.columns(2, |cols| {
            self.side(&mut cols[0], "The new one", new, old);
            self.side(&mut cols[1], "Already there", old, new);
        });
        let say = match sort {
            ClashSort::Folders => {
                "Merge puts the contents together, and asks again about files that are in both. Replace moves the old folder to the Trash."
            }
            _ => "Replace moves the old one to the Trash.",
        };
        ui.add(egui::Label::new(RichText::new(say).color(t.dim).size(12.0)).wrap());
        let mut out = None;
        if let Some(n) = &mut a.name {
            let r = super::dialogs::field(ui, t, n, "Another name", "clash-name");
            focus_new(ui, &r, n);
            let bad = valid_name(n).err().or((*n == name).then_some("That name is taken."));
            ui.label(RichText::new(bad.unwrap_or(" ")).color(t.dim).size(12.0));
            buttons(ui, |ui| {
                let ok = ui.add_enabled_ui(bad.is_none(), |ui| primary(ui, t, "Use this name", false).clicked()).inner;
                if bad.is_none() && (ok || enter) {
                    out = Some(Choice::Rename(n.clone()));
                }
                if secondary(ui, "Back").clicked() {
                    out = Some(Choice::Cancel);
                }
            });
            if out == Some(Choice::Cancel) {
                a.name = None;
                return None;
            }
            return out.map(|choice| Reply::Clash { choice, all: false });
        }
        if c.more {
            let what = match sort {
                ClashSort::Folders => "Do the same with all other folders that are already there",
                ClashSort::Files => "Do the same with all other files that are already there",
                ClashSort::Mixed => "Do the same whenever a file and a folder have the same name",
            };
            tick_box(ui, t, &mut a.all, what);
        }
        ui.add_space(6.0);
        buttons(ui, |ui| {
            let folders = sort == ClashSort::Folders;
            if primary(ui, t, if folders { "Merge" } else { "Keep both" }, false).clicked() || enter {
                out = Some(if folders { Choice::Merge } else { Choice::KeepBoth });
            }
            if secondary(ui, "Replace").clicked() {
                out = Some(Choice::Replace);
            }
            if folders && secondary(ui, "Keep both").clicked() {
                out = Some(Choice::KeepBoth);
            }
            if c.more && secondary(ui, "Skip").clicked() {
                out = Some(Choice::Skip);
            }
            if !a.all && secondary(ui, "Rename…").clicked() {
                a.name = Some(name.clone());
            }
            if secondary(ui, "Stop").clicked() {
                out = Some(Choice::Cancel);
            }
        });
        out.map(|choice| Reply::Clash { choice, all: a.all })
    }

    /// One of the two that want the same name, and how it differs.
    fn side(&mut self, ui: &mut Ui, label: &str, s: &Side, other: &Side) {
        let t = self.t;
        let (r, q) = ui.allocate_exact_size(vec2(ui.available_width(), 92.0), Sense::hover());
        q.on_hover_text(s.path.display().to_string());
        let p = ui.painter().clone();
        p.rect_filled(r, 8, t.page);
        text(&p, pos2(r.min.x + 12.0, r.min.y + 15.0), Align2::LEFT_CENTER, label, bold(12.0), t.dim);
        let icon = Rect::from_center_size(pos2(r.min.x + 28.0, r.min.y + 54.0), vec2(34.0, 34.0));
        let name = fmt::name(&s.path);
        let class = if s.kind == Kind::Folder { Class::Folder } else { classify(name.as_bytes()) };
        icons::entry(&p, icon, t, class, &name, self.folder_colour());
        let (x, w) = (r.min.x + 54.0, r.width() - 62.0);
        let mark = |on: bool, s: String, tag: &str| if on { (format!("{s}  ·  {tag}"), t.text) } else { (s, t.dim) };
        let files = s.kind == Kind::File && other.kind == Kind::File;
        let size = match s.kind {
            Kind::Folder => ("Folder".into(), t.dim),
            Kind::Link => ("Link".into(), t.dim),
            Kind::File => mark(files && s.size > other.size, fmt::bytes(s.size), "larger"),
        };
        let now = fmt::now();
        let when = mark(
            s.modified > other.modified,
            self.cfg.dates.form(self.desktop.clock_24h).text(s.modified, &Days::new(now)),
            "newer",
        );
        elided(&p, pos2(x, r.min.y + 38.0), w, &size.0, font(12.5), size.1);
        elided(&p, pos2(x, r.min.y + 56.0), w, &when.0, font(12.5), when.1);
        let at = s.path.parent().map(|p| p.display().to_string()).unwrap_or_default();
        elided(&p, pos2(x, r.min.y + 74.0), w, &path_end(&p, &at, w), font(11.5), t.dim);
    }
}

/// As much of a path as fits. The end says more than the beginning.
fn path_end(p: &egui::Painter, path: &str, w: f32) -> String {
    let mut s = path.to_string();
    let mut rest = path;
    while width(p, &s, font(11.5)) > w
        && let Some((_, r)) = rest.trim_start_matches('/').split_once('/')
    {
        rest = r;
        s = format!("…/{r}");
    }
    s
}

fn ask_password(ui: &mut Ui, t: &Theme, a: &mut Asking, archive: &Path, wrong: bool, enter: bool) -> Option<Reply> {
    ui.add(
        egui::Label::new(RichText::new(format!("“{}” is locked with a password", fmt::name(archive))).font(bold(16.0)))
            .wrap(),
    );
    if wrong {
        ui.label(RichText::new("That password does not fit. Try again.").color(t.crit));
    }
    let id = ui.make_persistent_id("archive-password");
    let r = egui::Frame::NONE
        .fill(t.hover)
        .stroke(egui::Stroke::new(1.0, t.accent))
        .corner_radius(7)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.add(
                TextEdit::singleline(&mut a.password)
                    .id(id)
                    .password(!a.show)
                    .frame(egui::Frame::NONE)
                    .hint_text("Password")
                    .desired_width(f32::INFINITY)
                    .margin(vec2(0.0, 0.0)),
            )
        })
        .inner;
    focus_new(ui, &r, &a.password);
    tick_box(ui, t, &mut a.show, "Show what I type");
    let mut out = None;
    ui.add_space(6.0);
    buttons(ui, |ui| {
        let ready = !a.password.is_empty();
        let go = ui.add_enabled_ui(ready, |ui| primary(ui, t, "Extract", false).clicked()).inner;
        if ready && (go || enter) {
            out = Some(Reply::Password(std::mem::take(&mut a.password)));
        }
        if secondary(ui, "Stop").clicked() {
            out = Some(Reply::Cancel);
        }
    });
    out
}

fn ask_huge(ui: &mut Ui, t: &Theme, archive: &Path, packed: u64, unpacked: u64, enter: bool) -> Option<Reply> {
    ui.add(egui::Label::new(RichText::new(format!("“{}” may be a trap", fmt::name(archive))).font(bold(16.0))).wrap());
    ui.add(egui::Label::new(format!("The archive is {}, and {} have come out of it already. Some archives are made to fill a drive. Go on only if you know where it is from.", fmt::bytes(packed), fmt::bytes(unpacked))).wrap());
    let mut out = None;
    ui.add_space(6.0);
    buttons(ui, |ui| {
        if primary(ui, t, "Stop", false).clicked() || enter {
            out = Some(Reply::Cancel);
        }
        if secondary(ui, "Go on").clicked() {
            out = Some(Reply::GoOn);
        }
    });
    out
}

/// A circle that fills up, or turns while nobody knows how much there is.
fn ring(p: &egui::Painter, c: egui::Pos2, r: f32, done: Option<f32>, time: f32, (ink, track): (Color32, Color32)) {
    use std::f32::consts::{FRAC_PI_2, TAU};
    p.circle_stroke(c, r, egui::Stroke::new(2.5, track));
    let (from, part) = match done {
        Some(f) => (-FRAC_PI_2, f.clamp(0.02, 1.0)),
        None => (time * 4.0 % TAU, 0.25),
    };
    let steps = 32;
    let line: Vec<egui::Pos2> =
        (0..=steps).map(|k| c + r * egui::Vec2::angled(from + TAU * part * k as f32 / steps as f32)).collect();
    p.add(egui::Shape::line(line, egui::Stroke::new(2.5, ink)));
}
