//! The whole window without a screen: the app runs its real frames, and keys
//! and clicks go in the way they do from a user. What it shows is read from the
//! names it gives to screen readers, so these tests check those as well.
//!
//! Everything happens in temporary folders. No other program can be started:
//! `PATH` is empty and there is no display.

mod common;
#[path = "common/win.rs"]
mod win;

use eframe::egui::{self, Event, Key, Modifiers, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use platter::core::config::{Config, View};
use platter::core::views::{FolderView, Views};

use common::*;
use win::{CTRL, NONE, Win};

/// The files of a folder in the list, by name.
fn shows(w: &Win, names: &[&str]) -> bool {
    names.iter().all(|n| w.sees(n))
}

/// Go to a text field, counted from the last one.
fn focus_field(w: &Win, k: usize) {
    use egui::accesskit::Role;
    let v: Vec<_> = w.h.query_all_by(|n| matches!(n.role(), Role::TextInput | Role::PasswordInput)).collect();
    v[v.len() - k].focus();
}

// ------------------------------------------------------- creating, renaming

#[test]
fn makes_and_names_a_folder() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "a");
    let mut w = Win::open(Some(d));
    w.until("the list", |w| w.sees("a.txt"));
    w.key(CTRL | Modifiers::SHIFT, Key::N);
    w.until("a new folder", |_| names(d).len() == 2);
    w.until("the name to be typed", |w| w.writing());
    w.write("Letters");
    w.key(NONE, Key::Enter);
    w.until("its name", |w| w.sees("Letters"));
    assert_eq!(names(d), ["Letters", "a.txt"]);
    w.key(CTRL, Key::Z);
    w.until("the old name again", |_| !d.join("Letters").exists());
    assert_eq!(names(d).len(), 2);
}

#[test]
fn a_bad_name_is_refused_with_a_reason() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "a");
    put(&d.join("b.txt"), "b");
    let mut w = Win::open(Some(d));
    w.until("the list", |w| w.sees("a.txt"));
    w.click("a.txt");
    for bad in ["b", "", "..", "x/y"] {
        w.key(NONE, Key::F2);
        w.until("the name to be typed", |w| w.writing());
        w.key(CTRL, Key::A);
        w.key(NONE, Key::Backspace);
        if !bad.is_empty() {
            w.write(if bad == "b" { "b.txt" } else { bad });
        }
        w.key(NONE, Key::Enter);
        w.steps(20);
        w.key(NONE, Key::Escape);
        w.key(NONE, Key::Escape);
        assert_eq!(names(d), ["a.txt", "b.txt"], "after {bad:?}");
        assert_eq!((text(d.join("a.txt")), text(d.join("b.txt"))), ("a".into(), "b".into()));
        w.click("a.txt");
    }
}

#[test]
fn typing_a_name_does_not_run_shortcuts() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "a");
    put(&d.join("b.txt"), "b");
    let mut w = Win::open(Some(d));
    w.until("the list", |w| w.sees("a.txt"));
    w.click("a.txt");
    w.key(NONE, Key::F2);
    w.until("the name to be typed", |w| w.writing());
    w.key(NONE, Key::Delete);
    w.key(Modifiers::SHIFT, Key::Delete);
    w.key(CTRL, Key::A);
    w.event(Event::Cut);
    w.key(NONE, Key::Backspace);
    // Escape leaves the name as it was, whatever has been typed.
    w.write("z.txt");
    w.key(NONE, Key::Escape);
    w.steps(30);
    assert_eq!(names(d), ["a.txt", "b.txt"]);
    // The same in the field that narrows the list down.
    w.write("b");
    w.until("only what fits", |w| !w.sees("a.txt") && w.sees("b.txt"));
    w.key(NONE, Key::Delete);
    w.key(CTRL, Key::A);
    w.key(NONE, Key::Delete);
    w.steps(30);
    assert_eq!(names(d), ["a.txt", "b.txt"]);
}

// ----------------------------------------------------------- copy and move

#[test]
fn copies_cuts_and_pastes() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "a");
    std::fs::create_dir(d.join("to")).unwrap();
    let mut w = Win::open(Some(d));
    w.until("the list", |w| shows(w, &["a.txt", "to"]));
    w.click("a.txt");
    w.event(Event::Copy);
    w.paste();
    w.until("a second one", |_| names(d).len() == 3);
    w.idle();
    let second = names(d).into_iter().find(|n| n != "a.txt" && n != "to").unwrap();
    assert_eq!(text(d.join(&second)), "a");
    w.until("it in the list", |w| w.sees(&second));
    w.click(&second);
    w.event(Event::Cut);
    w.visit(&d.join("to"));
    w.paste();
    w.until("it to have moved", |_| names(&d.join("to")) == [second.clone()] && names(d).len() == 2);
    // Pasting again has nothing to move any more, and says so.
    w.paste();
    w.steps(30);
    assert_eq!(names(&d.join("to")), std::slice::from_ref(&second));
    w.key(CTRL, Key::Z);
    w.until("it back", |_| d.join(&second).exists() && names(&d.join("to")).is_empty());
}

#[test]
fn a_name_that_is_taken_is_asked_about() {
    let t = setup();
    let d = t.path();
    put(&d.join("from/a.txt"), "new");
    put(&d.join("to/a.txt"), "old");
    let mut w = Win::open(Some(&d.join("from")));
    let to = d.join("to");
    w.until("the list", |w| w.sees("a.txt"));
    w.click("a.txt");
    w.event(Event::Copy);
    w.visit(&to);
    w.until("the other list", |w| w.sees("a.txt"));
    // Skipping, stopping and Escape change nothing.
    for answer in ["Stop", ""] {
        w.paste();
        w.until("the question", |w| w.sees("Replace"));
        if answer.is_empty() {
            w.key(NONE, Key::Escape)
        } else {
            w.click(answer)
        }
        w.until("no question", |w| !w.sees("Replace"));
        w.idle();
        assert_eq!((names(&to), text(to.join("a.txt"))), (vec!["a.txt".to_string()], "old".into()), "{answer:?}");
    }
    w.paste();
    w.click("Keep both");
    w.until("both", |_| names(&to).len() == 2);
    assert_eq!(text(to.join("a.txt")), "old");
    w.idle();
    w.paste();
    w.click("Replace");
    w.until("the new one", |_| std::fs::read_to_string(to.join("a.txt")).is_ok_and(|s| s == "new"));
    w.idle();
    w.key(CTRL, Key::Z);
    w.until("the old one back", |_| std::fs::read_to_string(to.join("a.txt")).is_ok_and(|s| s == "old"));
    assert_eq!(text(d.join("from/a.txt")), "new");
}

#[test]
fn a_folder_cannot_go_into_itself() {
    let t = setup();
    let d = t.path();
    put(&d.join("x/in/a.txt"), "a");
    let mut w = Win::open(Some(d));
    w.until("the list", |w| w.sees("x"));
    for e in [Event::Copy, Event::Cut] {
        w.visit(d);
        w.click("x");
        w.event(e);
        w.visit(&d.join("x/in"));
        w.paste();
        w.until("an answer", |w| w.sees_part("into itself") || w.sees_part("inside itself"));
        w.key(NONE, Key::Escape);
        w.idle();
        assert_eq!(names(&d.join("x/in")), ["a.txt"]);
        assert_eq!(names(d), ["x"]);
    }
}

#[test]
fn pasting_again_and_again_keeps_every_copy() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "a");
    let mut w = Win::open(Some(d));
    w.until("the list", |w| w.sees("a.txt"));
    w.click("a.txt");
    w.event(Event::Copy);
    for _ in 0..15 {
        w.paste();
    }
    w.until("16 files", |_| names(d).iter().filter(|n| !n.starts_with('.')).count() == 16);
    w.idle();
    assert!(names(d).iter().all(|n| text(d.join(n)) == "a"));
}

