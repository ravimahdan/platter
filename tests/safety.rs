//! Things that once lost data or crashed (the numbers are those of the audit
//! of 30 December 2026), and what people do by mistake.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

use platter::core::ops::{self, Choice, ClashSort, Conflict, Op, Progress, Question, Reply};
use platter::core::trash;

mod common;
use common::*;

const ALL: [Conflict; 4] = [Conflict::KeepBoth, Conflict::Replace, Conflict::Skip, Conflict::Merge];

#[test]
fn f01_replacing_never_removes_the_folder_an_item_is_in() {
    for c in ALL {
        let d = setup();
        put(&d.path().join("x/x/inner"), "1");
        put(&d.path().join("x/other"), "2");
        mv(&[&d.path().join("x/x")], d.path(), c);
        let all = walk(d.path());
        assert!(all.iter().any(|p| p.ends_with("other")) && all.iter().any(|p| p.ends_with("inner")), "{c:?}: {all:?}");
    }
}

fn walk(d: &std::path::Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for e in fs::read_dir(d).unwrap().flatten() {
        if e.file_type().unwrap().is_dir() {
            v.extend(walk(&e.path()));
        }
        v.push(e.path());
    }
    v
}

#[test]
fn f02_the_same_folder_through_a_link() {
    for c in ALL {
        let d = setup();
        put(&d.path().join("real/f"), "1");
        put(&d.path().join("real/dir/g"), "2");
        symlink(d.path().join("real"), d.path().join("link")).unwrap();
        let o = mv(&[&d.path().join("real/f"), &d.path().join("real/dir")], &d.path().join("link"), c);
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert_eq!(
            (text(d.path().join("real/f")), text(d.path().join("real/dir/g"))),
            ("1".into(), "2".into()),
            "{c:?}"
        );
        assert_eq!(names(&d.path().join("real")), ["dir", "f"]);
    }
}

#[test]
fn f03_what_is_added_while_moving_stays() {
    let d = setup();
    let Some(shm) = elsewhere(d.path()) else { return };
    let src = d.path().join("src");
    put(&src.join("a"), "1");
    let big = d.path().join("big");
    // Long enough not to be over before the change, also on a busy computer.
    fs::write(&big, vec![7u8; 300 << 20]).unwrap();
    let op = Op::Move { items: vec![src.clone(), big], to: shm.path().into(), conflict: Conflict::KeepBoth };
    let o = in_the_middle(op, &Progress::default(), items(2), || fs::write(src.join("added"), "new").unwrap());
    assert_eq!(text(src.join("added")), "new", "the new file is lost");
    assert!(!o.errors.is_empty(), "and nobody was told that something is left");
    assert_eq!(text(shm.path().join("src/a")), "1");
}

#[test]
fn f03_what_is_changed_while_moving_stays_too() {
    let d = setup();
    let Some(shm) = elsewhere(d.path()) else { return };
    let first = put(&d.path().join("first"), "old");
    let big = d.path().join("big");
    // Long enough not to be over before the change, also on a busy computer.
    fs::write(&big, vec![7u8; 300 << 20]).unwrap();
    let op = Op::Move { items: vec![first.clone(), big], to: shm.path().into(), conflict: Conflict::KeepBoth };
    let o = in_the_middle(op, &Progress::default(), items(1), || fs::write(&first, "edited in the meantime").unwrap());
    assert_eq!(text(&first), "edited in the meantime");
    assert_eq!(o.errors.len(), 1, "{:?}", o.errors);
}

#[test]
fn f05_home_and_system_folders_stay() {
    let d = setup();
    let home = home();
    put(&home.join("Documents/a"), "1");
    for op in [
        Op::Delete(vec![home.clone()]),
        Op::Trash(vec![home.clone()]),
        Op::Move { items: vec![home.clone()], to: d.path().into(), conflict: Conflict::KeepBoth },
        Op::Delete(vec![home.join("Documents/../../me")]),
    ] {
        let o = go(op.clone());
        assert_eq!(o.errors.len(), 1, "{op:?}");
        assert_eq!(text(home.join("Documents/a")), "1", "{op:?}");
    }
    for p in ["/", "/usr", "/etc", "/home", "/proc", "/dev", "/var", "/boot"] {
        assert!(ops::protected(p.as_ref()).is_some(), "{p}");
    }
    assert!(ops::protected(&home.join("Documents")).is_none());
}

