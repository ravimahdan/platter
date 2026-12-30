//! What the independent verification found in the window, or could not try
//! there. The numbers are those of its reports: B for new defects, F for fixes
//! that were made before.

mod common;
#[path = "common/win.rs"]
mod win;

use std::fs;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Event, Key, Modifiers, Rect, Shape};
use egui_kittest::kittest::Queryable;
use platter::core::ops::Op;
use platter::core::trash;

use common::*;
use win::{CTRL, NONE, Win};

/// The Trash is the same for all tests here, so one after the other.
static TRASH: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn trashed() -> Vec<String> {
    let f = trash::home_trash().join("files");
    if f.is_dir() { names(&f) } else { Vec::new() }
}

fn clear_trash() {
    let _ = fs::remove_dir_all(trash::home_trash());
}

/// A folder with things in it that must survive, and something in the Trash.
fn with_trash(d: &Path) -> PathBuf {
    clear_trash();
    let docs = d.join("docs");
    for n in ["keep.txt", ".hidden", "nest/nested"] {
        put(&docs.join(n), n);
    }
    assert!(go(Op::Trash(vec![put(&d.join("rubbish"), "r"), put(&d.join("old"), "o")])).errors.is_empty());
    docs
}

fn all_there(docs: &Path) {
    assert_eq!(names(docs), [".hidden", "keep.txt", "nest"]);
    assert_eq!(text(docs.join("nest/nested")), "nest/nested");
}

/// Right-click on the Trash at the side and choose to empty it.
fn empty(w: &mut Win) {
    w.menu_of("Trash", "Empty Trash…");
    w.until("the question", |w| w.sees("Empty the Trash?"));
    assert!(w.sees_part("2 items will be deleted"), "{}", w.tree());
    assert!(w.sees_part("rubbish") && !w.sees_part("•  keep.txt"), "names what goes: {}", w.tree());
}

#[test]
fn b01_emptying_the_trash_never_touches_what_is_open() {
    let _one = TRASH.lock().unwrap_or_else(|e| e.into_inner());
    let t = setup();
    let docs = with_trash(t.path());
    // From wherever the window is at that moment.
    for place in ["folder", "everything selected", "search", "two sides", "overview", "Trash"] {
        with_trash(t.path());
        let mut w = Win::open(if place == "overview" { None } else { Some(&docs) });
        if place != "overview" {
            w.until("the list", |w| w.sees("keep.txt"));
        }
        match place {
            "everything selected" => w.key(CTRL, Key::A),
            "search" => {
                w.key(CTRL, Key::F);
                w.write("keep");
                w.key(NONE, Key::Enter);
                w.until("the result", |w| w.sees("keep.txt"));
            }
            "two sides" => w.key(NONE, Key::F3),
            "Trash" => {
                w.click("Trash");
                w.until("what is in it", |w| w.sees("rubbish"));
            }
            _ => {}
        }
        w.steps(10);
        // No is no.
        empty(&mut w);
        w.click("Cancel");
        w.idle();
        assert_eq!(trashed(), ["old", "rubbish"], "{place}");
        all_there(&docs);
        empty(&mut w);
        w.click("Empty Trash");
        w.until("it to be empty", |_| trashed().is_empty());
        w.idle();
        all_there(&docs);
        assert!(names(&trash::home_trash().join("info")).is_empty(), "{place}");
        // Nothing in it any more: it says so and asks nothing.
        w.menu_of("Trash", "Empty Trash…");
        w.until("a word", |w| {
            assert!(!w.sees_part("cannot be looked at"), "{place}: {}", w.tree());
            w.sees_part("The Trash is empty")
        });
        w.steps(10);
        assert!(!w.sees("Empty the Trash?"), "{place}");
        all_there(&docs);
    }
}

/// What gets into the Trash while the question is open was not asked about.
#[test]
fn b01_only_what_was_there_when_it_was_asked() {
    let _one = TRASH.lock().unwrap_or_else(|e| e.into_inner());
    let t = setup();
    let docs = with_trash(t.path());
    let mut w = Win::open(Some(&docs));
    empty(&mut w);
    assert!(go(Op::Trash(vec![put(&t.path().join("later"), "l")])).errors.is_empty());
    // And one of them has been swapped for something else.
    let files = trash::home_trash().join("files");
    fs::rename(files.join("old"), t.path().join("taken out")).unwrap();
    fs::write(files.join("old"), "UNRELATED").unwrap();
    w.click("Empty Trash");
    w.until("it to be done", |_| !files.join("rubbish").exists());
    w.idle();
    assert_eq!(trashed(), ["later", "old"]);
    assert_eq!(text(files.join("old")), "UNRELATED");
    all_there(&docs);
    clear_trash();
}