#[test]
fn copies_to_a_chosen_folder_and_by_dragging() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "a");
    put(&d.join("b.txt"), "b");
    std::fs::create_dir_all(d.join("to/deeper")).unwrap();
    let mut w = Win::open(Some(d));
    w.click("a.txt");
    w.menu_of("a.txt", "Copy or move");
    w.choose("Copy to…");
    w.until("the window", |w| w.sees("Copy here"));
    w.key(CTRL, Key::A);
    w.write(d.join("to/deeper").to_str().unwrap());
    w.steps(20);
    w.click("Copy here");
    w.until("the copy", |_| d.join("to/deeper/a.txt").exists());
    w.idle();
    // A folder that is not there is said, and nothing goes anywhere else.
    w.menu_of("a.txt", "Copy or move");
    w.choose("Move to…");
    w.until("the window", |w| w.sees("Move here"));
    for bad in ["/no/such/folder", "relative"] {
        w.key(CTRL, Key::A);
        w.write(bad);
        w.steps(2);
        w.click("Move here");
        w.until("what is wrong", |w| w.sees_part("cannot be opened"));
        assert_eq!(names(d), ["a.txt", "b.txt", "to"]);
        // The click took the focus from the field.
        w.key(NONE, Key::Tab);
        focus_field(&w, 1);
        w.steps(2);
    }
    w.key(NONE, Key::Escape);
    // Escape leaves everything where it is.
    w.menu_of("a.txt", "Copy or move");
    w.choose("Move to…");
    w.until("the window", |w| w.sees("Move here"));
    w.key(NONE, Key::Escape);
    w.until("no window", |w| !w.sees("Move here"));
    assert!(d.join("a.txt").exists());
    w.drag("b.txt", "to");
    w.until("it to have moved", |_| d.join("to/b.txt").exists() && !d.join("b.txt").exists());
    w.idle();
    // Onto itself: nothing happens.
    w.drag("to", "to");
    w.steps(20);
    w.idle();
    assert_eq!(names(d), ["a.txt", "to"]);
}

#[test]
fn duplicates_links_and_bookmarks() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "a");
    std::fs::create_dir(d.join("f")).unwrap();
    let mut w = Win::open(Some(d));
    w.click("a.txt");
    w.menu_of("a.txt", "Copy or move");
    w.choose("Duplicate");
    w.until("a second one", |_| names(d).len() == 3);
    w.idle();
    w.menu_of("a.txt", "Copy or move");
    w.choose("Make a link");
    w.until("a link", |_| names(d).iter().any(|n| d.join(n).is_symlink()));
    w.idle();
    w.click("f");
    w.menu_of("f", "Pin to sidebar");
    w.menu_of("f", "Bookmark this folder");
    w.until("both in the sidebar", |w| w.h.query_all_by_label("f").count() == 3);
    w.click("f");
    w.steps(10);
    w.visit(d);
}

/// The window that names many files at once.
#[test]
fn renames_many_at_once() {
    let t = setup();
    let d = t.path();
    for n in ["photo 1.jpg", "photo 2.jpg", "photo 10.jpg"] {
        put(&d.join(n), n);
    }
    let mut w = Win::open(Some(d));
    w.until("the list", |w| w.sees("photo 1.jpg"));
    w.key(CTRL, Key::A);
    w.key(NONE, Key::F2);
    w.until("the window", |w| w.sees("Rename 3 items"));
    w.write("photo");
    w.key(NONE, Key::Tab);
    w.write("trip");
    w.steps(2);
    assert!(w.sees("photo 10.jpg becomes trip 10.jpg"), "{}", w.tree());
    w.click_top("Rename");
    w.until("new names", |_| names(d) == ["trip 1.jpg", "trip 10.jpg", "trip 2.jpg"]);
    assert_eq!(text(d.join("trip 10.jpg")), "photo 10.jpg");
    w.idle();
    w.key(CTRL, Key::Z);
    w.until("the old names", |w| w.sees("photo 1.jpg") && w.sees("photo 2.jpg") && w.sees("photo 10.jpg"));
    w.idle();
    // The same name for all is refused; numbers are the way.
    w.key(CTRL, Key::A);
    w.key(NONE, Key::F2);
    w.click("Number them");
    w.write("one");
    w.steps(3);
    w.click_top("Rename");
    w.until("numbers", |_| names(d).iter().all(|n| n.starts_with("one ")));
    assert_eq!(names(d).len(), 3);
}

/// What does not work is said, and can be tried again.
#[test]
fn a_locked_folder_is_reported_and_tried_again() {
    use std::os::unix::fs::PermissionsExt;
    let t = setup();
    let d = t.path();
    if rustix::process::geteuid().is_root() {
        eprintln!("skipped: nothing is locked for root");
        return;
    }
    put(&d.join("a.txt"), "a");
    let to = d.join("locked");
    std::fs::create_dir(&to).unwrap();
    let rights = |m| std::fs::set_permissions(&to, std::fs::Permissions::from_mode(m)).unwrap();
    rights(0o555);
    let mut w = Win::open(Some(d));
    w.click("a.txt");
    w.event(Event::Copy);
    w.visit(&to);
    w.paste();
    w.until("the report", |w| w.sees("Try again"));
    assert!(w.sees_part("permission"), "{}", w.tree());
    w.click("Copy details");
    assert!(w.clip.contains("permission"));
    rights(0o755);
    w.click("Try again");
    w.until("the copy", |_| to.join("a.txt").exists());
}

// ------------------------------------------------------- Trash and deleting

#[test]
fn trash_undo_and_deleting_for_good() {
    let t = setup();
    let d = t.path();
    for n in ["a.txt", "b.txt", "c.txt"] {
        put(&d.join(n), n);
    }
    let mut w = Win::open(Some(d));
    w.until("the list", |w| shows(w, &["a.txt", "b.txt", "c.txt"]));
    w.click("a.txt");
    // Held down, the key repeats. That must not take the neighbours as well.
    w.hold(Key::Delete);
    w.until("it to be gone", |_| !d.join("a.txt").exists());
    w.idle();
    assert_eq!(names(d), ["b.txt", "c.txt"]);
    w.key(CTRL, Key::Z);
    w.until("it back", |_| d.join("a.txt").exists());
    w.idle();
    // For good: only after a yes.
    w.click("b.txt");
    w.key(Modifiers::SHIFT, Key::Delete);
    w.until("the question", |w| w.sees_part("for good?"));
    w.key(NONE, Key::Escape);
    w.steps(20);
    assert_eq!(names(d).len(), 3);
    w.key(Modifiers::SHIFT, Key::Delete);
    w.click("Cancel");
    w.steps(20);
    assert_eq!(names(d).len(), 3);
    w.key(Modifiers::SHIFT, Key::Delete);
    w.click("Delete");
    w.until("it to be gone", |_| !d.join("b.txt").exists());
    assert_eq!(names(d), ["a.txt", "c.txt"]);
    // Enter says yes as well.
    put(&d.join("b.txt"), "b");
    w.until("the new one", |w| w.sees("b.txt"));
    w.click("b.txt");
    w.key(Modifiers::SHIFT, Key::Delete);
    w.until("the question", |w| w.sees_part("for good?"));
    w.key(NONE, Key::Enter);
    w.until("it to be gone", |_| !d.join("b.txt").exists());
    assert_eq!(names(d), ["a.txt", "c.txt"]);
    // Nothing selected: nothing to delete.
    w.key(NONE, Key::Escape);
    w.key(NONE, Key::Delete);
    w.key(Modifiers::SHIFT, Key::Delete);
    w.steps(20);
    assert_eq!(names(d), ["a.txt", "c.txt"]);
}

/// Enter is the usual answer of a question, but not while Tab has led to another.
#[test]
fn enter_on_cancel_does_not_delete() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "a");
    let mut w = Win::open(Some(d));
    w.click("a.txt");
    w.key(Modifiers::SHIFT, Key::Delete);
    w.until("the question", |w| w.sees_part("for good?"));
    for _ in 0..5 {
        if !w.focused("Cancel") {
            w.key(NONE, Key::Tab);
        }
    }
    assert!(w.focused("Cancel"), "{}", w.tree());
    w.key(NONE, Key::Enter);
    w.until("no question", |w| !w.sees_part("for good?"));
    w.steps(20);
    w.idle();
    assert_eq!(names(d), ["a.txt"]);
    // In the settings it is for the part that has the focus, and they stay open.
    w.key(CTRL, Key::Comma);
    w.until("the settings", |w| w.sees("Done"));
    w.h.query_all_by_label("More").last().unwrap().focus();
    w.steps(2);
    w.key(NONE, Key::Enter);
    w.until("the other part", |w| w.sees("Types of new files"));
    assert!(w.sees("Done"));
}