#[test]
fn f06_a_name_that_is_no_text_stays_as_it_is() {
    let d = setup();
    let odd = d.path().join(OsStr::from_bytes(b"caf\xe9.txt"));
    fs::write(&odd, "1").unwrap();
    let shown = odd.file_name().unwrap().to_string_lossy().into_owned();
    ops::rename(&odd, &shown).unwrap();
    assert!(odd.exists(), "Enter without a change gave it another name");
    // It can be copied, moved, trashed and brought back like any other.
    fs::create_dir(d.path().join("to")).unwrap();
    assert!(copy(&[&odd], &d.path().join("to"), Conflict::KeepBoth).errors.is_empty());
    let o = go(Op::Trash(vec![odd.clone()]));
    assert!(!odd.exists());
    undo(o);
    assert_eq!(text(&odd), "1");
}

#[test]
fn f09_a_trash_cannot_plant_files_elsewhere() {
    let d = setup();
    let t = d.path().join("usb/.Trash-1000");
    fs::create_dir_all(t.join("files")).unwrap();
    fs::create_dir_all(t.join("info")).unwrap();
    for path in ["../planted/evil", "a/../../planted/evil", "/../planted/evil"] {
        fs::write(t.join("files/evil"), "1").unwrap();
        fs::write(
            t.join("info/evil.trashinfo"),
            format!("[Trash Info]\nPath={path}\nDeletionDate=2026-01-01T00:00:00\n"),
        )
        .unwrap();
        let o = go(Op::Restore { items: vec![t.join("files/evil")], conflict: Conflict::KeepBoth });
        assert!(!d.path().join("planted").exists(), "{path}: a file was planted outside the drive");
        assert_eq!(o.errors.len(), 1);
        assert!(t.join("files/evil").exists());
    }
}

#[test]
fn f21_folders_thousands_deep() {
    let d = setup();
    let Some(shm) = elsewhere(d.path()) else { return };
    let mut p = d.path().join("deep");
    fs::create_dir(&p).unwrap();
    while p.as_os_str().len() < 4000 {
        p.push("d");
        if fs::create_dir(&p).is_err() {
            break;
        }
    }
    let (from, to) = (d.path().join("deep"), shm.path().to_path_buf());
    let o = deep(move || copy(&[&from], &to, Conflict::KeepBoth));
    assert!(o.errors.is_empty(), "{:?}", o.errors.first());
    let from = d.path().join("deep");
    let o = deep(move || go(Op::Delete(vec![from])));
    assert!(o.errors.is_empty(), "{:?}", o.errors.first());
    assert_eq!(names(d.path()), Vec::<String>::new());
}

// ---------------------------------------------------------------- copy, move

#[test]
fn into_itself_or_its_own_child() {
    let d = setup();
    put(&d.path().join("a/b/c/f"), "1");
    symlink(d.path().join("a/b"), d.path().join("way in")).unwrap();
    let a = d.path().join("a");
    for to in ["a", "a/b", "a/b/c", "way in"] {
        for moving in [false, true] {
            let to = d.path().join(to);
            let o = if moving { mv(&[&a], &to, Conflict::KeepBoth) } else { copy(&[&a], &to, Conflict::KeepBoth) };
            assert_eq!(o.errors.len(), 1, "{to:?} {moving}");
            assert!(o.errors[0].1.contains("inside itself"), "{:?}", o.errors);
            assert!(o.undo.is_none() && o.results.is_empty());
        }
    }
    assert_eq!(walk(&a).len(), 3);
}

#[test]
fn pasting_five_times_makes_five() {
    let d = setup();
    let f = put(&d.path().join("a.txt"), "1");
    for _ in 0..5 {
        assert!(copy(&[&f], d.path(), Conflict::KeepBoth).errors.is_empty());
    }
    assert_eq!(names(d.path()), ["a.txt", "a_2.txt", "a_3.txt", "a_4.txt", "a_5.txt", "a_6.txt"]);
}

