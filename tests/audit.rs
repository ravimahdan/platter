//! What the independent verification found (the numbers are those of
//! `NEW_DEFECTS_AND_REGRESSIONS.md`). Most of it has one cause: a path was taken
//! for the item that once was there. So here somebody else is always at work in
//! the same folders, at the worst moment.

use std::fs;
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use platter::core::archive::{Format, Level, pack::Making};
use platter::core::ops::{self, Choice, Conflict, Op, Outcome, Progress, Question, Reply};
use platter::core::{files, trash, unfinished};

mod common;
use common::*;

fn answer(choice: Choice) -> Reply {
    Reply::Clash { choice, all: false }
}

/// Everything below a folder with what is in it, to compare before and after.
fn all(d: &Path) -> Vec<(PathBuf, String)> {
    fn go(d: &Path, top: &Path, v: &mut Vec<(PathBuf, String)>) {
        for e in fs::read_dir(d).unwrap().flatten() {
            let (p, t) = (e.path(), e.file_type().unwrap());
            let what = if t.is_symlink() {
                format!("-> {}", fs::read_link(&p).unwrap().display())
            } else if t.is_dir() {
                go(&p, top, v);
                "/".into()
            } else {
                String::from_utf8_lossy(&fs::read(&p).unwrap()).into_owned()
            };
            v.push((p.strip_prefix(top).unwrap().into(), what));
        }
    }
    let mut v = Vec::new();
    go(d, d, &mut v);
    v.sort();
    v
}

/// Write new contents of the same length and put the old date back.
fn edit_unseen(p: &Path, new: &str) {
    let m = fs::metadata(p).unwrap();
    assert_eq!(m.len(), new.len() as u64);
    fs::write(p, new).unwrap();
    fs::File::options().write(true).open(p).unwrap().set_modified(m.modified().unwrap()).unwrap();
    assert_eq!(fs::metadata(p).unwrap().modified().unwrap(), m.modified().unwrap());
}

/// Move `first` and `second` to another drive, where `second` is taken. While
/// that is asked, `first` has been copied already, and `f` does something.
fn while_asked(
    first: &Path,
    f: impl FnMut(&Path, &Path) + Send + 'static,
    to: &Path,
    second: &Path,
) -> (Outcome, PathBuf) {
    put(&to.join(second.file_name().unwrap()), "in the way");
    let (a, copy) = (first.to_path_buf(), to.join(first.file_name().unwrap()));
    let (a2, copy2, mut f) = (a.clone(), copy.clone(), f);
    let op = Op::Move { items: vec![a, second.into()], to: to.into(), conflict: Conflict::Ask };
    let o = asked(op, move |_| {
        assert!(copy2.exists() && a2.exists(), "the copy is there and the original still is");
        f(&a2, &copy2);
        answer(Choice::Skip)
    });
    (o, copy)
}

// --------------------------------------------------- B03, B04: moving away

#[test]
fn b03_the_original_stays_if_its_copy_is_gone_or_edited() {
    type Change = fn(&Path);
    let changes: [(&str, Change); 5] = [
        ("gone", |c| fs::remove_file(c).unwrap()),
        ("edited", |c| fs::write(c, "NEW").unwrap()),
        ("edited unseen", |c| edit_unseen(c, "original")),
        ("replaced", |c| {
            fs::remove_file(c).unwrap();
            fs::write(c, "somebody else's").unwrap();
        }),
        ("a folder", |c| {
            fs::remove_file(c).unwrap();
            fs::create_dir(c).unwrap();
        }),
    ];
    for (what, change) in changes {
        let d = setup();
        let Some(shm) = elsewhere(d.path()) else { return };
        let a = put(&d.path().join("a"), "ORIGINAL");
        let b = put(&d.path().join("b"), "2");
        let (o, _) = while_asked(&a, move |_, c| change(c), shm.path(), &b);
        assert!(a.exists(), "{what}: the only good version was removed");
        assert_eq!(text(&a), "ORIGINAL", "{what}");
        assert!(o.errors.iter().any(|e| e.0 == a), "{what}: nobody was told: {:?}", o.errors);

        // The same deep inside a folder.
        let d = setup();
        let shm = elsewhere(d.path()).unwrap();
        let dir = d.path().join("dir");
        let deep = put(&dir.join("x/y/a"), "ORIGINAL");
        put(&dir.join("other"), "1");
        let b = put(&d.path().join("b"), "2");
        let (o, _) = while_asked(&dir, move |_, c| change(&c.join("x/y/a")), shm.path(), &b);
        assert!(deep.exists(), "{what}: lost inside a folder");
        assert_eq!(text(&deep), "ORIGINAL", "{what}");
        assert!(!o.errors.is_empty(), "{what}");
        // Taking it back must not take away what is only there now.
        if let Some(u) = o.undo {
            go(Op::Undo(u));
        }
        assert_eq!(text(&deep), "ORIGINAL", "{what}: lost by Undo");
        assert_eq!(text(dir.join("other")), "1", "{what}: lost by Undo");
    }
}

#[test]
fn b03_an_empty_folder_and_a_link_count_as_well() {
    let d = setup();
    let Some(shm) = elsewhere(d.path()) else { return };
    let dir = d.path().join("dir");
    fs::create_dir_all(dir.join("empty")).unwrap();
    symlink("somewhere", dir.join("link")).unwrap();
    let b = put(&d.path().join("b"), "2");
    let (o, _) = while_asked(
        &dir,
        |_, c| {
            fs::remove_dir(c.join("empty")).unwrap();
            fs::remove_file(c.join("link")).unwrap();
        },
        shm.path(),
        &b,
    );
    assert!(dir.join("empty").is_dir() && dir.join("link").is_symlink(), "{:?}", o.errors);
    assert!(!o.errors.is_empty());
}