// ----------------------------------------------------------------- archives

#[test]
fn compresses_and_extracts() {
    let t = setup();
    let d = t.path();
    put(&d.join("docs/a.txt"), "a");
    put(&d.join("docs/b/ü.txt"), "b");
    let mut w = Win::open(Some(d));
    w.until("the list", |w| w.sees("docs"));
    w.click("docs");
    w.menu("Compress…");
    w.click("Compress");
    w.until("the archive", |w| w.sees("docs.zip"));
    w.idle();
    w.click("docs");
    w.key(NONE, Key::Delete);
    w.until("the folder to be gone", |_| !d.join("docs").exists());
    w.idle();
    w.click("docs.zip");
    w.menu("Extract here");
    w.until("the folder again", |_| d.join("docs/b/ü.txt").exists());
    w.idle();
    assert_eq!((text(d.join("docs/a.txt")), text(d.join("docs/b/ü.txt"))), ("a".into(), "b".into()));
}

#[test]
fn archives_with_a_password() {
    let t = setup();
    let d = t.path();
    put(&d.join("docs/a.txt"), "secret text");
    let mut w = Win::open(Some(d));
    w.click("docs");
    w.menu_of("docs", "Compress…");
    w.until("the window", |w| w.sees("Cancel"));
    // The last field is the one for the password.
    focus_field(&w, 1);
    w.steps(2);
    w.write("open sesame");
    w.click("Compress");
    w.until("the archive", |_| d.join("docs.zip").exists());
    w.idle();
    assert!(!std::fs::read(d.join("docs.zip")).unwrap().windows(11).any(|b| b == b"secret text"));
    std::fs::remove_dir_all(d.join("docs")).unwrap();
    w.until("it to be gone", |w| !w.sees("docs"));
    w.click("docs.zip");
    w.menu_of("docs.zip", "Extract here");
    w.until("the question", |w| w.sees("Extract"));
    w.write("wrong");
    w.key(NONE, Key::Enter);
    w.until("another try", |w| w.sees_part("does not fit"));
    w.write("open sesame");
    w.key(NONE, Key::Enter);
    w.until("the folder", |_| d.join("docs/a.txt").exists());
    assert_eq!(text(d.join("docs/a.txt")), "secret text");
    // Escape gives up and leaves nothing behind.
    w.idle();
    std::fs::remove_dir_all(d.join("docs")).unwrap();
    w.until("it to be gone", |w| !w.sees("docs"));
    w.click("docs.zip");
    w.menu_of("docs.zip", "Extract here");
    w.until("the question", |w| w.sees("Extract"));
    w.key(NONE, Key::Escape);
    w.idle();
    assert_eq!(names(d), ["docs.zip"]);
}

#[test]
fn takes_single_files_out_of_an_archive() {
    let t = setup();
    let d = t.path();
    for (f, s) in [("docs/a.txt", "a"), ("docs/b.txt", "b"), ("docs/c.txt", "c"), ("docs/sub/d.txt", "d")] {
        put(&d.join(f), s);
    }
    let mut w = Win::open(Some(d));
    w.click("docs");
    w.menu("Compress…");
    w.click("Compress");
    w.until("the archive", |w| w.sees("docs.zip"));
    w.idle();
    std::fs::remove_dir_all(d.join("docs")).unwrap();
    w.until("it to be gone", |w| !w.sees("docs"));
    let look = |w: &mut Win| {
        w.click("docs.zip");
        w.write(" ");
        w.until("what is in it", |w| w.sees("docs/sub/d.txt"));
    };

    look(&mut w);
    // Nothing is chosen, so there is nothing to do.
    assert!(w.sees_part("Click what you want"));
    w.click("Extract here");
    assert!(w.sees("docs/a.txt"), "still open");
    w.click("docs/b.txt");
    w.until("how much that is", |w| w.sees_part("1 file chosen"));
    w.click("Extract here");
    w.until("the file", |_| d.join("b.txt").exists());
    w.idle();
    assert_eq!((names(d), text(d.join("b.txt"))), (vec!["b.txt".into(), "docs.zip".into()], "b".into()));
    assert!(!w.sees("docs/a.txt"), "closed again");

    // With Ctrl one more, and one less.
    look(&mut w);
    w.click("docs/c.txt");
    for n in ["docs/sub", "docs/a.txt", "docs/c.txt"] {
        w.h.query_all_by_label(n).next().unwrap().click_modifiers(CTRL);
        w.steps(3);
    }
    w.click("Extract here");
    w.until("both", |_| d.join("a.txt").exists() && d.join("sub/d.txt").exists());
    w.idle();
    assert_eq!(names(d), ["a.txt", "b.txt", "docs.zip", "sub"]);

    // Everything, to a folder that is chosen first. A name that is taken there
    // is asked about.
    std::fs::create_dir(d.join("goal")).unwrap();
    w.until("the goal", |w| w.sees("goal"));
    look(&mut w);
    w.key(CTRL, Key::A);
    w.click("Extract to…");
    w.until("the folders", |w| w.sees("Cancel"));
    w.key(CTRL, Key::A);
    w.write(d.join("goal").to_str().unwrap());
    w.key(NONE, Key::Enter);
    w.key(CTRL, Key::Enter);
    w.until("all of it", |_| d.join("goal/docs/sub/d.txt").exists());
    w.idle();
    assert_eq!((names(&d.join("goal")), names(&d.join("goal/docs")).len()), (vec!["docs".into()], 4));

    // Undone like everything else.
    w.key(CTRL, Key::Z);
    w.until("it to be taken back", |_| !d.join("goal/docs").exists());
    assert!(d.join("docs.zip").exists());
}

/// The new files are selected when a job has ended, but not if something else has
/// been chosen since it began. The next key would be for the wrong file.
#[test]
fn what_was_chosen_meanwhile_stays_chosen() {
    let t = setup();
    let d = t.path();
    put(&d.join("large.bin"), &"x".repeat(60 << 20));
    put(&d.join("other.txt"), "o");
    let chosen = |w: &mut Win, name: &str| {
        w.write(" ");
        w.until(name, |w| w.sees_part(&format!("{name}, ")));
        w.key(NONE, Key::Escape);
        w.until("the end of the look", |w| !w.sees("Close  (Space)"));
    };
    let mut w = Win::open(Some(d));
    w.click("large.bin");
    w.event(Event::Copy);
    w.paste();
    w.click("other.txt");
    w.until("the copy", |w| w.sees("large_2.bin"));
    w.idle();
    w.steps(5);
    chosen(&mut w, "other.txt");
    // Without a click in between, it is the copy.
    w.click("other.txt");
    w.event(Event::Copy);
    w.paste();
    w.until("the other copy", |w| w.sees("other_2.txt"));
    w.idle();
    w.steps(5);
    chosen(&mut w, "other_2.txt");
    // A click on another file ends the typing of a name, and is about that file.
    w.click("other.txt");
    w.key(NONE, Key::F2);
    w.write("new");
    w.click("other_2.txt");
    w.until("the new name", |w| w.sees("new.txt"));
    w.steps(5);
    chosen(&mut w, "other_2.txt");
}