#[test]
fn sources_and_targets_that_are_gone() {
    let d = setup();
    let there = put(&d.path().join("there"), "1");
    let gone = d.path().join("gone");
    fs::create_dir(d.path().join("to")).unwrap();
    let o = copy(&[&gone, &there], &d.path().join("to"), Conflict::KeepBoth);
    assert_eq!((o.errors.len(), names(&d.path().join("to"))), (1, vec!["there".to_string()]));
    for to in [d.path().join("no such folder"), there.clone()] {
        for moving in [false, true] {
            let o =
                if moving { mv(&[&there], &to, Conflict::KeepBoth) } else { copy(&[&there], &to, Conflict::KeepBoth) };
            assert_eq!(o.errors.len(), 1);
            assert_eq!(text(&there), "1");
        }
    }
    for op in [
        Op::Trash(vec![gone.clone()]),
        Op::Delete(vec![gone.clone()]),
        Op::Restore { items: vec![gone.clone()], conflict: Conflict::Ask },
    ] {
        assert_eq!(go(op).errors.len(), 1);
    }
    assert!(go(Op::Copy { items: vec![], to: d.path().into(), conflict: Conflict::Ask }).errors.is_empty());
}

#[test]
fn links_are_copied_as_links() {
    let d = setup();
    put(&d.path().join("from/real"), "1");
    for (name, to) in [("broken", "nowhere"), ("me", "me"), ("a", "b"), ("b", "a"), ("up", ".."), ("abs", "/etc")] {
        symlink(to, d.path().join("from").join(name)).unwrap();
    }
    fs::create_dir(d.path().join("to")).unwrap();
    let o = copy(&[&d.path().join("from")], &d.path().join("to"), Conflict::KeepBoth);
    assert!(o.errors.is_empty(), "{:?}", o.errors);
    let t = d.path().join("to/from");
    assert_eq!(fs::read_link(t.join("me")).unwrap(), PathBuf::from("me"));
    assert_eq!(fs::read_link(t.join("up")).unwrap(), PathBuf::from(".."));
    // Deleting a link leaves alone what it points to.
    let o = go(Op::Delete(vec![t.join("abs"), t.join("up")]));
    assert!(o.errors.is_empty() && fs::metadata("/etc/passwd").is_ok() && t.join("real").exists());
}

#[test]
fn a_folder_that_may_not_be_changed() {
    let d = setup();
    if rustix::process::geteuid().is_root() {
        eprintln!("skipped: root may change everything");
        return;
    }
    let f = put(&d.path().join("f"), "1");
    let locked = d.path().join("locked");
    put(&locked.join("in"), "2");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    for o in [
        copy(&[&f], &locked, Conflict::KeepBoth),
        mv(&[&f], &locked, Conflict::KeepBoth),
        go(Op::Trash(vec![locked.join("in")])),
        go(Op::Delete(vec![locked.join("in")])),
        mv(&[&locked.join("in")], d.path(), Conflict::KeepBoth),
    ] {
        assert_eq!(o.errors.len(), 1);
        assert!(o.errors[0].1.to_lowercase().contains("permission"), "{:?}", o.errors);
    }
    assert!(ops::create(&locked, "new", false, b"", false).is_err() && ops::rename(&locked.join("in"), "out").is_err());
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!((names(&locked), text(&f)), (vec!["in".to_string()], "1".into()));
}

#[test]
fn a_file_that_cannot_be_read_leaves_nothing_behind() {
    let d = setup();
    if rustix::process::geteuid().is_root() {
        return;
    }
    put(&d.path().join("from/good"), "1");
    let secret = put(&d.path().join("from/secret"), "2");
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
    fs::create_dir(d.path().join("to")).unwrap();
    let o = copy(&[&d.path().join("from")], &d.path().join("to"), Conflict::KeepBoth);
    assert_eq!(o.errors.len(), 1);
    assert_eq!(o.errors[0].0, secret);
    assert_eq!(names(&d.path().join("to/from")), ["good"]);
    // Moved to another drive, the one that could not be copied stays.
    if let Some(shm) = elsewhere(d.path()) {
        let o = mv(&[&d.path().join("from")], shm.path(), Conflict::KeepBoth);
        assert!(!o.errors.is_empty());
        assert!(secret.exists());
        assert_eq!(names(&shm.path().join("from")), ["good"]);
    }
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
}