#[test]
fn b04_an_edit_that_kept_the_date_is_not_lost() {
    let d = setup();
    let Some(shm) = elsewhere(d.path()) else { return };
    let a = put(&d.path().join("a"), "ORIGINAL");
    let b = put(&d.path().join("b"), "2");
    let (o, copy) = while_asked(&a, |a, _| edit_unseen(a, "NEW-DATA"), shm.path(), &b);
    assert!(a.exists(), "the newest version is lost");
    assert_eq!((text(&a), text(&copy)), ("NEW-DATA".into(), "ORIGINAL".into()));
    assert!(o.errors.iter().any(|e| e.0 == a), "{:?}", o.errors);
}

/// Removing one name of a file changes the file as far as the system is
/// concerned. That must not be mistaken for somebody's edit.
#[test]
fn b04_files_with_several_names_still_move() {
    let d = setup();
    let Some(shm) = elsewhere(d.path()) else { return };
    let dir = d.path().join("dir");
    let one = put(&dir.join("1"), "same");
    for n in ["2", "3", "sub/4"] {
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::hard_link(&one, dir.join(n)).unwrap();
    }
    let o = mv(&[&dir], shm.path(), Conflict::Ask);
    assert!(o.errors.is_empty(), "{:?}", o.errors);
    assert!(!dir.exists());
    assert_eq!(text(shm.path().join("dir/sub/4")), "same");
}

// ------------------------------------------- B05, B06: names of our own

/// Names this app may use for something unfinished, all taken by others.
fn occupy(name: impl Fn(u32) -> PathBuf, what: &str) -> Vec<PathBuf> {
    (0..600)
        .map(|n| {
            let p = name(n);
            match what {
                "file" => drop(put(&p, "UNRELATED")),
                "link" => symlink("UNRELATED", &p).unwrap(),
                _ => drop(put(&p.join("in"), "UNRELATED")),
            }
            p
        })
        .collect()
}

#[test]
fn b05_what_others_have_under_such_a_name_is_left_alone() {
    let me = std::process::id();
    for what in ["file", "link", "folder"] {
        for producer in ["copy", "copy a folder", "copy a link", "pack", "unpack", "settings"] {
            let d = setup();
            let to = d.path().join("to");
            fs::create_dir(&to).unwrap();
            let a = put(&d.path().join("a"), "one");
            let dir = d.path().join("dir");
            put(&dir.join("in"), "two");
            let link = d.path().join("link");
            symlink("a", &link).unwrap();
            let zip = d.path().join("dir.zip");
            assert!(go(pack(&dir, &zip)).errors.is_empty());
            let part = |n| to.join(format!(".platter-{me}-{n}.part"));
            let cfg = |n| to.join(format!(".cfg.{me}-{n}.new"));
            occupy(part, what);
            occupy(cfg, what);
            let before = all(&to);
            match producer {
                "copy" => drop(copy(&[&a], &to, Conflict::KeepBoth)),
                "copy a folder" => drop(copy(&[&dir], &to, Conflict::KeepBoth)),
                "copy a link" => drop(copy(&[&link], &to, Conflict::KeepBoth)),
                "pack" => drop(go(pack(&a, &to.join("out.zip")))),
                "unpack" => {
                    drop(go(Op::Unpack { items: vec![zip.clone()], to: to.clone(), own_folder: true }));
                }
                _ => drop(files::write(&to.join("cfg"), b"new")),
            }
            let after = all(&to);
            let lost: Vec<_> = before.iter().filter(|b| !after.contains(b)).collect();
            assert!(lost.is_empty(), "{producer}, {what}: {} of others are gone, such as {:?}", lost.len(), lost[0].0);
        }
    }
}

fn pack(item: &Path, to: &Path) -> Op {
    Op::Pack(Making {
        items: vec![item.into()],
        to: to.into(),
        format: Format::Zip,
        level: Level::Fast,
        password: None,
    })
}

/// The part of the tests that runs in a process of its own, to be killed.
/// Does nothing when it is run like the others.
#[test]
fn worker() {
    let Some(to) = std::env::var_os("PLATTER_TEST_COPY_TO") else { return };
    let from = PathBuf::from(std::env::var_os("PLATTER_TEST_COPY_FROM").unwrap());
    let p = Arc::new(Progress::default());
    let q = p.clone();
    std::thread::spawn(move || {
        if !reached(&q, bytes(1)) {
            return;
        }
        q.pause.store(true, Relaxed);
        // Time for the copy to come to rest.
        std::thread::sleep(Duration::from_millis(100));
        println!("ready");
        std::io::stdout().flush().unwrap();
    });
    let o = ops::run(Op::Copy { items: vec![from], to: to.into(), conflict: Conflict::Ask }, &p, false);
    println!("it ended: {:?}", o.errors);
}