/// A row was known by its number in the folder. If the folder was read again just
/// when somebody clicked, the click was for the file that had the number by then.
#[test]
fn a_row_belongs_to_its_file_and_not_to_a_number() {
    let t = setup();
    let d = t.path();
    for i in 0..8 {
        put(&d.join(format!("m{i}.txt")), "m");
    }
    let mut w = Win::open(Some(d));
    w.until("the list", |w| w.sees("m7.txt"));
    for (n, view) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5].into_iter().enumerate() {
        w.key(CTRL, view);
        w.steps(5);
        let rows = |w: &Win| -> Vec<_> {
            let row = |i| w.h.query_all_by_label(&format!("m{i}.txt")).next().unwrap().accesskit_node().id();
            (0..8).map(row).collect()
        };
        let before = rows(&w);
        for i in 0..12 {
            put(&d.join(format!("a{n}{i}.txt")), "a");
        }
        w.until("the new files", |w| (0..12).all(|i| w.sees(&format!("a{n}{i}.txt"))));
        w.steps(3);
        assert_eq!(rows(&w), before, "view {}", n + 1);
        for i in 0..12 {
            std::fs::remove_file(d.join(format!("a{n}{i}.txt"))).unwrap();
        }
        w.until("them to be gone", |w| (0..12).all(|i| !w.sees(&format!("a{n}{i}.txt"))));
    }
    // The same in the sidebar: folding something away moves all that is below it.
    let below = |w: &Win| w.h.query_all_by_label_contains("STICK, ").next().unwrap().accesskit_node().id();
    let before = below(&w);
    w.click("Places, shown");
    w.until("fewer places", |w| !w.sees("Trash"));
    assert_eq!(below(&w), before);
}

#[test]
fn a_damaged_archive_is_reported() {
    let t = setup();
    let d = t.path();
    put(&d.join("bad.zip"), "PK\u{3}\u{4} this is no archive");
    let mut w = Win::open(Some(d));
    w.click("bad.zip");
    w.menu("Extract here");
    w.until("a report", |w| w.sees("OK") || w.sees("Close this message"));
    assert_eq!(names(d), ["bad.zip"]);
}

// ------------------------------------------------------------- places, views

#[test]
fn every_view_and_window_opens() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "a\nb\nc");
    put(&d.join("b/c.txt"), "c");
    put(&d.join(".hidden"), "h");
    image::RgbImage::from_pixel(40, 30, image::Rgb([200, 30, 30])).save(d.join("p.png")).unwrap();
    let mut w = Win::open(Some(d));
    w.until("the list", |w| shows(w, &["a.txt", "b", "p.png"]));
    for k in [Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num1] {
        w.key(CTRL, k);
        w.until("the files in this view", |w| shows(w, &["a.txt", "b", "p.png"]));
        for (m, k) in [(NONE, Key::ArrowDown), (NONE, Key::End), (NONE, Key::Home), (NONE, Key::ArrowRight)] {
            w.key(m, k);
        }
        w.visit(d);
    }
    w.key(CTRL, Key::H);
    w.until("the hidden file", |w| w.sees(".hidden"));
    w.key(CTRL, Key::H);
    // Quick look at each.
    w.click("a.txt");
    w.write(" ");
    for _ in 0..4 {
        w.steps(10);
        w.key(NONE, Key::ArrowDown);
    }
    w.key(NONE, Key::Escape);
    // The windows.
    w.key(NONE, Key::F1);
    w.until("the shortcuts", |w| w.sees("Keyboard shortcuts"));
    w.click("Close");
    w.click("p.png");
    w.key(Modifiers::ALT, Key::Enter);
    w.until("the properties", |w| w.sees("Done"));
    w.click("Done");
    w.key(CTRL, Key::Comma);
    for part in ["Files", "More", "Appearance"] {
        w.click_top(part);
        w.steps(5);
    }
    w.click("Done");
    w.key(CTRL, Key::I);
    w.steps(10);
    w.key(NONE, Key::F3);
    w.steps(10);
    w.key(NONE, Key::F6);
    w.key(NONE, Key::F3);
    // Where the space goes, the overview and the Trash.
    w.key(CTRL, Key::U);
    w.steps(30);
    w.click("Overview");
    w.steps(10);
    w.click("Trash");
    w.steps(10);
    w.key(NONE, Key::F9);
    w.key(NONE, Key::F9);
    w.key(CTRL, Key::T);
    w.key(CTRL, Key::W);
    w.steps(5);
}

/// A quick look at one file of each kind, also with no helper program there.
#[test]
fn quick_look_at_every_kind() {
    use std::io::Write;
    let t = setup();
    let d = t.path();
    image::RgbImage::from_pixel(300, 200, image::Rgb([200, 30, 30])).save(d.join("a.png")).unwrap();
    put(&d.join("b.txt"), &"a line of text\n".repeat(5000));
    put(&d.join("c.pdf"), "%PDF-1.4 no pages");
    put(&d.join("d.mp4"), "no film");
    put(&d.join("e.mp3"), "no sound");
    let mut z = zip::ZipWriter::new(std::fs::File::create(d.join("f.zip")).unwrap());
    z.start_file("in/x.txt", zip::write::SimpleFileOptions::default()).unwrap();
    z.write_all(b"x").unwrap();
    z.finish().unwrap();
    put(&d.join("g.docx"), "no document");
    std::fs::copy("assets/Inter-Regular.otf", d.join("h.otf")).unwrap();
    std::fs::copy("assets/platter.svg", d.join("i.svg")).unwrap();
    put(&d.join("j"), "\0\u{1}\u{2}binary");
    std::fs::create_dir(d.join("k")).unwrap();
    std::os::unix::fs::symlink("nowhere", d.join("l")).unwrap();
    put(&d.join("m.gif"), "GIF89a broken");
    let mut w = Win::open(Some(d));
    w.click("k");
    w.write(" ");
    for (m, k) in [(NONE, Key::PageDown), (NONE, Key::End), (NONE, Key::Home), (CTRL, Key::Plus), (CTRL, Key::Num0)] {
        for _ in 0..13 {
            std::thread::sleep(std::time::Duration::from_millis(if k == Key::PageDown { 40 } else { 2 }));
            w.steps(3);
            w.key(m, k);
            w.key(NONE, Key::ArrowDown);
        }
        for _ in 0..13 {
            w.key(NONE, Key::ArrowUp);
        }
    }
    w.key(NONE, Key::Escape);
    // The same beside the list.
    w.key(CTRL, Key::I);
    w.key(NONE, Key::Home);
    for _ in 0..13 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        w.steps(3);
        w.key(NONE, Key::ArrowDown);
    }
    assert_eq!(names(d).len(), 13);
}

/// What is typed must be seen: quick look would cover the path and the search.
#[test]
fn quick_look_makes_room_for_typing() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "a");
    let mut w = Win::open(Some(d));
    for k in [Key::L, Key::F] {
        w.click("a.txt");
        w.write(" ");
        w.until("quick look", |w| w.sees("Close  (Space)"));
        w.key(CTRL, k);
        w.until("a field to type in", |w| w.writing());
        assert!(!w.sees("Close  (Space)"), "{k:?}");
        w.key(NONE, Key::Escape);
        w.key(NONE, Key::Escape);
    }
}

#[test]
fn properties_change_rights() {
    use std::os::unix::fs::PermissionsExt;
    let t = setup();
    let d = t.path();
    let f = put(&d.join("a.sh"), "#!/bin/sh");
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
    let mut w = Win::open(Some(d));
    w.click("a.sh");
    w.key(Modifiers::ALT, Key::Enter);
    w.until("the window", |w| w.sees("Done"));
    for part in ["Permissions", "Open with", "Icon", "General"] {
        if w.sees(part) {
            w.click_top(part);
            w.steps(20);
        }
    }
    if w.sees("Permissions") {
        w.click_top("Permissions");
    }
    w.click_part("Everyone else");
    w.steps(5);
    w.click_top("No access");
    w.until("new rights", |_| std::fs::metadata(&f).unwrap().permissions().mode() & 0o007 == 0);
    // Only when the window has heard of it can it be undone.
    w.until("the new rights to be shown", |w| w.sees_part("(640)"));
    w.click("Done");
    w.key(CTRL, Key::Z);
    w.until("the old rights", |_| std::fs::metadata(&f).unwrap().permissions().mode() & 0o777 == 0o644);
}

