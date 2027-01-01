//! A window of the app without a screen.
#![allow(dead_code)]

use std::path::Path;
use std::sync::Once;
use std::time::{Duration, Instant};

use eframe::egui::{self, Event, Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use platter::args::Place;
use platter::core::config::Config;
use platter::core::drives::{self, Bus, Disk, Role, Usage, Volume};
use platter::core::views::Views;
use platter::ui::{App, Start};

use crate::common::home;

pub const CTRL: Modifiers = Modifiers::COMMAND;
pub const NONE: Modifiers = Modifiers::NONE;

const GB: u64 = 1_000_000_000;

/// One of each kind, all of them made up. Where they are "mounted" is a folder
/// of the tests.
fn some_drives() -> Vec<Disk> {
    let at = home().ancestors().nth(2).unwrap().join("drives");
    let volume = |dev: &str, name: &str, size: u64, used: u64, role: Role, mounted: bool| {
        let mount = mounted.then(|| at.join(name));
        if let Some(m) = &mount {
            std::fs::create_dir_all(m).unwrap();
        }
        let usage = mounted.then(|| Usage { total: size, used, free: size - used, reserved: 0 });
        Volume { dev: dev.into(), name: name.into(), fs: "ext4".into(), size, mount, usage, role, read_only: false }
    };
    let disk = |id: &str, model: &str, bus, rotational, removable, volumes: Vec<Volume>| {
        let size = volumes.iter().map(|v| v.size).sum();
        Disk { id: id.into(), model: model.into(), bus, rotational, removable, size, volumes }
    };
    vec![
        disk(
            "nvme9n1",
            "Inside SSD",
            Bus::Nvme,
            false,
            false,
            vec![
                volume("/dev/nvme9n1p1", "EFI", GB, GB / 2, Role::System("Starts the computer"), false),
                volume("/dev/nvme9n1p2", "Linux", 500 * GB, 200 * GB, Role::Data, true),
                volume("/dev/nvme9n1p3", "Nearly full", 400 * GB, 391 * GB, Role::Data, true),
            ],
        ),
        disk(
            "sdx",
            "Inside disk",
            Bus::Sata,
            true,
            false,
            vec![
                volume("/dev/sdx1", "Films", 4000 * GB, 100 * GB, Role::Data, true),
                volume("/dev/sdx2", "Asleep", 50 * GB, 0, Role::Data, false),
                volume("/dev/sdx3", "Safe", 50 * GB, 0, Role::Locked, false),
                volume("/dev/sdx4", "Odd", 50 * GB, 0, Role::Unknown, false),
            ],
        ),
        disk("sdy", "Stick", Bus::Usb, false, true, vec![volume("/dev/sdy1", "STICK", 32 * GB, GB, Role::Data, true)]),
        disk(
            "sdz",
            "Outside disk",
            Bus::Usb,
            true,
            false,
            vec![volume("/dev/sdz1", "Backup", 2000 * GB, 1500 * GB, Role::Data, true)],
        ),
        disk("sdw", "Outside SSD", Bus::Usb, false, false, vec![volume("/dev/sdw1", "Work", GB, 1, Role::Data, true)]),
        disk(
            "mmcblk9",
            "Card",
            Bus::Card,
            false,
            true,
            vec![volume("/dev/mmcblk9p1", "PHOTOS", GB, 1, Role::Data, true)],
        ),
        disk("sr9", "Disc", Bus::Optical, false, true, vec![volume("/dev/sr9", "MUSIC", GB, GB, Role::Data, true)]),
        disk(
            "network",
            "Network folders",
            Bus::Network,
            false,
            false,
            vec![volume("server:/share", "share", GB, 1, Role::Data, true)],
        ),
    ]
}

/// A window of the app.
pub struct Win {
    pub h: Harness<'static, App>,
    /// What it has put on the clipboard.
    pub clip: String,
}

impl Win {
    pub fn open(dir: Option<&Path>) -> Self {
        Self::with(dir, Config::default(), vec2(1100.0, 720.0))
    }

    pub fn with(dir: Option<&Path>, config: Config, size: egui::Vec2) -> Self {
        Self::with_views(dir, config, Views::default(), size)
    }

    /// Some folders have a view of their own from last time.
    pub fn with_views(dir: Option<&Path>, config: Config, views: Views, size: egui::Vec2) -> Self {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let bin = home().join("no-programs");
            std::fs::create_dir_all(&bin).unwrap();
            // SAFETY: the first window is made before any thread that reads the
            // environment.
            unsafe {
                std::env::set_var("PATH", &bin);
                // No program of this computer may be started by a test.
                std::env::set_var("XDG_DATA_DIRS", &bin);
                // The drives of this computer have a Trash each.
                drives::pretend(some_drives());
                for k in ["DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "XDG_CURRENT_DESKTOP", "TERMINAL"] {
                    std::env::remove_var(k);
                }
            }
        });
        let start = Start {
            config,
            views,
            bad: None,
            place: dir.map_or(Place::Drives, |d| Place::Path(d.into())),
            look: None,
            follow: None,
            born: Instant::now(),
            way: None,
        };
        let h = Harness::builder()
            .with_size(size)
            .with_step_dt(1.0 / 60.0)
            .with_os(egui::os::OperatingSystem::Nix)
            .allow_missing_glyphs()
            .build_eframe(|cc| App::new(cc, start));
        let mut w = Self { h, clip: String::new() };
        w.steps(3);
        w
    }

    pub fn steps(&mut self, n: usize) {
        for _ in 0..n {
            self.h.step();
            for c in &self.h.output().platform_output.commands {
                if let egui::OutputCommand::CopyText(s) = c {
                    self.clip = s.clone();
                }
            }
        }
    }

    /// Draw until something is the case.
    pub fn until(&mut self, what: &str, mut f: impl FnMut(&Self) -> bool) {
        let start = Instant::now();
        while !f(self) {
            assert!(start.elapsed() < Duration::from_secs(10), "never happened: {what}\n{}", self.tree());
            self.steps(1);
            std::thread::sleep(Duration::from_millis(2));
        }
        self.steps(2);
    }

    pub fn key(&mut self, m: Modifiers, k: Key) {
        self.h.key_press_modifiers(m, k);
        self.steps(2);
    }

    pub fn event(&mut self, e: Event) {
        self.h.event(e);
        self.steps(2);
    }

    pub fn write(&mut self, s: &str) {
        self.event(Event::Text(s.into()));
    }

    pub fn sees(&self, name: &str) -> bool {
        self.h.query_all_by_label(name).next().is_some()
    }

    pub fn sees_part(&self, name: &str) -> bool {
        self.h.query_all_by_label_contains(name).next().is_some()
    }

    pub fn click(&mut self, name: &str) {
        self.until(name, |w| w.sees(name));
        self.h.query_all_by_label(name).next().unwrap().click();
        self.steps(3);
    }

    /// The one that was drawn last: a window lies above the rest.
    pub fn click_top(&mut self, name: &str) {
        self.until(name, |w| w.sees(name));
        self.h.query_all_by_label(name).last().unwrap().click();
        self.steps(3);
    }

    /// Ctrl+V, not as fast as a key that is held down.
    pub fn paste(&mut self) {
        std::thread::sleep(Duration::from_millis(130));
        self.event(Event::Paste(self.clip.clone()));
    }

    /// A key that is held down.
    pub fn hold(&mut self, k: Key) {
        for _ in 0..10 {
            self.h.key_down(k);
            self.steps(2);
        }
        self.h.key_up(k);
        self.steps(2);
    }

    /// Type where to go.
    pub fn visit(&mut self, to: &Path) {
        self.key(CTRL, Key::L);
        self.key(CTRL, Key::A);
        self.write(to.to_str().unwrap());
        self.key(NONE, Key::Enter);
        self.steps(5);
    }

    /// Is a text being typed?
    pub fn writing(&self) -> bool {
        self.h.ctx.text_edit_focused()
    }

    /// No work is going on.
    pub fn idle(&mut self) {
        self.until("the work to end", |w| w.h.state().idle());
    }

    pub fn focused(&self, name: &str) -> bool {
        self.h.query_all_by_label(name).any(|n| n.is_focused())
    }

    /// Choose from the menu of what is selected.
    pub fn menu(&mut self, name: &str) {
        self.key(NONE, Key::Menu);
        self.click(name);
    }

    /// Right-click on something, then choose.
    pub fn menu_of(&mut self, on: &str, name: &str) {
        self.until(on, |w| w.sees(on));
        self.h.query_all_by_label(on).next().unwrap().click_secondary();
        self.steps(4);
        self.choose(name);
    }

    /// Where an entry of the open menu is, whatever picture stands before it.
    pub fn entry(&self, name: &str) -> Option<egui::Pos2> {
        let ends = |l: &str| l == name || l.strip_suffix(name).is_some_and(|b| !b.contains(char::is_alphanumeric));
        let v: Vec<_> = self.h.query_all_by(|n| n.label().is_some_and(|l| ends(&l))).collect();
        v.last().map(|n| n.rect().center())
    }

    pub fn choose(&mut self, name: &str) {
        self.until(name, |w| w.entry(name).is_some());
        let at = self.entry(name).unwrap();
        self.h.hover_at(at);
        self.steps(1);
        for pressed in [true, false] {
            let (button, modifiers) = (egui::PointerButton::Primary, NONE);
            self.h.event(Event::PointerButton { pos: at, button, pressed, modifiers });
        }
        self.steps(4);
    }

    /// Click on the first thing whose name begins like this.
    pub fn click_part(&mut self, name: &str) {
        self.until(name, |w| w.sees_part(name));
        self.h.query_all_by_label_contains(name).last().unwrap().click();
        self.steps(3);
    }

    /// Pull from one thing to another.
    pub fn drag(&mut self, from: &str, to: &str) {
        let at = |w: &Self, n: &str| w.h.query_all_by_label(n).next().unwrap().rect().left_center() + vec2(60.0, 0.0);
        let (a, b) = (at(self, from), at(self, to));
        self.h.drag_at(a);
        self.steps(1);
        for k in 1..=4 {
            self.h.hover_at(a.lerp(b, k as f32 / 4.0));
            self.steps(1);
        }
        self.h.drop_at(b);
        self.steps(4);
    }

    /// Everything on the screen, for a failing test.
    pub fn tree(&self) -> String {
        fn go(n: egui_kittest::Node<'_>, deep: usize, out: &mut String) {
            let a = n.accesskit_node();
            let (label, value) = (a.label().unwrap_or_default(), a.value().unwrap_or_default());
            if !label.is_empty() || !value.is_empty() {
                out.push_str(&format!("{}{:?} {label:?} {value:?}\n", "  ".repeat(deep), a.role()));
            }
            for c in n.children() {
                go(c, deep + 1, out);
            }
        }
        let mut s = String::new();
        go(self.h.root(), 0, &mut s);
        s
    }
}