/// Start copying in another process and kill it in the middle.
fn killed_copy(from: &Path, to: &Path) {
    use std::io::BufRead;
    let mut c = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["worker", "--exact", "--nocapture", "--test-threads=1"])
        .env("PLATTER_TEST_COPY_FROM", from)
        .env("PLATTER_TEST_COPY_TO", to)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let out = std::io::BufReader::new(c.stdout.take().unwrap());
    let mut said = String::new();
    let ready = out.lines().map_while(Result::ok).any(|l| {
        said += &(l + "\n");
        said.contains("ready")
    });
    c.kill().unwrap();
    c.wait().unwrap();
    assert!(ready, "the worker never got to the middle: {said}");
}

/// Cleaning up looks at everything unfinished, so one after the other.
static CLEANING: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn b06_a_restart_removes_only_what_was_really_left_behind() {
    let _one = CLEANING.lock().unwrap_or_else(|e| e.into_inner());
    let d = setup();
    let from = d.path().join("big");
    fs::write(&from, vec![7u8; 64 << 20]).unwrap();
    let to = d.path().join("to");
    fs::create_dir(&to).unwrap();
    killed_copy(&from, &to);
    let left = names(&to);
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].starts_with(".platter-") && left[0].ends_with(".part"), "{left:?}");
    // Others have files that look the same, from the same process even.
    let pid = left[0].split('-').nth(1).unwrap();
    let mut keep = vec![
        format!(".platter-{pid}-99.part"),
        format!(".platter-{pid}-0123456789abcdef.part"),
        format!(".platter-{pid}-7.part"),
        "mine.txt".into(),
    ];
    keep.retain(|k| *k != left[0]);
    for k in &keep {
        put(&to.join(k), "somebody's");
    }
    assert_eq!(unfinished::clean(), 1);
    keep.sort();
    assert_eq!(names(&to), keep);
    assert_eq!(unfinished::clean(), 0, "once is enough");
    assert_eq!(names(&to), keep);
}

#[test]
fn b06_somebody_else_has_put_something_in_its_place() {
    let _one = CLEANING.lock().unwrap_or_else(|e| e.into_inner());
    for with in ["file", "folder", "link"] {
        let d = setup();
        let from = d.path().join("big");
        fs::write(&from, vec![7u8; 64 << 20]).unwrap();
        let to = d.path().join("to");
        fs::create_dir(&to).unwrap();
        killed_copy(&from, &to);
        let left = to.join(&names(&to)[0]);
        fs::rename(&left, to.join("moved away")).unwrap();
        match with {
            "file" => drop(put(&left, "somebody's")),
            "folder" => drop(put(&left.join("in"), "somebody's")),
            _ => symlink("somebody's", &left).unwrap(),
        }
        let before = names(&to);
        unfinished::clean();
        assert_eq!(names(&to), before, "{with}");
        if with == "folder" {
            assert_eq!(text(left.join("in")), "somebody's");
        }
    }
}

// ------------------------------------------------------------- B07: restoring

/// A Trash as on another drive, with one item in it.
fn drive_with_trash(top: &Path, path: &str) -> PathBuf {
    let name = Path::new(path).file_name().unwrap().to_str().unwrap();
    let t = top.join(".Trash-1000");
    fs::create_dir_all(t.join("info")).unwrap();
    fs::write(
        t.join(format!("info/{name}.trashinfo")),
        format!("[Trash Info]\nPath={path}\nDeletionDate=2026-01-01T00:00:00\n"),
    )
    .unwrap();
    put(&t.join("files").join(name), "photo")
}

#[test]
fn b07_restoring_never_leaves_the_drive() {
    let d = setup();
    let mut outside: Vec<Far> = vec![tempfile::tempdir().unwrap().into()];
    outside.extend(elsewhere(d.path()));
    for (k, out) in outside.iter().enumerate() {
        for path in ["photos/one", "photos/sub/two", "photos/a/b/c/three"] {
            let top = d.path().join(format!("{k}{}", path.replace('/', "-")));
            let now = drive_with_trash(&top, path);
            symlink(out.path(), top.join("photos")).unwrap();
            let o = go(Op::Restore { items: vec![now.clone()], conflict: Conflict::Ask });
            assert_eq!(names(out.path()), Vec::<String>::new(), "{path}: something was made outside");
            assert!(now.exists(), "{path}: it left the Trash");
            assert_eq!(o.errors.len(), 1, "{path}");
            assert!(o.again.is_some() && trash::info(&now).is_some());
        }
    }
}

#[test]
fn b07_a_link_that_stays_on_the_drive_is_fine() {
    let d = setup();
    let now = drive_with_trash(d.path(), "photos/sub/two");
    fs::create_dir(d.path().join("pictures")).unwrap();
    symlink("pictures", d.path().join("photos")).unwrap();
    let o = go(Op::Restore { items: vec![now], conflict: Conflict::Ask });
    assert!(o.errors.is_empty(), "{:?}", o.errors);
    assert_eq!(text(d.path().join("pictures/sub/two")), "photo");
}

#[test]
fn b07_the_place_at_home_has_become_a_link() {
    let d = setup();
    let out = tempfile::tempdir().unwrap();
    let f = put(&d.path().join("docs/sub/two"), "2");
    let o = go(Op::Trash(vec![f.clone()]));
    let now = o.undo.as_ref().unwrap().trashed[0].now.clone();
    fs::remove_dir_all(d.path().join("docs")).unwrap();
    symlink(out.path(), d.path().join("docs")).unwrap();
    for undo in [false, true] {
        let r = if undo {
            go(Op::Undo(o.undo.clone().unwrap()))
        } else {
            go(Op::Restore { items: vec![now.clone()], conflict: Conflict::Ask })
        };
        assert_eq!(names(out.path()), Vec::<String>::new(), "something was made elsewhere ({undo})");
        assert!(now.exists() && r.errors.len() == 1, "{undo}: {:?}", r.errors);
    }
    // As soon as the folder is one again, it works.
    fs::remove_file(d.path().join("docs")).unwrap();
    let r = go(Op::Restore { items: vec![now], conflict: Conflict::Ask });
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(text(&f), "2");
}