#[test]
fn sorting_searching_tabs_and_sides() {
    let t = setup();
    let d = t.path();
    put(&d.join("small.txt"), "x");
    put(&d.join("large.txt"), &"x".repeat(9000));
    put(&d.join("sub/needle in here.txt"), "n");
    let mut w = Win::open(Some(d));
    let top = |w: &Win, n: &str| w.h.query_all_by_label(n).next().unwrap().rect().top();
    w.until("the list", |w| w.sees("small.txt"));
    assert!(top(&w, "large.txt") < top(&w, "small.txt"));
    w.click_part("Sort by Size");
    w.click_part("Sort by Size");
    w.steps(5);
    let one = top(&w, "large.txt") < top(&w, "small.txt");
    w.click_part("Sort by Size");
    w.steps(5);
    assert_ne!(one, top(&w, "large.txt") < top(&w, "small.txt"), "the order did not turn round");
    // Typing filters, Enter searches the folders inside.
    w.write("needle");
    w.key(NONE, Key::Enter);
    w.until("what was searched for", |w| w.sees("needle in here.txt"));
    w.click("needle in here.txt");
    w.menu_of("needle in here.txt", "Show in its folder");
    w.until("its folder", |w| w.sees("sub") && w.sees("needle in here.txt"));
    w.key(CTRL, Key::T);
    w.visit(d);
    w.key(CTRL, Key::Tab);
    w.key(NONE, Key::F3);
    w.steps(10);
    w.until("both sides", |w| w.sees("Close this side"));
    w.click("Close this side");
    w.until("one side", |w| !w.sees("Close this side"));
}

/// The view that the toolbar says is on.
fn view(w: &Win) -> &'static str {
    let on = |n: &str| {
        let is = |n: egui_kittest::Node<'_>| n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
        w.h.query_all_by_label(n).any(is)
    };
    let all = ["List  (Ctrl+1)", "Icons  (Ctrl+2)", "Columns  (Ctrl+3)", "Compact  (Ctrl+4)", "Tiles  (Ctrl+5)"];
    all.into_iter().find(|n| on(n)).unwrap().split(' ').next().unwrap()
}

#[test]
fn each_folder_keeps_its_view() {
    let t = setup();
    let d = t.path();
    for n in ["one/a.txt", "two/b.txt", "three/c.txt"] {
        put(&d.join(n), "x");
    }
    put(&d.join("one/z large.txt"), &"x".repeat(9000));
    let (one, two, three) = (d.join("one"), d.join("two"), d.join("three"));
    let top = |w: &Win, n: &str| w.h.query_all_by_label(n).next().unwrap().rect().top();

    // One of them has been changed the last time.
    let mut views = Views::default();
    views.set(&three, Some(FolderView { view: View::Tiles, ..FolderView::usual(&Config::default()) }));
    let mut w = Win::with_views(Some(&one), Config::default(), views, vec2(1100.0, 720.0));
    w.until("the list", |w| w.sees("a.txt"));
    assert_eq!(view(&w), "List");
    w.click_part("Sort by Size");
    w.until("the largest first", |w| top(w, "z large.txt") < top(w, "a.txt"));
    w.visit(&two);
    assert!(w.sees("Sort by Name, sorted upwards"), "the order of the other folder");
    w.key(CTRL, Key::Num2);
    assert_eq!(view(&w), "Icons");
    w.visit(&three);
    assert_eq!(view(&w), "Tiles");
    w.visit(&one);
    assert_eq!(view(&w), "List");
    assert!(top(&w, "z large.txt") < top(&w, "a.txt"));
    w.visit(&two);
    assert_eq!(view(&w), "Icons");

    // The size belongs to the folder too.
    let size = |w: &Win| w.h.query_all_by_label("Size of the icons").next().unwrap().accesskit_node().numeric_value();
    let before = size(&w);
    w.key(CTRL, Key::Plus);
    let larger = size(&w);
    assert!(larger > before);
    w.visit(&one);
    w.visit(&two);
    assert_eq!(size(&w), larger);

    // Columns go along, and leave alone what the folders have of their own.
    w.key(CTRL, Key::Num3);
    w.visit(&one);
    assert_eq!(view(&w), "Columns");
    w.visit(&three);
    assert_eq!(view(&w), "Columns");
    w.key(CTRL, Key::Num5);
    assert_eq!(view(&w), "Tiles");
    w.visit(&two);
    assert_eq!(view(&w), "Icons");
    assert_eq!(size(&w), larger);
}

#[test]
fn the_usual_view_can_be_changed() {
    let t = setup();
    let d = t.path();
    for n in ["one/a.txt", "two/b.txt", "three/c.txt"] {
        put(&d.join(n), "x");
    }
    let (one, two, three) = (d.join("one"), d.join("two"), d.join("three"));
    let mut w = Win::open(Some(&one));
    w.until("the list", |w| w.sees("a.txt"));
    let more = |w: &mut Win, entry: &str| {
        w.click("More");
        w.choose(entry);
    };
    w.click("More");
    w.until("the menu", |w| w.sees("Two sides") || w.entry("Two sides").is_some());
    assert!(!w.sees("Make this the usual view"), "it is the usual one already");
    w.key(NONE, Key::Escape);
    w.key(CTRL, Key::Num4);
    w.visit(&two);
    w.key(CTRL, Key::Num2);
    more(&mut w, "Make this the usual view");
    w.visit(&three);
    assert_eq!(view(&w), "Icons");
    w.visit(&one);
    assert_eq!(view(&w), "Compact");
    more(&mut w, "Back to the usual view");
    assert_eq!(view(&w), "Icons");

    // Forgotten in the settings.
    w.key(CTRL, Key::Num5);
    w.key(CTRL, Key::Comma);
    w.click_top("Files");
    w.click("Forget them");
    w.until("none any more", |w| !w.sees("Forget them"));
    assert_eq!(view(&w), "Icons");
    // And not told apart any more.
    // The switch, and not the words before it.
    w.click_top("Remember the view of each folder");
    w.click("Done");
    w.key(CTRL, Key::Num5);
    w.visit(&two);
    assert_eq!(view(&w), "Tiles");
}

/// Nothing is changed out of sight: not for the overview, nor columns for a place that
/// has no path.
#[test]
fn a_view_is_only_chosen_where_it_is_seen() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "x");
    let mut w = Win::open(Some(d));
    w.until("the list", |w| w.sees("a.txt"));
    for place in ["Overview", "Trash"] {
        w.click(place);
        w.steps(5);
        w.key(CTRL, Key::Num3);
        w.visit(d);
        assert_eq!(view(&w), "List", "{place}");
    }
}

/// Whoever turns it off for the sake of privacy wants to be rid of the old ones too.
#[test]
fn views_can_be_forgotten_when_it_is_off() {
    let t = setup();
    let mut views = Views::default();
    let usual = FolderView::usual(&Config::default());
    views.set(t.path(), Some(FolderView { view: View::Tiles, ..usual }));
    let config = Config { folder_views: false, ..Config::default() };
    let mut w = Win::with_views(Some(t.path()), config, views, vec2(1100.0, 720.0));
    w.key(CTRL, Key::Comma);
    w.click_top("Files");
    w.click("Forget them");
    w.until("none any more", |w| !w.sees("Forget them"));
}

#[test]
fn an_action_of_ones_own() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "a");
    let mut w = Win::open(Some(d));
    w.click("a.txt");
    w.menu_of("a.txt", "Add to this menu…");
    w.until("the window", |w| w.sees("Save"));
    if w.sees("Run a command") {
        w.click("Run a command");
    }
    w.steps(10);
    w.key(NONE, Key::Escape);
    w.until("no window", |w| !w.sees("Save"));
    w.key(CTRL, Key::Comma);
    w.click_top("More");
    w.steps(5);
    w.key(NONE, Key::Escape);
}

/// Not behind the settings, and not only once they are closed.
#[test]
fn what_the_settings_open_comes_to_the_front() {
    let t = setup();
    let mut w = Win::open(Some(t.path()));
    w.key(CTRL, Key::Comma);
    w.click_top("More");
    w.until("this part", |w| w.sees("Types of new files"));

    w.click("Show");
    w.until("the shortcuts", |w| w.sees("Filter this folder"));
    assert!(!w.sees("Types of new files"));
    w.key(NONE, Key::Escape);
    w.until("the settings again, where they were", |w| w.sees("Types of new files"));

    w.click("Change…");
    w.until("the actions", |w| w.sees("Right-click actions"));
    assert!(!w.sees("Types of new files"));
    w.click("Add…");
    w.until("a new one", |w| w.sees("Add to the right-click menu"));
    w.click("Cancel");
    w.until("the settings again, where they were", |w| w.sees("Types of new files"));

    // The folder is in the window itself, so the settings make room and stay away.
    w.click("Open folder");
    w.until("the folder", |w| w.sees_part("Put any file into this folder"));
    w.steps(20);
    assert!(!w.sees("Types of new files"));
    assert!(!w.sees("Done"));
}