// ---------------------------------------------------------------- conflicts

#[test]
fn an_answer_for_all_counts_only_for_the_same_sort() {
    let d = setup();
    for n in ["d1/a", "d2/a", "f1", "f2"] {
        put(&d.path().join("from").join(n), "new");
        put(&d.path().join("to").join(n), "old");
    }
    let from = d.path().join("from");
    let items = ["d1", "d2", "f1", "f2"].map(|n| from.join(n)).to_vec();
    let sorts = Arc::new(std::sync::Mutex::new(Vec::new()));
    let s = sorts.clone();
    let o = asked(Op::Copy { items, to: d.path().join("to"), conflict: Conflict::Ask }, move |q| {
        let Question::Clash(c) = q else { panic!() };
        s.lock().unwrap().push(c.sort());
        Reply::Clash {
            choice: if c.sort() == ClashSort::Folders { Choice::Merge } else { Choice::KeepBoth },
            all: true,
        }
    });
    assert!(o.errors.is_empty(), "{:?}", o.errors);
    // Merging folders was not taken as an answer about files.
    assert_eq!(*sorts.lock().unwrap(), [ClashSort::Folders, ClashSort::Files]);
    assert_eq!(names(&d.path().join("to/d1")), ["a", "a_2"]);
    assert_eq!((text(d.path().join("to/f1")), text(d.path().join("to/f1_2"))), ("old".into(), "new".into()));
}

#[test]
fn every_answer_does_what_it_says() {
    for (choice, files, skipped) in [
        (Choice::Replace, vec![("f", "new")], 0),
        (Choice::KeepBoth, vec![("f", "old"), ("f_2", "new")], 0),
        (Choice::Skip, vec![("f", "old")], 1),
        (Choice::Rename("g".into()), vec![("f", "old"), ("g", "new")], 0),
        (Choice::Rename("a/b".into()), vec![], 0),
        (Choice::Cancel, vec![("f", "old")], 0),
    ] {
        for moving in [false, true] {
            let d = setup();
            let f = put(&d.path().join("from/f"), "new");
            let to = d.path().join("to");
            put(&to.join("f"), "old");
            let (c, mut n) = (choice.clone(), 0);
            let answer = move |_: &Question| {
                n += 1;
                // A name that is not allowed is asked about once more.
                Reply::Clash { choice: if n > 1 { Choice::Skip } else { c.clone() }, all: false }
            };
            let (items, conflict) = (vec![f.clone()], Conflict::Ask);
            let o = asked(
                if moving {
                    Op::Move { items, to: to.clone(), conflict }
                } else {
                    Op::Copy { items, to: to.clone(), conflict }
                },
                answer,
            );
            if files.is_empty() {
                assert_eq!((names(&to), o.skipped), (vec!["f".to_string()], 1));
                continue;
            }
            assert_eq!(names(&to), files.iter().map(|f| f.0.to_string()).collect::<Vec<_>>(), "{choice:?}");
            for (n, t) in &files {
                assert_eq!(text(to.join(n)), *t, "{choice:?}");
            }
            assert_eq!((o.skipped, o.cancelled), (skipped, choice == Choice::Cancel));
            let done = !matches!(choice, Choice::Skip | Choice::Cancel);
            assert_eq!(f.exists(), !(moving && done), "{choice:?} {moving}");
            if done {
                undo(o);
                assert_eq!(
                    (names(&to), text(to.join("f")), text(&f)),
                    (vec!["f".to_string()], "old".into(), "new".into()),
                    "{choice:?} {moving}"
                );
            }
        }
    }
}

// ---------------------------------------------------------------- names