/// Many people have their Documents on another partition or folder, with a link
/// to it. What is trashed through the link comes back all the same.
#[test]
fn b07_a_link_that_has_always_been_there() {
    let d = setup();
    fs::create_dir(d.path().join("real")).unwrap();
    symlink("real", d.path().join("docs")).unwrap();
    let f = put(&d.path().join("docs/sub/two"), "2");
    let o = go(Op::Trash(vec![f.clone()]));
    fs::remove_dir(d.path().join("real/sub")).unwrap();
    let now = o.undo.unwrap().trashed[0].now.clone();
    let r = go(Op::Restore { items: vec![now], conflict: Conflict::Ask });
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(text(&f), "2");
}

// ------------------------------------------------- B08, B18: replacing

/// Whether an item with these contents is in the Trash.
fn in_trash(t: &str) -> bool {
    let l = trash::list(&[trash::home_trash()]);
    (0..l.entries.len()).any(|i| fs::read_to_string(l.path_of(i)).is_ok_and(|x| x == t))
}

#[test]
fn b08_replace_is_about_the_item_that_was_shown() {
    for moving in [false, true] {
        for all in [false, true] {
            let d = setup();
            let a = put(&d.path().join("from/item"), "incoming");
            let other = put(&d.path().join("from/other"), "incoming 2");
            let to = d.path().join("to");
            let b = put(&to.join("item"), "shown");
            put(&to.join("other"), "old 2");
            let foreign = format!("FOREIGN {moving} {all}");
            let (b2, f2, mut n) = (b.clone(), foreign.clone(), 0);
            let (items, conflict) = (vec![a.clone(), other], Conflict::Ask);
            let op = if moving {
                Op::Move { items, to: to.clone(), conflict }
            } else {
                Op::Copy { items, to: to.clone(), conflict }
            };
            let o = asked(op, move |q| {
                n += 1;
                let Question::Clash(c) = q else { panic!() };
                if n == 1 {
                    fs::rename(&b2, b2.with_file_name("put aside")).unwrap();
                    fs::write(&b2, &f2).unwrap();
                    return Reply::Clash { choice: Choice::Replace, all };
                }
                // Asked again, now about what is really there.
                if c.existing.path == b2 {
                    assert_eq!(c.existing.size, f2.len() as u64);
                }
                answer(Choice::Skip)
            });
            assert_eq!(text(&b), foreign, "{moving} {all}: replaced without a question: {:?}", o.errors);
            assert!(!in_trash(&foreign), "{moving} {all}");
            assert_eq!(text(to.join("put aside")), "shown");
            assert_eq!(text(&a), "incoming");
        }
    }
}

/// The large ones one after the other, so that a small drive is enough.
static ROOM: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The copy takes a while. What comes to its place meanwhile was not meant.
#[test]
fn b08_something_new_while_the_copy_was_made() {
    let _one = ROOM.lock().unwrap_or_else(|e| e.into_inner());
    let d = setup();
    let Some(shm) = elsewhere(d.path()) else { return };
    let big = d.path().join("big");
    fs::write(&big, vec![7u8; 200 << 20]).unwrap();
    let at = put(&shm.path().join("big"), "shown");
    for conflict in [Conflict::Ask, Conflict::Replace] {
        let p = Progress::default();
        if conflict == Conflict::Ask {
            *p.answers.lock().unwrap() = Some(Box::new(|_| answer(Choice::Replace)));
        }
        let op = Op::Copy { items: vec![big.clone()], to: shm.path().into(), conflict };
        let o = in_the_middle(op, &p, bytes(1), || {
            let new = at.with_file_name("new");
            fs::write(&new, "UNRELATED while copying").unwrap();
            fs::rename(new, &at).unwrap();
        });
        assert_eq!(fs::metadata(&at).unwrap().len(), 23, "{conflict:?}: replaced without a question");
        assert_eq!(text(&at), "UNRELATED while copying");
        assert!(!in_trash("UNRELATED while copying"));
        assert_eq!(o.errors.len(), 1, "{:?}", o.errors);
        assert!(o.again.is_some(), "can be tried again, which asks again");
        no_leftovers(shm.path());
        put(&at, "shown");
    }
}

#[test]
fn b08_restoring_asks_again_as_well() {
    let d = setup();
    let f = put(&d.path().join("f"), "trashed");
    let o = go(Op::Trash(vec![f.clone()]));
    let now = o.undo.unwrap().trashed[0].now.clone();
    put(&f, "shown");
    let (g, mut n) = (f.clone(), 0);
    asked(Op::Restore { items: vec![now.clone()], conflict: Conflict::Ask }, move |_| {
        n += 1;
        if n > 1 {
            return answer(Choice::Skip);
        }
        fs::rename(&g, g.with_file_name("aside")).unwrap();
        fs::write(&g, "UNRELATED at restore").unwrap();
        answer(Choice::Replace)
    });
    assert_eq!(text(&f), "UNRELATED at restore");
    assert!(now.exists() && !in_trash("UNRELATED at restore"));
}