/// While the question is open, something else comes to the place of the file,
/// or of the folder it is in.
#[test]
fn b02_deleting_is_about_what_was_shown() {
    for how in ["file", "folder", "the folder above", "linked above"] {
        let t = setup();
        let d = t.path().join("d");
        put(&d.join(if how == "folder" { "x/in" } else { "x" }), "shown");
        put(&d.join("other"), "1");
        let mut w = Win::open(Some(&d));
        w.click("x");
        w.key(Modifiers::SHIFT, Key::Delete);
        w.until("the question", |w| w.sees_part("for good?"));
        let away = t.path().join("away");
        fs::create_dir(&away).unwrap();
        match how {
            "file" | "folder" => {
                fs::rename(d.join("x"), away.join("x")).unwrap();
                put(&if how == "file" { d.join("x") } else { d.join("x/in") }, "UNRELATED");
            }
            _ => {
                fs::rename(&d, away.join("d")).unwrap();
                put(&t.path().join("new/x"), "UNRELATED");
                if how == "linked above" {
                    std::os::unix::fs::symlink("new", &d).unwrap();
                } else {
                    fs::rename(t.path().join("new"), &d).unwrap();
                }
            }
        }
        w.click("Delete");
        w.steps(5);
        w.idle();
        w.until("a word about it", |w| w.sees_part("Something else is there now"));
        let now = if how == "folder" { d.join("x/in") } else { d.join("x") };
        assert_eq!(text(now), "UNRELATED", "{how}");
        let was = if how.contains("above") { away.join("d/x") } else { away.join("x") };
        assert!(was.exists(), "{how}: the one that was meant is somewhere else, and stays there");
    }
}

/// An edit is no other file. Who says yes means it all the same.
#[test]
fn b02_an_edited_file_can_still_be_deleted() {
    let t = setup();
    let f = put(&t.path().join("x"), "shown");
    let mut w = Win::open(Some(t.path()));
    w.click("x");
    w.key(Modifiers::SHIFT, Key::Delete);
    w.until("the question", |w| w.sees_part("for good?"));
    fs::write(&f, "edited in place").unwrap();
    w.click("Delete");
    w.until("it to be gone", |_| !f.exists());
}

// -------------------------------------------------------- earlier corrections

/// F14: work ends with a report while somebody types into another dialog.
#[test]
fn f14_a_report_waits_until_the_dialog_is_closed() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let mode = |p: &Path, m| fs::set_permissions(p, std::os::unix::fs::PermissionsExt::from_mode(m)).unwrap();
    // It must still be going on when the dialog opens. If this computer is too
    // fast for that, there is more to do the next time.
    for n in [2_000, 10_000, 50_000] {
        let t = setup();
        let d = t.path();
        for i in 0..n {
            put(&d.join(format!("big/{}/{i}", i % 100)), "x");
        }
        let secret = put(&d.join("big/secret"), "1");
        mode(&secret, 0o000);
        put(&d.join("a.txt"), "a");
        put(&d.join("b.txt"), "b");
        let mut w = Win::open(Some(d));
        w.click("a.txt");
        w.until("the other one", |w| w.sees("big"));
        w.click("big");
        w.event(Event::Copy);
        w.paste();
        w.click("a.txt");
        w.h.query_all_by_label("b.txt").next().unwrap().click_modifiers(CTRL);
        w.steps(3);
        w.key(NONE, Key::F2);
        if w.h.state().idle() {
            continue;
        }
        w.until("the dialog", |w| w.writing());
        w.write("typed ");
        w.until("the work to end", |w| w.h.state().idle());
        w.steps(20);
        let typed = w.h.query_all_by(|n| n.value().is_some_and(|v| v.contains("typed "))).next().is_some();
        assert!(typed && w.writing(), "what was typed is gone: {}", w.tree());
        assert!(!w.sees_part("did not work"), "it has come in between");
        w.key(NONE, Key::Escape);
        w.until("the report", |w| w.sees_part("did not work"));
        mode(&secret, 0o600);
        return;
    }
    panic!("could not be tried: the work was always done too soon");
}