#[test]
fn names_linux_allows_are_allowed() {
    let d = setup();
    for n in [
        " ",
        "a ",
        " a",
        "-rf",
        "~",
        "*",
        "a\nb",
        "ü",
        "日本語",
        "🙂",
        "%F",
        "$(reboot)",
        "`x`",
        "a;b",
        "con",
        "a:b",
        "\\",
        ".hidden",
        "...",
        &"x".repeat(255),
    ] {
        let (p, _) = ops::create(d.path(), n, false, b"1", false).unwrap_or_else(|e| panic!("{n:?}: {e}"));
        assert_eq!(p.file_name().unwrap(), OsStr::new(n));
        let o = copy(&[&p], d.path(), Conflict::KeepBoth);
        assert!(o.errors.is_empty() && text(&o.results[0]) == "1", "{n:?}: {:?}", o.errors);
        assert!(go(Op::Delete(vec![p, o.results[0].clone()])).errors.is_empty());
    }
    for n in ["", ".", "..", "a/b", "/", "a\0", &"x".repeat(256), &"ü".repeat(128)] {
        assert!(ops::create(d.path(), n, false, b"", false).is_err(), "{n:?}");
        assert!(ops::create(d.path(), n, true, b"", false).is_err(), "{n:?}");
    }
    assert_eq!(names(d.path()), Vec::<String>::new());
    // Said, not refused.
    assert!(ops::odd_name(" ").is_some() && ops::odd_name(".a").is_some() && ops::odd_name("a b.txt").is_none());
}

#[test]
fn many_new_folders_at_once_all_get_a_name() {
    let d = setup();
    let p = d.path().to_path_buf();
    let all: Vec<_> = (0..8)
        .map(|_| {
            let p = p.clone();
            std::thread::spawn(move || {
                (0..10).filter(|_| ops::create_free(&p, "New folder", true, b"", false).is_ok()).count()
            })
        })
        .collect();
    assert_eq!(all.into_iter().map(|t| t.join().unwrap()).sum::<usize>(), 80);
    assert_eq!(names(d.path()).len(), 80);
}

#[test]
fn renaming_never_replaces() {
    let d = setup();
    let (a, b) = (put(&d.path().join("a"), "1"), put(&d.path().join("b"), "2"));
    assert!(ops::rename(&a, "b").unwrap_err().contains("exists"));
    assert!(
        ops::rename(&a, "").is_err()
            && ops::rename(&a, "x/y").is_err()
            && ops::rename(&d.path().join("gone"), "x").is_err()
    );
    assert_eq!((text(&a), text(&b)), ("1".into(), "2".into()));
    // Only upper and lower case.
    ops::rename(&a, "A").unwrap();
    assert_eq!(names(d.path()), ["A", "b"]);
    // One of many that cannot be done: none is.
    let r = ops::rename_many(&[(d.path().join("A"), "c".into()), (d.path().join("gone"), "d".into())]);
    assert!(r.is_err());
    assert_eq!(names(d.path()), ["A", "b"]);
    // Names that change places.
    ops::rename_many(&[(d.path().join("A"), "b".into()), (b, "A".into())]).unwrap();
    assert_eq!((text(d.path().join("A")), text(d.path().join("b"))), ("2".into(), "1".into()));
}

// ---------------------------------------------------------------- trash

#[test]
fn restoring_to_a_folder_that_is_gone_or_a_name_that_is_taken() {
    let d = setup();
    let f = put(&d.path().join("deep/er/f"), "1");
    let now = |o: &ops::Outcome| o.undo.as_ref().unwrap().trashed[0].now.clone();
    let o = go(Op::Trash(vec![f.clone()]));
    fs::remove_dir_all(d.path().join("deep")).unwrap();
    assert!(asked(Op::Restore { items: vec![now(&o)], conflict: Conflict::Ask }, no_questions).errors.is_empty());
    assert_eq!(text(&f), "1");
    let o = go(Op::Trash(vec![f.clone()]));
    put(&f, "newer");
    let r = asked(Op::Restore { items: vec![now(&o)], conflict: Conflict::Ask }, |_| Reply::Clash {
        choice: Choice::Skip,
        all: false,
    });
    assert_eq!((r.skipped, text(&f)), (1, "newer".into()));
    assert!(now(&o).exists());
    let r = asked(Op::Restore { items: vec![now(&o)], conflict: Conflict::Ask }, |_| Reply::Clash {
        choice: Choice::Replace,
        all: false,
    });
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(text(&f), "1");
    // The one it replaced can still be found.
    let listing = trash::list(&[trash::home_trash()]);
    assert!((0..listing.entries.len()).any(|i| fs::read_to_string(listing.path_of(i)).is_ok_and(|t| t == "newer")));
}