// ----------------------------------------------------------------- B09: Undo

/// Put something else where `p` is.
fn swap(p: &Path) {
    let n = format!("{} moved by its owner", p.file_name().unwrap().to_str().unwrap());
    fs::rename(p, p.with_file_name(n)).unwrap();
    fs::write(p, "UNRELATED").unwrap();
}

#[test]
fn b09_undo_leaves_alone_what_it_has_not_made() {
    for what in ["copy", "move", "far", "new file", "new folder", "rename", "rename many", "link", "pack", "unpack"] {
        let d = setup();
        let shm = elsewhere(d.path());
        let a = put(&d.path().join("from/a"), "1");
        let to = d.path().join("to");
        fs::create_dir(&to).unwrap();
        let zip = d.path().join("z.zip");
        assert!(go(pack(&a, &zip)).errors.is_empty());
        let (undo, made) = match what {
            "copy" => (copy(&[&a], &to, Conflict::Ask).undo, to.join("a")),
            "move" => (mv(&[&a], &to, Conflict::Ask).undo, to.join("a")),
            "far" => {
                let Some(shm) = &shm else { continue };
                (mv(&[&a], shm.path(), Conflict::Ask).undo, shm.path().join("a"))
            }
            "new file" => (Some(ops::create(&to, "n", false, b"", false).unwrap().1), to.join("n")),
            "new folder" => (Some(ops::create_free(&to, "n", true, b"", false).unwrap().1), to.join("n")),
            "rename" => (Some(ops::rename(&a, "b").unwrap()), a.with_file_name("b")),
            "rename many" => (Some(ops::rename_many(&[(a.clone(), "b".into())]).unwrap()), a.with_file_name("b")),
            "link" => (go(Op::Link { items: vec![a.clone()], to: to.clone() }).undo, to.join("a")),
            "pack" => (go(pack(&a, &to.join("p.zip"))).undo, to.join("p.zip")),
            _ => (go(Op::Unpack { items: vec![zip], to: to.clone(), own_folder: true }).undo, to.join("z")),
        };
        let undo = undo.unwrap();
        swap(&made);
        let o = go(Op::Undo(undo));
        assert!(made.is_file(), "{what}: took away what somebody else has made");
        assert_eq!(text(&made), "UNRELATED", "{what}");
        assert!(!in_trash("UNRELATED"), "{what}");
        assert_eq!(o.errors.len(), 1, "{what}: {:?}", o.errors);
        assert_eq!(o.errors[0].0, made, "{what}");
    }
}

/// Undo is still for people who have changed what they made.
#[test]
fn b09_an_edited_copy_is_still_the_copy() {
    let d = setup();
    let a = put(&d.path().join("a"), "1");
    let to = d.path().join("to");
    fs::create_dir(&to).unwrap();
    let o = copy(&[&a], &to, Conflict::Ask);
    fs::write(to.join("a"), "edited since").unwrap();
    assert!(undo(o).errors.is_empty());
    assert_eq!(names(&to), Vec::<String>::new());
    assert!(in_trash("edited since"));
    let o = mv(&[&a], &to, Conflict::Ask);
    fs::write(to.join("a"), "edited").unwrap();
    assert!(undo(o).errors.is_empty());
    assert_eq!(text(&a), "edited");
}

#[test]
fn b09_the_folder_it_was_in_has_become_a_link() {
    let d = setup();
    let out = tempfile::tempdir().unwrap();
    let a = put(&d.path().join("from/sub/a"), "1");
    let to = d.path().join("to");
    fs::create_dir(&to).unwrap();
    let o = mv(&[&a], &to, Conflict::Ask);
    fs::remove_dir_all(d.path().join("from")).unwrap();
    symlink(out.path(), d.path().join("from")).unwrap();
    let u = undo(o);
    assert_eq!(names(out.path()), Vec::<String>::new());
    assert_eq!(text(to.join("a")), "1");
    assert_eq!(u.errors.len(), 1, "{:?}", u.errors);
}

#[test]
fn b09_permissions_go_back_only_to_the_same_item() {
    let d = setup();
    let root = d.path().join("root");
    let f = put(&root.join("f"), "1");
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(&f, fs::Permissions::from_mode(0o666)).unwrap();
    let o = go(Op::Access { root: root.clone() });
    swap(&f);
    fs::set_permissions(&f, fs::Permissions::from_mode(0o640)).unwrap();
    let u = undo(o);
    assert_eq!(fs::metadata(&f).unwrap().mode() & 0o777, 0o640);
    assert_eq!(u.errors.len(), 1);
}

// ---------------------------------------------- B13, B23: putting together