/// F28: a key that is held down does a thing once.
#[test]
fn f28_holding_undo_or_enter_counts_once() {
    let _one = TRASH.lock().unwrap_or_else(|e| e.into_inner());
    let t = setup();
    let d = t.path();
    for n in ["a", "b", "c"] {
        put(&d.join(n), n);
    }
    put(&d.join("folder/inner/last/deep"), "1");
    put(&d.join("folder/one deep"), "1");
    put(&d.join("folder/inner/two deep"), "1");
    let mut w = Win::open(Some(d));
    for n in ["a", "b", "c"] {
        w.click(n);
        w.key(NONE, Key::Delete);
        // Also from the list, or the next one moves while it is clicked.
        w.until("it to be gone", |w| !d.join(n).exists() && !w.sees(n));
        w.idle();
    }
    for _ in 0..10 {
        w.h.key_down_modifiers(CTRL, Key::Z);
        w.steps(2);
        w.idle();
    }
    w.h.key_up_modifiers(CTRL, Key::Z);
    w.steps(3);
    w.idle();
    assert_eq!(names(d), ["c", "folder"], "one step back, not three");
    // Pressed again, it is another one.
    w.key(CTRL, Key::Z);
    w.until("the next one", |w| d.join("b").exists() && w.sees("b"));
    w.idle();
    assert_eq!(names(d), ["b", "c", "folder"]);
    // Opening a folder in which there is another one.
    w.click("folder");
    w.hold(Key::Enter);
    w.steps(20);
    w.until("the inside of it", |w| w.sees("one deep"));
    // Now held down on something that is selected in there.
    w.click("inner");
    w.hold(Key::Enter);
    w.until("the inside of that", |w| w.sees("two deep"));
    w.steps(20);
    assert!(w.sees("two deep") && !w.sees("deep"), "went on into the next one");
}

/// F38: the name can be typed even if the list with the new folder comes late.
#[test]
fn f38_a_new_folder_in_a_long_list() {
    let t = setup();
    let d = t.path();
    // Enough that reading it takes longer than a frame or two.
    for i in 0..30_000 {
        fs::File::create(d.join(format!("{i}"))).unwrap();
    }
    let mut w = Win::open(Some(d));
    w.until("the list", |w| w.sees("0"));
    w.key(CTRL | Modifiers::SHIFT, Key::N);
    w.until("the name to be typed", |w| w.writing());
    w.write("Letters");
    w.key(NONE, Key::Enter);
    w.until("its name", |_| d.join("Letters").is_dir());
    assert!(!d.join("New folder").exists());
}