/// The last one first, whatever the folders are sorted by, and up to date by itself.
#[test]
fn recent_files() {
    use platter::core::recent;
    let t = setup();
    let d = t.path();
    put(&d.join("far/older.txt"), "o");
    put(&d.join("a newer.txt"), "n");
    let list = recent::file();
    assert!(list.starts_with(home().ancestors().nth(2).unwrap()), "the list is the real one");
    recent::add(&list, &[d.join("far/older.txt")]).unwrap();
    let mut w = Win::open(Some(d));
    w.click("Recent");
    w.until("the recent file", |w| w.sees("older.txt") && !w.sees("a newer.txt"));
    // The dates in the list count whole seconds.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    recent::add(&list, &[d.join("a newer.txt")]).unwrap();
    w.until("the other one", |w| w.sees("a newer.txt"));
    let top = |w: &Win, n: &str| w.h.query_all_by_label(n).next().unwrap().rect().min.y;
    assert!(top(&w, "a newer.txt") < top(&w, "older.txt"));
    w.click("Sort by Last opened, sorted downwards");
    w.until("the other order", |w| top(w, "a newer.txt") > top(w, "older.txt"));
    w.click("older.txt");
    w.menu("Show in its folder");
    w.until("its folder", |w| w.sees("older.txt") && !w.sees("a newer.txt"));
}

/// Their pictures in the sidebar have the colour of the folders there.
#[test]
fn recent_and_trash_look_like_the_other_places() {
    use egui::Shape;
    use egui_phosphor::regular as ph;
    use platter::core::config::Icons;
    let t = setup();
    for tint in [true, false] {
        let config = Config { icons: Icons::Own, tint, accent: Some([200, 30, 90]), ..Config::default() };
        let mut w = Win::with(Some(t.path()), config, vec2(1100.0, 720.0));
        w.until("the sidebar", |w| w.sees("Recent"));
        let colour = |glyph: &str| {
            let found = w.h.output().shapes.iter().find_map(|s| match &s.shape {
                // There is another clock in the toolbar.
                Shape::Text(t) if t.galley.text() == glyph && t.pos.x < 60.0 => {
                    Some(t.galley.job.sections[0].format.color)
                }
                _ => None,
            });
            found.unwrap_or_else(|| panic!("no {glyph:?} in the sidebar"))
        };
        for other in [ph::CLOCK_COUNTER_CLOCKWISE, ph::TRASH] {
            assert_eq!(colour(other), colour(ph::HOUSE), "{other:?} in the accent colour: {tint}");
        }
    }
}

#[test]
fn the_overview_and_its_menus() {
    let t = setup();
    let mut w = Win::open(None);
    w.until("the overview", |w| w.sees("Overview"));
    w.steps(10);
    for (m, k) in [(NONE, Key::ArrowDown), (NONE, Key::Escape), (CTRL, Key::Plus), (CTRL, Key::Num0)] {
        w.key(m, k);
    }
    // The menus of the places. Nothing is chosen from them.
    for on in ["Overview", "Home", "Recent", "Trash"] {
        w.h.query_all_by_label(on).next().unwrap().click_secondary();
        w.steps(5);
        w.key(NONE, Key::Escape);
    }
    for part in ["Places", "Bookmarks", "Devices"] {
        w.click_part(&format!("{part}, "));
        w.click_part(&format!("{part}, "));
    }
    drop(t);
}

/// Several to a line, with the name beside the icon: the arrows go across and
/// down, and a name can be changed there.
#[test]
fn the_arrows_walk_through_compact_and_tiles() {
    let t = setup();
    let d = t.path();
    for i in 0..30 {
        put(&d.join(format!("{i:02}.txt")), "x");
    }
    let mut w = Win::open(Some(d));
    for (n, k) in [Key::Num4, Key::Num5].into_iter().enumerate() {
        w.key(CTRL, k);
        w.until("the files", |w| w.sees("00.txt") || w.sees("0.txt"));
        let at = |w: &Win, n: &str| w.h.query_all_by_label(n).next().unwrap().rect();
        let (a, b) = (at(&w, "01.txt"), at(&w, "02.txt"));
        assert!(b.min.x >= a.max.x && b.center().y == a.center().y, "not beside each other: {a:?} {b:?}");
        let marked = |w: &Win| {
            (0..30).find(|i| {
                w.h.query_all_by_label(&format!("{i:02}.txt"))
                    .any(|n| n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True))
            })
        };
        w.click("01.txt");
        w.key(NONE, Key::ArrowRight);
        assert_eq!(marked(&w), Some(2));
        w.key(NONE, Key::ArrowDown);
        let down = marked(&w).unwrap();
        let (x, y) = (at(&w, "02.txt"), at(&w, &format!("{down:02}.txt")));
        assert!(down > 3 && x.min.x == y.min.x && y.min.y >= x.max.y, "{down}: {x:?} {y:?}");
        w.click("29.txt");
        w.key(NONE, Key::F2);
        w.until("the name to change", |w| w.writing());
        w.key(CTRL, Key::A);
        w.write(&format!("new {n}.txt"));
        w.key(NONE, Key::Enter);
        w.until("the new name", |w| w.sees(&format!("new {n}.txt")));
        std::fs::rename(d.join(format!("new {n}.txt")), d.join("29.txt")).unwrap();
        w.until("the old name", |w| w.sees("29.txt"));
    }
}

/// The folders in the sidebar: folded away at first, then open down to where
/// one is, and followed from there.
#[test]
fn the_tree_follows_the_open_folder() {
    let _t = setup();
    // In Home, so that it is near the top.
    let t = tempfile::Builder::new().prefix("tree").tempdir_in(home()).unwrap();
    let d = t.path();
    for p in ["one/deep/end", "one/other", "two", ".shy/in"] {
        std::fs::create_dir_all(d.join(p)).unwrap();
    }
    put(&d.join("one/file.txt"), "x");
    let mut w = Win::with(Some(&d.join("one/deep")), Config::default(), vec2(1100.0, 1500.0));
    w.until("the list", |w| w.sees("end"));
    assert!(!w.sees("two"));
    w.click("Folders, folded away");
    w.until("the folders beside it", |w| shows(w, &["two", "one", "other", "deep"]));
    // Files and hidden folders are not in it.
    assert!(!w.sees("file.txt") && !w.sees(".shy"));
    w.click("Unfold two in the tree");
    w.until("a word about it", |w| w.sees("No folders inside"));
    // A click goes there, and what is made elsewhere turns up.
    w.click("other");
    w.until("the other folder", |w| !w.sees("end"));
    std::fs::create_dir(d.join("one/late")).unwrap();
    w.until("the new folder", |w| w.sees("late"));
    w.click("Fold away one in the tree");
    w.until("it to be folded", |w| !w.sees("late"));
    // Going on unfolds it again, also through a hidden folder.
    w.visit(&d.join("one/deep/end"));
    w.until("the way there", |w| shows(w, &["late", "end"]));
    w.visit(&d.join(".shy/in"));
    w.until("the hidden folder", |w| w.sees("Fold away .shy in the tree"));
    w.click("Folders, shown");
    w.until("the tree to go", |w| !w.sees("late"));
}

/// The first line stays beside the toolbar, and the others end below it.
#[test]
fn the_sidebar_scrolls_below_the_toolbar() {
    let t = setup();
    for size in [1.0, 1.3, 2.0] {
        let c = Config { app_size: size, ..Default::default() };
        let mut w = Win::with(Some(t.path()), c, vec2(1100.0, 720.0));
        w.until("the sidebar", |w| w.sees("Overview") && w.sees("Home"));
        let at = |w: &Win, n: &str| w.h.query_all_by_label(n).next().unwrap().rect();
        let (first, home) = (at(&w, "Overview"), at(&w, "Home"));
        assert!(first.max.y <= 50.0 && home.min.y >= 50.0, "{first:?} {home:?}");
        w.event(Event::PointerMoved(home.center()));
        w.event(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -300.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: NONE,
        });
        w.until("it to scroll", |w| !w.sees("Home") || at(w, "Home").min.y < home.min.y - 100.0);
        assert_eq!(at(&w, "Overview"), first);
    }
}