#[test]
fn b13_what_is_left_of_a_merged_folder_is_said() {
    // Something new comes in while a question is open.
    let d = setup();
    let from = d.path().join("x");
    put(&from.join("a"), "moved");
    let to = d.path().join("to");
    put(&to.join("x/a"), "old");
    let f = from.clone();
    let op = Op::Move { items: vec![from.clone()], to: to.clone(), conflict: Conflict::Ask };
    let o = asked(op.clone(), move |q| {
        let Question::Clash(c) = q else { panic!() };
        if c.incoming.path == f {
            return answer(Choice::Merge);
        }
        put(&f.join("added"), "new");
        answer(Choice::KeepBoth)
    });
    assert_eq!(text(from.join("added")), "new");
    assert!(o.errors.iter().any(|e| e.0 == from), "{:?}", o.errors);

    // Left out on purpose: no error.
    let d = setup();
    let from = d.path().join("x");
    put(&from.join("a"), "1");
    let to = d.path().join("to");
    put(&to.join("x/a"), "old");
    let f = from.clone();
    let op = Op::Move { items: vec![from.clone()], to: to.clone(), conflict: Conflict::Ask };
    let o = asked(op, move |q| {
        let Question::Clash(c) = q else { panic!() };
        answer(if c.incoming.path == f { Choice::Merge } else { Choice::Skip })
    });
    assert!(o.errors.is_empty() && from.join("a").exists(), "{:?}", o.errors);
    assert_eq!(o.skipped, 1);

    // The folder it is in does not let it go.
    if rustix::process::geteuid().is_root() {
        return;
    }
    let d = setup();
    let from = d.path().join("in/x");
    put(&from.join("a"), "1");
    let to = d.path().join("to");
    put(&to.join("x/old"), "old");
    let above = d.path().join("in");
    fs::set_permissions(&above, fs::Permissions::from_mode(0o555)).unwrap();
    let o = mv(&[&from], &to, Conflict::Merge);
    fs::set_permissions(&above, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(from.exists() && o.errors.iter().any(|e| e.0 == from), "{:?}", o.errors);
    assert_eq!(text(to.join("x/a")), "1");
    // Trying again clears it away.
    let r = asked(*o.again.expect("can be tried again"), |_| answer(Choice::Merge));
    assert!(r.errors.is_empty() && !from.exists(), "{:?}", r.errors);
}

/// Folders inside each other have to go from the innermost outwards.
#[test]
fn b13_merged_folders_inside_each_other_all_go() {
    for near in [true, false] {
        let d = setup();
        let far = elsewhere(d.path());
        let to = match (near, &far) {
            (true, _) => d.path().join("to"),
            (false, Some(f)) => f.path().join("to"),
            (false, None) => return,
        };
        let from = d.path().join("in/x");
        for n in ["a", "s/b", "s/t/c"] {
            put(&from.join(n), n);
            put(&to.join("x").join(n).with_file_name("old"), "old");
        }
        let o = mv(&[&from], &to, Conflict::Merge);
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert!(!from.exists(), "left behind: {:?}", names(&from));
        for n in ["a", "s/b", "s/t/c"] {
            assert_eq!(text(to.join("x").join(n)), n);
        }
        let o = undo(o);
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        for n in ["a", "s/b", "s/t/c"] {
            assert_eq!(text(from.join(n)), n);
            assert!(!to.join("x").join(n).exists());
        }
    }
}

/// Of what is gone at the old place, the copy is the only one. Undo must not
/// put it into the Trash.
#[test]
fn b03_undo_after_half_a_move_keeps_the_only_copy() {
    if rustix::process::geteuid().is_root() {
        return; // Nothing is forbidden to root.
    }
    let d = setup();
    let Some(far) = elsewhere(d.path()) else { return };
    let from = d.path().join("x");
    for n in ["a", "s/b", "z"] {
        put(&from.join(n), n);
    }
    let shut = |m| fs::set_permissions(from.join("s"), fs::Permissions::from_mode(m)).unwrap();
    shut(0o555);
    let mut o = mv(&[&from], far.path(), Conflict::Ask);
    shut(0o755);
    assert!(!o.errors.is_empty() && from.join("s/b").exists());
    assert!(!from.join("a").exists() && !from.join("z").exists());
    if o.undo.is_some() {
        o.errors.clear();
        undo(o);
    }
    for n in ["a", "z"] {
        assert!([&from, &far.path().join("x")].iter().any(|p| p.join(n).exists()), "{n} is only in the Trash");
    }
    fs::set_permissions(far.path().join("x/s"), fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn b23_an_empty_folder_that_was_merged_comes_back() {
    let d = setup();
    let from = d.path().join("A");
    fs::create_dir_all(from.join("inner")).unwrap();
    fs::set_permissions(&from, fs::Permissions::from_mode(0o750)).unwrap();
    let to = d.path().join("to");
    put(&to.join("A/inner/file"), "before");
    let o = mv(&[&from], &to, Conflict::Merge);
    assert!(o.errors.is_empty() && !from.exists(), "{:?}", o.errors);
    let u = undo(o);
    assert!(u.errors.is_empty(), "{:?}", u.errors);
    assert!(from.join("inner").is_dir());
    assert_eq!(fs::metadata(&from).unwrap().mode() & 0o777, 0o750);
    assert_eq!(text(to.join("A/inner/file")), "before");
    // With something in it as well.
    put(&from.join("inner/new"), "n");
    let o = mv(&[&from], &to, Conflict::Merge);
    assert!(o.errors.is_empty() && !from.exists());
    let u = undo(o);
    assert!(u.errors.is_empty(), "{:?}", u.errors);
    assert_eq!((text(from.join("inner/new")), names(&to.join("A/inner"))), ("n".into(), vec!["file".to_string()]));
}

// ------------------------------------------------------------ B15: TAR files

/// A TAR file of two files, and where the second begins.
fn a_tar(d: &Path) -> (Vec<u8>, usize) {
    let mut b = tar::Builder::new(Vec::new());
    for (n, c) in [("s/one", vec![1u8; 1500]), ("s/two", vec![2u8; 700])] {
        let p = d.join(n.replace('/', "-"));
        fs::write(&p, c).unwrap();
        b.append_path_with_name(&p, n).unwrap();
    }
    (b.into_inner().unwrap(), 512 + 1536)
}

#[test]
fn b15_a_tar_file_without_its_end() {
    let d = setup();
    let (whole, second) = a_tar(d.path());
    let end = second + 512 + 1024;
    assert_eq!(whole.len(), end + 1024);
    let get = |name: &str, bytes: &[u8]| {
        let a = d.path().join(format!("{name}.tar"));
        fs::write(&a, bytes).unwrap();
        let to = d.path().join(format!("{name}.d"));
        fs::create_dir(&to).unwrap();
        let o = go(Op::Unpack { items: vec![a.clone()], to: to.clone(), own_folder: false });
        assert_eq!(fs::read(&a).unwrap(), bytes, "the archive itself was changed");
        (o, to)
    };
    // Whole, also with only one of the two empty blocks, or with many more.
    for (name, n) in [("whole", end + 1024), ("one block", end + 512)] {
        let (o, to) = get(name, &whole[..n]);
        assert!(o.errors.is_empty(), "{name}: {:?}", o.errors);
        assert_eq!(names(&to.join("s")), ["one", "two"]);
    }
    let (o, _) = get("padded", &[&whole[..], &[0; 9216]].concat());
    assert!(o.errors.is_empty(), "{:?}", o.errors);
    // Cut between two files, in a file, and just before the end.
    for (name, n, inside) in [("between", second, 1), ("in a file", second + 700, 1), ("no end", end, 2)] {
        let (o, to) = get(name, &whole[..n]);
        assert_eq!(o.errors.len(), 1, "{name}: taken for complete");
        // What is there can be used, and the name says what it is.
        let dir = &o.results[0];
        assert!(dir.to_str().unwrap().contains("(incomplete)"), "{name}: {dir:?}");
        assert_eq!(names(&dir.join("s")).len(), inside, "{name}: {to:?}");
    }
    // Two put one after the other: only the first is read.
    let (o, _) = get("two in one", &[&whole[..], &whole[..]].concat());
    assert_eq!(o.errors.len(), 1, "the second one is not mentioned");
}

// ------------------------------------------ B17, B20: contents that change

/// Change a file as soon as the first bytes of it have been copied. `None` if it
/// was too late for that.
fn copy_while(f: &Path, to: &Path, moving: bool, change: impl FnOnce(&Path) + Send) -> Option<Outcome> {
    let (items, to, conflict) = (vec![f.to_path_buf()], to.to_path_buf(), Conflict::Replace);
    let op = if moving { Op::Move { items, to, conflict } } else { Op::Copy { items, to, conflict } };
    while_paused(op, &Progress::default(), bytes(1), || change(f))
}

/// A copy that fails before its first byte must not leave the test waiting for
/// that byte: it once did, for ever, when there was no room (N12).
#[test]
fn n12_a_job_that_never_gets_to_its_middle_ends_the_test() {
    let d = setup();
    let start = std::time::Instant::now();
    let r = std::panic::catch_unwind(|| copy_while(&d.path().join("gone"), d.path(), false, |_| unreachable!()));
    let said = r.expect_err("there was nothing to copy");
    let said = said.downcast_ref::<String>().expect("a message");
    assert!(said.contains("never got to its middle") && said.contains("gone"), "{said}");
    assert!(start.elapsed() < Duration::from_secs(20));
}

/// What a test leaves in the Trash of a drive that others use as well is taken
/// out again, and only that (N12: it filled the drive until nothing fitted).
#[test]
fn n12_only_what_the_test_has_put_in_a_shared_trash_is_taken_out() {
    let d = setup();
    let Some(shm) = elsewhere(d.path()) else { return };
    let Some(other) = elsewhere(d.path()) else { return };
    let at = |o: Outcome| o.undo.unwrap().trashed[0].now.clone();
    let a = at(go(Op::Trash(vec![put(&shm.path().join("sub/a"), "a")])));
    let b = at(go(Op::Trash(vec![put(&other.path().join("sub/a"), "b")])));
    assert!(a.starts_with("/dev/shm") && b.starts_with("/dev/shm"), "{a:?} {b:?}");
    drop(shm);
    assert!(!a.exists() && trash::info(&a).is_none());
    assert_eq!(text(&b), "b");
    assert!(trash::info(&b).is_some());
}

#[test]
fn b17_half_a_version_never_gets_the_real_name() {
    let _one = ROOM.lock().unwrap_or_else(|e| e.into_inner());
    type Change = fn(&Path);
    let changes: [(&str, Change); 4] = [
        ("cut", |f| fs::write(f, "new").unwrap()),
        ("grown", |f| fs::File::options().append(true).open(f).unwrap().write_all(b"more").unwrap()),
        ("rewritten", |f| {
            use std::os::unix::fs::FileExt;
            fs::File::options().write(true).open(f).unwrap().write_all_at(&[9; 4096], 0).unwrap()
        }),
        ("replaced", |f| {
            let n = f.with_file_name("n");
            fs::write(&n, "another").unwrap();
            fs::rename(n, f).unwrap();
        }),
    ];
    for (what, change) in changes {
        for moving in [false, true] {
            for taken in [false, true] {
                in_time(|| {
                    let d = setup();
                    let Some(shm) = elsewhere(d.path()) else { return Some(()) };
                    let f = d.path().join("log");
                    fs::write(&f, vec![1u8; 96 << 20]).unwrap();
                    let at = shm.path().join("log");
                    if taken {
                        put(&at, "there before");
                    }
                    let o = copy_while(&f, shm.path(), moving, change)?;
                    let id = format!("{what} {moving} {taken}");
                    if taken {
                        assert_eq!(fs::metadata(&at).unwrap().len(), 12, "{id}: replaced by half a version");
                        assert!(!in_trash("there before"), "{id}");
                    } else {
                        assert!(!at.exists(), "{id}: has its real name");
                    }
                    assert!(f.exists(), "{id}: the original is gone");
                    assert!(!o.errors.is_empty() && o.again.is_some(), "{id}: {:?}", o.errors);
                    no_leftovers(shm.path());
                    // What was kept says what it is, and can be taken back.
                    for n in names(shm.path()).iter().filter(|n| *n != "log") {
                        assert!(n.contains("(incomplete)"), "{id}: {n}");
                    }
                    if let Some(u) = o.undo {
                        assert!(go(Op::Undo(u)).errors.is_empty(), "{id}");
                        assert_eq!(names(shm.path()).len(), usize::from(taken), "{id}");
                    }
                    Some(())
                });
            }
        }
    }
}

#[test]
fn b17_inside_a_folder_as_well() {
    let _one = ROOM.lock().unwrap_or_else(|e| e.into_inner());
    let d = setup();
    let Some(shm) = elsewhere(d.path()) else { return };
    let dir = d.path().join("dir");
    let f = dir.join("log");
    put(&dir.join("other"), "1");
    fs::write(&f, vec![1u8; 200 << 20]).unwrap();
    let op = Op::Move { items: vec![dir.clone()], to: shm.path().into(), conflict: Conflict::Ask };
    // Past the small one, wherever it comes.
    let o = in_the_middle(op, &Progress::default(), bytes(8 << 20), || fs::write(&f, "new").unwrap());
    assert!(!shm.path().join("dir/log").exists(), "has its real name");
    assert_eq!((text(&f), text(dir.join("other"))), ("new".into(), "1".into()));
    assert_eq!(text(shm.path().join("dir/other")), "1");
    assert!(!o.errors.is_empty());
}

#[test]
fn b20_a_file_that_is_all_hole() {
    let d = setup();
    let mut places: Vec<Far> = vec![tempfile::tempdir().unwrap().into()];
    places.extend(elsewhere(d.path()));
    for (name, len, data) in
        [("holes", 60u64 << 20, None), ("tail", 60 << 20, Some(0)), ("late", 60 << 20, Some(40 << 20))]
    {
        use std::os::unix::fs::FileExt;
        let f = d.path().join(name);
        let g = fs::File::create(&f).unwrap();
        g.set_len(len).unwrap();
        if let Some(at) = data {
            g.write_all_at(b"data", at).unwrap();
        }
        g.sync_all().unwrap();
        for to in &places {
            let p = Progress::default();
            let op = Op::Copy { items: vec![f.clone()], to: to.path().into(), conflict: Conflict::KeepBoth };
            let o = ops::run(op, &p, false);
            assert!(o.errors.is_empty(), "{:?}", o.errors);
            let m = fs::metadata(&o.results[0]).unwrap();
            assert_eq!(m.len(), len);
            assert!(m.blocks() * 512 <= 1 << 20, "{name}: {} bytes in use", m.blocks() * 512);
            let (done, total) = (p.done_bytes.load(Relaxed), p.total_bytes.load(Relaxed));
            assert!(done <= total, "{name}: {done} of {total}");
            assert!(fs::read(&o.results[0]).unwrap() == fs::read(&f).unwrap(), "{name}");
        }
    }
}

// --------------------------------------------------------- B19: protection

#[test]
fn b19_the_home_folder_keeps_its_name() {
    let _d = setup();
    let home = home();
    let other = home.with_file_name("other");
    let above = home.parent().unwrap().to_path_buf();
    for what in ["one", "many", "above"] {
        let (p, name) = if what == "above" { (&above, "homes") } else { (&home, "other") };
        let bad = match what {
            "many" => ops::rename_many(&[(p.clone(), name.into())]).is_ok(),
            _ => ops::rename(p, name).is_ok(),
        };
        // Put it back at once, for the other tests.
        if bad {
            fs::rename(p.with_file_name(name), p).unwrap();
        }
        assert!(!bad, "{what}: it was renamed");
    }
    assert!(home.is_dir() && !other.exists());
    // A link to it is only a link.
    let l = _d.path().join("link");
    symlink(&home, &l).unwrap();
    ops::rename(&l, "link 2").unwrap();
    // And what is in it can be renamed as before.
    let f = put(&home.join("b19"), "1");
    ops::rename(&f, "b19 2").unwrap();
    fs::remove_file(home.join("b19 2")).unwrap();
}

// ----------------------------------------------- B02: deleting for good

/// Deleting takes away exactly what is named, also when names are odd.
#[test]
fn b02_a_folder_swapped_for_a_link_is_not_followed() {
    let d = setup();
    let keep = put(&d.path().join("keep/f"), "1");
    let l = d.path().join("l");
    symlink(d.path().join("keep"), &l).unwrap();
    assert!(go(Op::Delete(vec![l.clone()])).errors.is_empty());
    assert_eq!((text(&keep), l.is_symlink()), ("1".into(), false));
}