/// The lines of text that can be seen right now.
fn painted(w: &Win) -> Vec<String> {
    fn go(s: &Shape, clip: Rect, out: &mut Vec<String>) {
        match s {
            Shape::Vec(v) => v.iter().for_each(|s| go(s, clip, out)),
            Shape::Text(t) => {
                for r in &t.galley.rows {
                    if clip.contains(t.pos + r.rect().center().to_vec2()) {
                        out.push(r.text());
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for s in &w.h.output().shapes {
        go(&s.shape, s.clip_rect, &mut out);
    }
    out
}

/// F41: the next document begins at its top.
#[test]
fn f41_quick_look_starts_at_the_top() {
    let t = setup();
    let d = t.path();
    for n in ["a", "b", "c"] {
        let lines: String = (1..=2000).map(|i| format!("{n} line {i} of it\n")).collect();
        put(&d.join(format!("{n}.txt")), &lines);
        let mut z = zip::ZipWriter::new(fs::File::create(d.join(format!("{n}.zip"))).unwrap());
        for i in 1..=500 {
            z.start_file(format!("{n} line {i} of it"), zip::write::SimpleFileOptions::default()).unwrap();
        }
        z.finish().unwrap();
    }
    for sort in ["txt", "zip"] {
        let mut w = Win::open(Some(d));
        w.click(&format!("a.{sort}"));
        w.write(" ");
        let first = |w: &Win, n: &str| painted(w).iter().any(|l| l.trim() == format!("{n} line 1 of it"));
        w.until("the start of the first", |w| first(w, "a"));
        for (now, next) in [("a", "b"), ("b", "c")] {
            w.key(NONE, Key::End);
            w.until("the end of it", |w| {
                !first(w, now) && painted(w).iter().any(|l| l.contains(&format!("{now} line ")))
            });
            // Past the others of the same name.
            while !painted(&w).iter().any(|l| l.contains(&format!("{next} line "))) {
                w.key(NONE, Key::ArrowDown);
                w.steps(20);
                std::thread::sleep(std::time::Duration::from_millis(30));
                w.steps(5);
            }
            assert!(first(&w, next), "{sort}: {next} does not begin at its top: {:?}", painted(&w));
        }
    }
}

/// The same while the name is changed in the list, which is not a dialog. What
/// was typed so far must not become the name.
#[test]
fn a_report_waits_until_a_name_in_the_list_is_finished() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let mode = |p: &Path, m| fs::set_permissions(p, std::os::unix::fs::PermissionsExt::from_mode(m)).unwrap();
    for n in [2_000, 10_000, 50_000] {
        let t = setup();
        let d = t.path();
        for i in 0..n {
            put(&d.join(format!("big/{}/{i}", i % 100)), "x");
        }
        let secret = put(&d.join("big/secret"), "1");
        mode(&secret, 0o000);
        put(&d.join("a.txt"), "a");
        let mut w = Win::open(Some(d));
        w.click("a.txt");
        w.until("the other one", |w| w.sees("big"));
        w.click("big");
        w.event(Event::Copy);
        w.paste();
        w.click("a.txt");
        w.key(NONE, Key::F2);
        if w.h.state().idle() {
            continue;
        }
        w.until("the field", |w| w.writing());
        w.write("half");
        w.until("the work to end", |w| w.h.state().idle());
        w.steps(20);
        assert!(w.writing() && d.join("a.txt").exists(), "it was taken away: {}", w.tree());
        assert!(!w.sees_part("did not work"), "it has come in between");
        w.write(" done");
        w.key(NONE, Key::Enter);
        w.until("the whole name", |_| d.join("half done.txt").exists());
        w.until("the report", |w| w.sees_part("did not work"));
        mode(&secret, 0o600);
        return;
    }
    panic!("could not be tried: the work was always done too soon");
}

/// What was copied is shown in the list, but not while a name is typed there.
#[test]
fn a_name_in_a_long_list_can_be_typed_while_the_list_changes() {
    let t = setup();
    let d = t.path();
    for i in 0..300 {
        put(&d.join(format!("file {i:03}")), "x");
    }
    let mut w = Win::open(Some(d));
    w.click("file 001");
    w.key(NONE, Key::F2);
    w.until("the field", |w| w.writing());
    w.write("half");
    // So many come before it that it is not in sight any more.
    for i in 0..200 {
        put(&d.join(format!("before {i:03}")), "x");
    }
    let more = |w: &Win| w.h.state().shown() == 500;
    w.until("the new ones to be there", more);
    w.steps(20);
    assert!(w.writing() && d.join("file 001").exists(), "it was taken away: {}", w.tree());
    w.write(" done");
    w.key(NONE, Key::Enter);
    w.until("the whole name", |_| d.join("half done").exists());
}

/// Whoever scrolls away from the field can still finish or drop the name.
#[test]
fn a_name_out_of_sight_can_be_finished() {
    let t = setup();
    let d = t.path();
    for i in 0..300 {
        put(&d.join(format!("file {i:03}")), "x");
    }
    let mut w = Win::open(Some(d));
    for (key, there) in [(Key::Escape, "file 001"), (Key::Enter, "half")] {
        w.click("file 001");
        w.key(NONE, Key::F2);
        w.until("the field", |w| w.writing());
        w.write("half");
        w.event(Event::PointerMoved(egui::pos2(700.0, 500.0)));
        let down = Event::MouseWheel {
            source: egui::MouseWheelSource::Wheel,
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -4000.0),
            phase: egui::TouchPhase::Move,
            modifiers: NONE,
        };
        w.event(down);
        w.until("it to be out of sight", |w| !w.sees("file 002"));
        assert!(d.join("file 001").exists(), "nothing was finished yet");
        w.key(NONE, key);
        w.until("the end of it", |_| d.join(there).exists());
        w.steps(10);
        assert_eq!(names(d).len(), 300);
        assert!(!w.writing());
        if key == Key::Escape {
            // The wheel may still be rolling.
            for _ in 0..100 {
                w.key(NONE, Key::Home);
                w.steps(5);
            }
            assert!(w.sees("file 002"), "{}", w.tree());
        }
    }
}

/// The Enter that ends one thing must not answer the next one, unread.
#[test]
fn a_question_is_not_answered_by_the_enter_before_it() {
    // The question must come while the name is typed. If this computer is too
    // fast for that, there is more to do before it the next time.
    for n in [2_000, 10_000, 50_000] {
        let t = setup();
        let d = t.path();
        for i in 0..n {
            put(&d.join(format!("from/big/{}/{i}", i % 100)), "x");
        }
        put(&d.join("from/z.txt"), "new");
        put(&d.join("to/z.txt"), "old");
        put(&d.join("to/a.txt"), "a");
        let mut w = Win::open(Some(&d.join("from")));
        w.until("the list", |w| w.sees("z.txt"));
        w.key(CTRL, Key::A);
        w.event(Event::Copy);
        w.visit(&d.join("to"));
        w.click("a.txt");
        w.paste();
        w.key(NONE, Key::F2);
        if !w.writing() {
            w.h.state_mut().stop_work();
            continue;
        }
        w.write("b");
        w.until("the files before it", |_| d.join("to/big").is_dir());
        std::thread::sleep(std::time::Duration::from_millis(500 + n / 20));
        w.steps(10);
        assert!(w.writing() && !w.sees("Replace"), "{}", w.tree());
        w.key(NONE, Key::Enter);
        w.until("the question", |w| w.sees("Replace"));
        w.steps(10);
        assert!(w.sees("Replace") && text(d.join("to/z.txt")) == "old");
        assert_eq!(text(d.join("to/b.txt")), "a");
        w.key(NONE, Key::Escape);
        w.idle();
        return;
    }
    panic!("could not be tried: the question always came too soon");
}