/// Home instead of the drives, for a new window and a new tab.
#[test]
fn it_can_begin_in_home() {
    let _t = setup();
    let at_home = |w: &Win| w.h.state().looking_at() == Some(home());
    let mut w = Win::open(None);
    assert!(!at_home(&w));
    w.key(CTRL, Key::T);
    w.steps(3);
    assert!(!at_home(&w));
    let mut w = Win::with(None, Config { home_first: true, ..Default::default() }, vec2(1100.0, 720.0));
    assert!(at_home(&w));
    w.visit(std::path::Path::new("/"));
    w.steps(3);
    assert!(!at_home(&w));
    w.key(CTRL, Key::T);
    w.steps(3);
    assert!(at_home(&w));
}

/// The list of jobs goes out of the way once somebody goes on with the files.
#[test]
fn the_jobs_make_room_for_the_next_click() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "a");
    let mut w = Win::open(Some(d));
    w.until("the list", |w| w.sees("a.txt"));
    w.key(CTRL, Key::J);
    w.until("the jobs", |w| w.sees_part("Nothing is running"));
    w.click("a.txt");
    w.steps(3);
    assert!(!w.sees_part("Nothing is running"));
    // Its own button opens and closes it.
    w.key(CTRL, Key::J);
    w.until("the jobs", |w| w.sees_part("Nothing is running"));
    w.click("File jobs  (Ctrl+J)");
    w.steps(3);
    assert!(!w.sees_part("Nothing is running"));
    // It stays when all has ended, and shows what that was.
    w.click("a.txt");
    w.key(NONE, Key::Delete);
    w.idle();
    w.click("File jobs  (Ctrl+J)");
    w.until("what has ended", |w| w.sees("Clear what has ended"));
}

/// There is no program that could connect here, which has to be said.
#[test]
fn a_server_is_asked_for() {
    let t = setup();
    // Tall enough for the whole sidebar.
    let mut w = Win::with(Some(t.path()), Config::default(), vec2(1100.0, 1500.0));
    w.click("Connect to a server…");
    w.until("the question", |w| w.sees("Connect to a server"));
    focus_field(&w, 3);
    w.steps(2);
    w.write("me@box");
    w.key(NONE, Key::Enter);
    w.until("the reason", |w| w.sees_part("gvfs-backends"));
    w.key(NONE, Key::Escape);
    w.steps(5);
    assert!(!w.sees_part("gvfs-backends"));
}

/// Work that goes on: seen, paused, stopped, and asked about when closing.
#[test]
fn work_can_be_paused_and_stopped() {
    // On a fast computer a small copy is done before anybody can press a button.
    assert!([3000, 12_000, 40_000].into_iter().any(paused_and_stopped), "it was always done before");
}

/// Whether there was time to press every button.
fn paused_and_stopped(files: usize) -> bool {
    let t = setup();
    let d = t.path();
    let from = d.join("from");
    for i in 0..files {
        put(&from.join(format!("{}/{i}.txt", i % 50)), &"x".repeat(3000));
    }
    std::fs::create_dir(d.join("to")).unwrap();
    let Some(shm) = elsewhere(d) else { return true };
    let written = || files_in(shm.path()).len();
    let mut w = Win::open(Some(d));
    w.click("from");
    w.event(Event::Copy);
    w.visit(shm.path());
    w.paste();
    // Press one of the two, unless it has ended by then.
    let press = |w: &mut Win, what: &str, then: &str| {
        w.until("it to be shown, or done", |w| w.sees(what) || w.h.state().idle());
        if w.sees(what) {
            w.click(what);
            w.until("it to be heard, or done", |w| w.sees(then) || w.h.state().idle());
        }
        !w.h.state().idle()
    };
    if !press(&mut w, "Pause", "Go on") {
        return false;
    }
    // The file it is at is finished first.
    std::thread::sleep(std::time::Duration::from_millis(100));
    let before = written();
    w.steps(5);
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(written(), before, "it goes on while it is paused");
    if !press(&mut w, "Go on", "Pause") {
        return false;
    }
    w.until("more to be written", |w| written() > before || w.h.state().idle());
    if !press(&mut w, "Pause", "Go on") {
        return false;
    }
    assert!(written() > before);
    if written() == files {
        // Paused after the last file: too late to see anything taken away.
        return false;
    }
    w.click("Stop");
    w.idle();
    w.key(CTRL, Key::J);
    w.steps(5);
    assert_eq!(names(shm.path()), Vec::<String>::new(), "what was stopped is taken away");
    assert_eq!(files_in(&from).len(), files);
    true
}

/// All files in a folder and in those inside it.
fn files_in(d: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut all = vec![];
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        if e.file_type().is_ok_and(|t| t.is_dir()) { all.extend(files_in(&e.path())) } else { all.push(e.path()) }
    }
    all
}

/// Closing the window while a copy is going on asks first, and leaves nothing
/// half done.
#[test]
fn closing_while_work_goes_on() {
    let t = setup();
    let d = t.path();
    for i in 0..60 {
        put(&d.join(format!("from/{i}.txt")), "new");
    }
    put(&d.join("to/from/7.txt"), "old");
    let mut w = Win::open(Some(d));
    let close = |w: &mut Win| {
        w.h.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
        w.steps(3);
    };
    w.click("from");
    w.event(Event::Copy);
    w.visit(&d.join("to"));
    w.paste();
    // It waits for an answer, so it cannot be done too soon.
    w.until("the question", |w| w.sees("Keep both"));
    close(&mut w);
    w.until("the other question", |w| w.sees_part("still running"));
    w.click("Keep going");
    w.steps(5);
    assert!(!w.h.state().idle());
    close(&mut w);
    w.click("Quit when done");
    w.steps(5);
    assert!(!w.h.state().idle());
    close(&mut w);
    w.click("Stop and quit");
    w.steps(5);
    // What happens when the window is gone.
    w.h.state_mut().stop_work();
    no_leftovers(d);
    assert_eq!(names(&d.join("from")).len(), 60);
    assert_eq!((names(&d.join("to/from")).len(), text(d.join("to/from/7.txt")).as_str()), (1, "old"));
}

#[test]
fn a_folder_that_goes_away_while_it_is_open() {
    let t = setup();
    let d = t.path();
    put(&d.join("x/a.txt"), "a");
    let mut w = Win::open(Some(&d.join("x")));
    w.until("the list", |w| w.sees("a.txt"));
    w.click("a.txt");
    w.event(Event::Copy);
    std::fs::remove_dir_all(d.join("x")).unwrap();
    for (m, k) in
        [(NONE, Key::F5), (NONE, Key::F2), (NONE, Key::Enter), (NONE, Key::Delete), (Modifiers::ALT, Key::Enter)]
    {
        w.key(m, k);
        w.steps(10);
        w.key(NONE, Key::Escape);
    }
    w.paste();
    w.steps(30);
    w.key(NONE, Key::Escape);
    w.key(CTRL | Modifiers::SHIFT, Key::N);
    w.steps(30);
    assert!(!d.join("x").exists(), "it was made again");
    // The way out still works.
    put(&d.join("b.txt"), "b");
    w.key(NONE, Key::Escape);
    w.visit(d);
    w.until("the folder above", |w| w.sees("b.txt"));
}

#[test]
fn a_path_that_is_not_there() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "a");
    let mut w = Win::open(Some(d));
    w.until("the list", |w| w.sees("a.txt"));
    for bad in ["/no/such/place", "relative", "", "/", "~", "/proc/1/root", "\u{202e}x", "a\u{0}b"] {
        w.key(CTRL, Key::L);
        w.key(CTRL, Key::A);
        w.write(bad);
        w.key(NONE, Key::Enter);
        w.steps(10);
        w.key(NONE, Key::Escape);
    }
    w.visit(d);
    w.until("the list", |w| w.sees("a.txt"));
}