#[test]
fn an_item_the_trash_knows_nothing_about() {
    let d = setup();
    put(&d.path().join("x"), "1");
    go(Op::Trash(vec![d.path().join("x")]));
    let files = trash::home_trash().join("files");
    let lost = put(&files.join("lost"), "2");
    let info = trash::home_trash().join("info/broken.trashinfo");
    put(&files.join("broken"), "3");
    for bad in [
        "",
        "nonsense",
        "[Trash Info]\n",
        "[Trash Info]\nPath=\n",
        "[Trash Info]\nPath=relative/%zz\nDeletionDate=never",
    ] {
        fs::write(&info, bad).unwrap();
        let o = go(Op::Restore { items: vec![files.join("broken")], conflict: Conflict::KeepBoth });
        assert_eq!((o.errors.len(), files.join("broken").exists()), (1, true), "{bad:?}: {:?}", o.results);
    }
    assert_eq!(go(Op::Restore { items: vec![lost.clone()], conflict: Conflict::KeepBoth }).errors.len(), 1);
    trash::list(&[trash::home_trash()]);
    assert!(go(Op::Delete(vec![lost, files.join("broken")])).errors.is_empty());
}

// ---------------------------------------------------------------- stopping

#[test]
fn stopping_at_any_moment_leaves_nothing_half_done() {
    let d = setup();
    let Some(shm) = elsewhere(d.path()) else { return };
    let src = d.path().join("src");
    for i in 0..40 {
        fs::create_dir_all(src.join(format!("{}", i % 4))).unwrap();
        fs::write(src.join(format!("{}/{i}", i % 4)), vec![i as u8; 200_000]).unwrap();
    }
    for moving in [false, true] {
        for after in [0, 1, 5, 20, 39] {
            let p = Arc::new(Progress::default());
            let (q, to) = (p.clone(), shm.path().join(format!("{moving}{after}")));
            fs::create_dir(&to).unwrap();
            let t = std::thread::spawn(move || {
                while q.done_items.load(Relaxed) < after && q.phase() != ops::Phase::Done {
                    std::hint::spin_loop();
                }
                q.cancel.store(true, Relaxed);
            });
            let (items, conflict) = (vec![src.clone()], Conflict::KeepBoth);
            let o = ops::run(
                if moving {
                    Op::Move { items, to: to.clone(), conflict }
                } else {
                    Op::Copy { items, to: to.clone(), conflict }
                },
                &p,
                false,
            );
            t.join().unwrap();
            no_leftovers(&to);
            // Every file is whole in at least one of the two places.
            for i in 0..40u8 {
                let rel = format!("src/{}/{i}", i % 4);
                let whole = |p: PathBuf| fs::read(p).is_ok_and(|b| b == vec![i; 200_000]);
                assert!(whole(d.path().join(&rel)) || whole(to.join(&rel)), "{rel} is lost ({moving} {after})");
            }
            // Not cancelled if it was done before.
            if o.cancelled {
                assert_eq!(names(&to), Vec::<String>::new(), "{moving} {after}");
            } else if moving {
                assert!(mv(&[&to.join("src")], d.path(), Conflict::KeepBoth).errors.is_empty());
            }
        }
    }
}

#[test]
fn leaving_out_one_file_goes_on_with_the_next() {
    let d = setup();
    let Some(shm) = elsewhere(d.path()) else { return };
    let big = d.path().join("big");
    fs::write(&big, vec![1u8; 80 << 20]).unwrap();
    let small = put(&d.path().join("small"), "2");
    let p = Progress::default();
    p.skip.store(true, Relaxed);
    let o = ops::run(
        Op::Move { items: vec![big.clone(), small], to: shm.path().into(), conflict: Conflict::KeepBoth },
        &p,
        false,
    );
    assert_eq!(names(shm.path()), ["small"], "{:?}", o.errors);
    assert!(big.exists());
}