#[test]
fn names_of_every_kind() {
    use std::os::unix::ffi::OsStrExt;
    let t = setup();
    let d = t.path();
    let long = "n".repeat(251) + ".txt";
    let odd = [
        "-rf",
        "$(touch x)",
        "a\nb",
        "naïve ☃ 日本語 العربية",
        "🙂🙂",
        "tab\there",
        " lead",
        "trail ",
        "%s%n",
        "'\"\\",
    ];
    for n in odd.iter().copied().chain([&*long]) {
        std::fs::write(d.join(n), n).unwrap();
    }
    std::fs::write(d.join(std::ffi::OsStr::from_bytes(b"\xff\xfe.txt")), "x").unwrap();
    let mut w = Win::open(Some(d));
    w.until("the list", |w| w.sees("-rf"));
    for k in [Key::Num2, Key::Num3, Key::Num1] {
        w.key(CTRL, k);
        w.steps(10);
    }
    // All of them there and back.
    w.key(CTRL, Key::A);
    w.key(NONE, Key::Delete);
    w.until("nothing left", |_| names(d).is_empty());
    w.idle();
    w.key(CTRL, Key::Z);
    w.until("all back", |_| names(d).len() == odd.len() + 2);
    assert_eq!(text(d.join("$(touch x)")), "$(touch x)");
    assert!(!d.join("x").exists());
}

// ------------------------------------------------------ windows of any size

#[test]
fn works_in_a_tiny_and_in_a_huge_window() {
    let t = setup();
    let d = t.path();
    for i in 0..60 {
        put(&d.join(format!("file {i:02}.txt")), "x");
    }
    for (size, scale) in [(vec2(320.0, 240.0), 1.0), (vec2(480.0, 320.0), 2.0), (vec2(3840.0, 2160.0), 1.0)] {
        for own in [true, false] {
            let config = Config { app_size: scale, own_frame: own, ..Config::default() };
            let mut w = Win::with(Some(d), config, size);
            for k in [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5] {
                w.key(CTRL, k);
                w.steps(5);
                w.key(NONE, Key::PageDown);
                w.key(NONE, Key::End);
            }
            for (m, k) in [(NONE, Key::F1), (CTRL, Key::Comma), (Modifiers::ALT, Key::Enter), (CTRL, Key::I)] {
                w.key(m, k);
                w.steps(5);
                w.key(NONE, Key::Escape);
            }
            w.write(" ");
            w.steps(10);
        }
    }
    // Made smaller and larger while it is open.
    let mut w = Win::open(Some(d));
    for s in [1.0, 40.0, 200.0, 5000.0, 700.0] {
        w.h.set_size(vec2(s, s));
        w.steps(4);
    }
}

// ------------------------------------------------------------ accessibility

/// The Tab key gets there.
fn reachable(n: &egui_kittest::kittest::AccessKitNode<'_>) -> bool {
    n.data().supports_action(egui::accesskit::Action::Focus)
}

/// Everything that the keyboard can get to has a name that can be said.
fn nameless(w: &Win) -> Vec<String> {
    fn go(n: egui_kittest::Node<'_>, out: &mut Vec<String>) {
        use egui::accesskit::Role;
        let a = n.accesskit_node();
        let label = a.label().or_else(|| a.placeholder().map(str::to_string)).unwrap_or_default();
        // Pictures are characters too, but nobody can say them.
        let picture = |c: char| ('\u{E000}'..='\u{F8FF}').contains(&c);
        let said = label.chars().any(char::is_alphanumeric) && !label.contains(picture);
        let field = matches!(a.role(), Role::TextInput | Role::MultilineTextInput);
        let within = |r| n.children().any(|c: egui_kittest::Node<'_>| c.accesskit_node().role() == r);
        if reachable(&a) && !a.is_disabled() && !said && !field && !within(Role::Label) {
            out.push(format!("{:?} {label:?} at {:?}", a.role(), a.bounding_box()));
        }
        for c in n.children() {
            go(c, out);
        }
    }
    let mut v = Vec::new();
    go(w.h.root(), &mut v);
    v
}

#[test]
fn everything_has_a_name_for_screen_readers() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "a");
    put(&d.join("b/c.txt"), "c");
    let mut w = Win::open(Some(d));
    w.until("the list", |w| w.sees("a.txt"));
    let check = |w: &Win, what: &str| {
        let v = nameless(w);
        assert!(v.is_empty(), "without a name in {what}:\n{}", v.join("\n"));
    };
    check(&w, "the list");
    for (what, m, k) in [
        ("icons", CTRL, Key::Num2),
        ("columns", CTRL, Key::Num3),
        ("list", CTRL, Key::Num1),
        ("shortcuts", NONE, Key::F1),
        ("properties", Modifiers::ALT, Key::Enter),
        ("settings", CTRL, Key::Comma),
        ("space", CTRL, Key::U),
    ] {
        w.key(m, k);
        w.steps(20);
        check(&w, what);
        if what == "settings" {
            for part in ["Files", "More"] {
                w.click_top(part);
                w.steps(5);
                check(&w, part);
            }
        }
        w.key(NONE, Key::Escape);
    }
    w.visit(d);
    w.until("the list again", |w| w.sees("a.txt"));
    // The menus, with those inside of them.
    for on in [Some("a.txt"), None] {
        for part in ["", "Open with", "Copy or move", "New", "Sort by", "Columns"] {
            w.key(NONE, Key::Escape);
            w.key(NONE, Key::Escape);
            if let Some(n) = on {
                w.click(n);
            }
            w.key(NONE, Key::Menu);
            w.steps(3);
            if !part.is_empty() && w.sees(part) {
                w.click(part);
            }
            check(&w, &format!("the menu of {on:?}, {part}"));
        }
    }
    w.key(NONE, Key::Escape);
    w.key(NONE, Key::Escape);
    w.click("Overview");
    w.steps(5);
    check(&w, "the overview");
}

/// Not for the file that is selected, which could be any program.
#[test]
fn enter_and_space_are_for_the_button_that_tab_led_to() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "a");
    put(&d.join("b/inside.txt"), "b");
    let mut w = Win::open(Some(d));
    w.click("b");
    w.h.query_all_by_label("Trash").next().unwrap().focus();
    w.steps(2);
    assert!(w.focused("Trash"));
    w.key(NONE, Key::Enter);
    w.until("the Trash", |w| w.h.state().looking_at().is_none());
    w.visit(d);
    w.click("a.txt");
    w.h.query_all_by_label("Trash").next().unwrap().focus();
    w.steps(2);
    // The key and its text come together, as from a real keyboard.
    let key = Event::Key { key: Key::Space, physical_key: None, pressed: true, repeat: false, modifiers: NONE };
    w.h.input_mut().events.extend([key, Event::Text(" ".into())]);
    w.until("the Trash again", |w| w.h.state().looking_at().is_none());
    assert!(!w.sees("Close  (Space)"));
    // Choosing a file with the arrows gives the keys back to the list.
    w.visit(d);
    w.h.query_all_by_label("Trash").next().unwrap().focus();
    w.steps(2);
    w.key(NONE, Key::Home);
    w.until("the list to have the keys", |w| !w.focused("Trash"));
    w.key(NONE, Key::Enter);
    w.until("the folder", |w| w.sees("inside.txt"));
}

#[test]
fn the_menu_key_opens_a_menu_for_the_arrow_keys() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "a");
    put(&d.join("b.txt"), "b");
    let mut w = Win::open(Some(d));
    w.click("b.txt");
    for (m, k) in [(NONE, Key::Menu), (Modifiers::SHIFT, Key::F10)] {
        w.key(m, k);
        w.until("the menu", |w| w.sees("Quick look"));
        w.steps(2);
        assert!(w.focused("Open"), "{}", w.tree());
        w.key(NONE, Key::ArrowDown);
        assert!(!w.focused("Open"));
        w.key(NONE, Key::Escape);
        w.until("no menu", |w| !w.sees("Quick look"));
    }
    // Without a selection it is the menu of the folder.
    w.key(NONE, Key::Escape);
    w.key(NONE, Key::Menu);
    w.until("the other menu", |w| w.sees("Show hidden files"));
}
