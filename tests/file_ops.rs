//! The operations that could lose data, tried for real on temporary folders.
//! The Trash is redirected, so the user's own is never touched.

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

use platter::core::ops::{self, Conflict, Op, Progress};
use platter::core::trash;

mod common;
use common::*;

#[test]
fn copies_a_tree_with_links_modes_and_dates() {
    let d = setup();
    let src = d.path().join("src");
    put(&src.join("a/b/deep.txt"), "deep");
    let run = put(&src.join("run.sh"), "#!/bin/sh");
    fs::set_permissions(&run, fs::Permissions::from_mode(0o755)).unwrap();
    symlink("a/b/deep.txt", src.join("link")).unwrap();
    symlink("nowhere", src.join("broken")).unwrap();
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    fs::File::open(&run).unwrap().set_modified(old).unwrap();
    // A folder nobody may write to must still be filled, then protected.
    put(&src.join("locked/x"), "x");
    fs::set_permissions(src.join("locked"), fs::Permissions::from_mode(0o555)).unwrap();
    let to = d.path().join("to");
    fs::create_dir(&to).unwrap();

    let o = copy(&[&src], &to, Conflict::KeepBoth);
    assert!(o.errors.is_empty(), "{:?}", o.errors);
    assert_eq!(text(to.join("src/a/b/deep.txt")), "deep");
    assert_eq!(fs::read_link(to.join("src/link")).unwrap(), Path::new("a/b/deep.txt"));
    assert_eq!(fs::read_link(to.join("src/broken")).unwrap(), Path::new("nowhere"));
    let m = fs::metadata(to.join("src/run.sh")).unwrap();
    assert_eq!((m.mode() & 0o777, m.mtime()), (0o755, 1_000_000_000));
    assert_eq!(fs::metadata(to.join("src/locked")).unwrap().mode() & 0o777, 0o555);
    assert_eq!(names(&to), ["src"], "no temporary files are left");
    for p in [src.join("locked"), to.join("src/locked")] {
        fs::set_permissions(p, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn conflicts_never_lose_the_old_file() {
    let d = setup();
    let new = put(&d.path().join("from/report.pdf"), "new");
    let to = d.path().join("to");
    let old = put(&to.join("report.pdf"), "old");

    assert_eq!(ops::conflicts(std::slice::from_ref(&new), &to), [old.as_path()]);
    copy(&[&new], &to, Conflict::Skip);
    assert_eq!((text(&old), names(&to).len()), ("old".into(), 1));

    copy(&[&new], &to, Conflict::KeepBoth);
    assert_eq!(names(&to), ["report.pdf", "report_2.pdf"]);
    assert_eq!((text(&old), text(to.join("report_2.pdf"))), ("old".into(), "new".into()));

    let o = copy(&[&new], &to, Conflict::Replace);
    assert_eq!(text(&old), "new");
    let kept = &o.undo.as_ref().unwrap().trashed[0];
    assert_eq!(text(&kept.now), "old", "the replaced file is in the Trash");

    let u = undo(o);
    assert!(u.errors.is_empty(), "{:?}", u.errors);
    assert_eq!(text(&old), "old", "undo brings it back");
}

#[test]
fn replacing_a_folder_does_not_mix_the_two() {
    let d = setup();
    let from = d.path().join("from/pics");
    put(&from.join("new.jpg"), "n");
    let to = d.path().join("to");
    put(&to.join("pics/old.jpg"), "o");
    let o = mv(&[&from], &to, Conflict::Replace);
    assert_eq!(names(&to.join("pics")), ["new.jpg"]);
    assert!(!from.exists());
    undo(o);
    assert_eq!(names(&to.join("pics")), ["old.jpg"]);
    assert_eq!(names(&from), ["new.jpg"]);
}

#[test]
fn copying_onto_itself_makes_a_duplicate() {
    let d = setup();
    let a = put(&d.path().join("a.tar.gz"), "1");
    for _ in 0..2 {
        assert!(copy(&[&a], d.path(), Conflict::Replace).errors.is_empty());
    }
    assert_eq!(names(d.path()), ["a.tar.gz", "a_2.tar.gz", "a_3.tar.gz"]);
    assert_eq!(text(&a), "1");
    let o = mv(&[&a], d.path(), Conflict::Replace);
    assert!(o.errors.is_empty() && o.undo.is_none() && a.exists(), "moving to the same place does nothing");
}

#[test]
fn a_folder_cannot_go_inside_itself() {
    let d = setup();
    let a = d.path().join("a");
    put(&a.join("b/file"), "x");
    symlink(a.join("b"), d.path().join("side-door")).unwrap();
    for to in [a.clone(), a.join("b"), d.path().join("side-door")] {
        for o in [mv(&[&a], &to, Conflict::KeepBoth), copy(&[&a], &to, Conflict::KeepBoth)] {
            assert_eq!(o.errors.len(), 1, "into {to:?}");
        }
    }
    assert_eq!(names(&a), ["b"]);
    assert_eq!(names(&a.join("b")), ["file"]);
}

#[test]
fn moving_between_drives_and_back() {
    let d = setup();
    let Some(other) = elsewhere(d.path()) else { return };
    let src = d.path().join("album");
    put(&src.join("one/1.txt"), "1");
    symlink("one", src.join("s")).unwrap();
    let o = mv(&[&src], other.path(), Conflict::KeepBoth);
    assert!(o.errors.is_empty(), "{:?}", o.errors);
    assert!(!src.exists());
    assert_eq!(text(other.path().join("album/s/1.txt")), "1");
    let u = undo(o);
    assert!(u.errors.is_empty(), "{:?}", u.errors);
    assert_eq!(text(src.join("one/1.txt")), "1");
    assert!(names(other.path()).is_empty());
}

#[test]
fn a_failed_move_keeps_the_original() {
    if rustix::process::geteuid().is_root() {
        return; // Root can read everything.
    }
    let d = setup();
    let Some(other) = elsewhere(d.path()) else { return };
    let src = d.path().join("mixed");
    put(&src.join("ok"), "ok");
    let secret = put(&src.join("secret"), "s");
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
    let o = mv(&[&src], other.path(), Conflict::KeepBoth);
    // The file that could not be read, and that the folder was kept for it.
    let about: Vec<_> = o.errors.iter().map(|e| e.0.clone()).collect();
    assert!(about.len() == 2 && about.contains(&secret) && about.contains(&src), "{:?}", o.errors);
    assert_eq!(names(&src), ["ok", "secret"], "nothing was removed from the source");
    assert_eq!(text(other.path().join("mixed/ok")), "ok");
}

#[test]
fn cancelling_leaves_nothing_behind() {
    let d = setup();
    let Some(other) = elsewhere(d.path()) else { return };
    let big = d.path().join("big");
    fs::write(&big, vec![7u8; 96 << 20]).unwrap();
    let p = Progress::default();
    let over = std::sync::atomic::AtomicBool::new(false);
    let o = std::thread::scope(|s| {
        s.spawn(|| {
            while p.done_bytes.load(Relaxed) == 0 && !over.load(Relaxed) {
                std::hint::spin_loop();
            }
            p.cancel.store(true, Relaxed);
        });
        let to = other.path().into();
        let o = ops::run(Op::Move { items: vec![big.clone()], to, conflict: Conflict::KeepBoth }, &p, false);
        over.store(true, Relaxed);
        o
    });
    assert!(o.cancelled, "{:?}", o.errors);
    assert!(names(other.path()).is_empty(), "no partial file");
    assert_eq!(fs::metadata(&big).unwrap().len(), 96 << 20);
}

/// Stopped while the originals are compared with their copies. Little is
/// finished, as if it had been stopped a moment later. Of much, the copy goes
/// again, as if it had been stopped before.
#[test]
fn stopping_at_the_very_end() {
    use platter::core::ops::Phase;
    for (size, count) in [(40 << 20, 1), (40 << 20, 3), (300 << 20, 1), (100 << 20, 3)] {
        let d = setup();
        // From the drive in memory, so that it does not take long.
        let Some(other) = elsewhere(d.path()) else { return };
        let from = other.path().join("from");
        fs::create_dir(&from).unwrap();
        for i in 0..count {
            // A gap mostly, which is compared like all the rest.
            let f = fs::File::create(from.join(format!("{i}"))).unwrap();
            f.set_len(size).unwrap();
        }
        let item = if count == 1 { from.join("0") } else { from.clone() };
        let p = Progress::default();
        let op = Op::Move { items: vec![item.clone()], to: d.path().into(), conflict: Conflict::Ask };
        let there = |p: &Progress| p.phase() == Phase::Checking;
        let o = in_the_middle(op, &p, there, || p.cancel.store(true, Relaxed));
        let id = format!("{count} of {size}");
        let copy = d.path().join(item.file_name().unwrap());
        assert!(copy.exists() != item.exists(), "{id}: {:?}", o.errors);
        if size * count <= 256 << 20 {
            assert!(!o.cancelled && o.errors.is_empty() && !item.exists(), "{id}: {:?}", o.errors);
        } else if item.exists() {
            assert!(o.cancelled && o.errors.is_empty() && o.results.is_empty(), "{id}: {:?}", o.errors);
            assert!((0..count).all(|i| count == 1 || from.join(format!("{i}")).exists()), "{id}: only a part of it");
        }
        no_leftovers(d.path());
        no_leftovers(other.path());
    }
}

/// The same, but by then somebody has done something to one of the two, or the copy
/// has replaced something. Then nothing is taken away.
#[test]
fn stopping_at_the_very_end_takes_nothing_from_others() {
    use platter::core::ops::Phase;
    use std::io::Write;
    for (many, what) in [(false, "copy"), (true, "copy"), (false, "original"), (true, "original"), (true, "added")] {
        let d = setup();
        let Some(other) = elsewhere(d.path()) else { return };
        let from = other.path().join("from");
        fs::create_dir(&from).unwrap();
        for n in ["a", "b"] {
            fs::File::create(from.join(n)).unwrap().set_len(200 << 20).unwrap();
        }
        fs::File::create(other.path().join("one")).unwrap().set_len(300 << 20).unwrap();
        let item = if many { from.clone() } else { other.path().join("one") };
        let copy = d.path().join(item.file_name().unwrap());
        let file = |top: &Path| if many { top.join("b") } else { top.to_path_buf() };
        let p = Progress::default();
        let op = Op::Move { items: vec![item.clone()], to: d.path().into(), conflict: Conflict::Ask };
        let written = std::sync::atomic::AtomicBool::new(false);
        let o = in_the_middle(
            op,
            &p,
            |p| p.phase() == Phase::Checking,
            || {
                p.cancel.store(true, Relaxed);
                let at = match what {
                    "copy" => file(&copy),
                    "original" => file(&item),
                    _ => copy.join("new"),
                };
                // Too late if it is hidden by then, and too early while it is compared.
                if let Ok(mut f) = fs::OpenOptions::new().append(true).create(what == "added").open(at) {
                    written.store(f.write_all(b"MINE").is_ok(), Relaxed);
                }
            },
        );
        let written = written.into_inner();
        let id = format!("{what}, {many}, written {written}: {:?}", o.errors);
        assert!(file(&item).exists(), "{id}");
        let mine = |d: &Path| -> usize {
            let mut n = 0;
            let mut todo = vec![d.to_path_buf()];
            while let Some(p) = todo.pop() {
                if p.is_dir() {
                    todo.extend(fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()));
                } else {
                    let len = fs::metadata(&p).unwrap().len();
                    n += usize::from(len == 4 || len == (200 << 20) + 4 || len == (300 << 20) + 4);
                }
            }
            n
        };
        let n = mine(d.path()) + mine(other.path());
        // Written to a copy that has just lost its name, it goes with that.
        assert!(n == usize::from(written) || n == 0 && !copy.exists() && what != "original", "{id}: lost");
        if n == 1 && what != "original" {
            assert!(!o.errors.is_empty(), "{id}: nobody was told");
        }
        no_leftovers(d.path());
        no_leftovers(other.path());
    }
}

#[test]
fn contents_survive_every_copy_path() {
    let d = setup();
    // Odd sizes around the block and buffer boundaries.
    let data: Vec<u8> = (0..(9 << 20) + 13u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
    let dirs = [Some(Far::from(tempfile::tempdir().unwrap())), elsewhere(d.path())];
    for len in [0, 1, 4095, 4096, 4097, (1 << 20) + 1, (8 << 20), data.len()] {
        let f = d.path().join(format!("f{len}"));
        fs::write(&f, &data[..len]).unwrap();
        for to in dirs.iter().flatten() {
            let p = Progress::default();
            let o = ops::run(
                Op::Copy { items: vec![f.clone()], to: to.path().into(), conflict: Conflict::KeepBoth },
                &p,
                true,
            );
            assert!(o.errors.is_empty(), "{:?}", o.errors);
            assert!(fs::read(&o.results[0]).unwrap() == data[..len], "{len} bytes to {:?}", to.path());
            assert_eq!(p.done_bytes.load(Relaxed), p.total_bytes.load(Relaxed));
        }
    }
}

#[test]
fn sparse_files_stay_sparse() {
    use std::os::unix::fs::FileExt;
    let d = setup();
    let src = d.path().join("disk.img");
    let f = fs::File::create(&src).unwrap();
    f.set_len(500 << 20).unwrap();
    f.write_all_at(b"start", 0).unwrap();
    f.write_all_at(b"middle", 200 << 20).unwrap();
    f.sync_all().unwrap();
    let mut places: Vec<Far> = vec![tempfile::tempdir().unwrap().into()];
    places.extend(elsewhere(d.path()));
    for to in &places {
        let o = copy(&[&src], to.path(), Conflict::KeepBoth);
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        let m = fs::metadata(&o.results[0]).unwrap();
        assert_eq!(m.len(), 500 << 20);
        assert!(m.blocks() * 512 < 1 << 20, "uses {} bytes", m.blocks() * 512);
        let g = fs::File::open(&o.results[0]).unwrap();
        let mut b = [0; 6];
        g.read_exact_at(&mut b, 200 << 20).unwrap();
        assert_eq!(&b, b"middle");
    }
}

#[test]
fn trash_and_restore() {
    let d = setup();
    let a = put(&d.path().join("notes ü%.txt"), "first");
    let o1 = go(Op::Trash(vec![a.clone()]));
    put(&a, "second");
    let o2 = go(Op::Trash(vec![a.clone()]));
    assert!(o1.errors.is_empty() && o2.errors.is_empty());
    assert!(!a.exists());
    let (n1, n2) = (o1.undo.unwrap().trashed[0].now.clone(), o2.undo.unwrap().trashed[0].now.clone());
    assert_ne!(n1, n2);
    let (path, date) = trash::info(&n1).unwrap();
    assert_eq!(path, a);
    assert!((platter::core::fmt::now() - date).abs() < 5);

    // Both come back, and the second does not replace the first.
    let r = go(Op::Restore { items: vec![n1, n2], conflict: Conflict::KeepBoth });
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!((text(&r.results[0]), text(&r.results[1])), ("first".into(), "second".into()));
    assert_ne!(r.results[0], r.results[1]);
}

#[test]
fn other_drives_use_their_own_trash() {
    let d = setup();
    let Some(other) = elsewhere(d.path()) else { return };
    let f = put(&other.path().join("x.txt"), "x");
    let o = go(Op::Trash(vec![f.clone()]));
    let now = o.undo.as_ref().map(|u| u.trashed[0].now.clone());
    if let Some(now) = &now {
        assert!(now.to_str().unwrap().starts_with("/dev/shm/.Trash"), "{now:?}");
        assert_eq!(trash::info(now).unwrap().0, f);
        undo(o);
        assert_eq!(text(&f), "x");
        // Leave the machine as it was, if this test made the folder.
        let t = now.parent().unwrap().parent().unwrap();
        for sub in ["files", "info", ""] {
            let _ = fs::remove_dir(t.join(sub));
        }
    } else {
        panic!("{:?}", o.errors);
    }
}

#[test]
fn deleting_a_link_keeps_its_target() {
    let d = setup();
    let target = d.path().join("target");
    put(&target.join("keep"), "k");
    let link = d.path().join("link");
    symlink(&target, &link).unwrap();
    assert!(go(Op::Delete(vec![link.clone()])).errors.is_empty());
    assert!(fs::symlink_metadata(&link).is_err());
    assert_eq!(text(target.join("keep")), "k");
}

#[test]
fn renaming() {
    let d = setup();
    let a = put(&d.path().join("a"), "a");
    put(&d.path().join("b"), "b");
    assert!(ops::rename(&a, "b").is_err(), "taken");
    assert!(ops::rename(&a, "x/y").is_err() && ops::rename(&a, "..").is_err() && ops::rename(&a, "").is_err());
    let u = ops::rename(&a, "c").unwrap();
    assert_eq!(names(d.path()), ["b", "c"]);
    go(Op::Undo(u));
    assert_eq!(names(d.path()), ["a", "b"]);
    assert_eq!(text(d.path().join("b")), "b");
}

#[test]
fn free_names() {
    let d = setup();
    let f = put(&d.path().join("img_2.png"), "");
    assert_eq!(ops::free_name(&f).file_name().unwrap(), "img_2_2.png", "may be from a camera");
    put(&d.path().join("img.png"), "");
    assert_eq!(ops::free_name(&f).file_name().unwrap(), "img_3.png");
    let long = put(&d.path().join(format!("{}.txt", "é".repeat(125))), "");
    let next = ops::free_name(&long);
    assert!(next.file_name().unwrap().len() <= 255 && next.to_str().unwrap().ends_with("_2.txt"));
    let dot = put(&d.path().join(".env"), "");
    assert_eq!(ops::free_name(&dot).file_name().unwrap(), ".env_2");
    let dir = d.path().join("v1.5");
    fs::create_dir(&dir).unwrap();
    assert_eq!(ops::free_name(&dir).file_name().unwrap(), "v1.5_2");
}

#[test]
fn refuses_when_the_drive_is_too_small() {
    let d = setup();
    let Some(other) = elsewhere(d.path()) else { return };
    let free = platter::core::drives::usage(other.path()).unwrap().free;
    let home = platter::core::drives::usage(d.path()).unwrap().free;
    if home < free + (2 << 30) {
        return; // Not enough room here to stage it.
    }
    let big = d.path().join("big");
    let f = fs::File::create(&big).unwrap();
    // Reserves the space without writing it.
    if rustix::fs::fallocate(&f, rustix::fs::FallocateFlags::empty(), 0, free + (1 << 30)).is_err() {
        return;
    }
    let o = copy(&[&big], other.path(), Conflict::KeepBoth);
    assert!(o.errors[0].1.starts_with("Not enough space"), "{:?}", o.errors);
    assert!(names(other.path()).is_empty());
}

/// What a note says about an unfinished copy: where it is, and which item.
fn noted(p: &Path) -> Vec<u8> {
    let m = fs::symlink_metadata(p).unwrap();
    let born = m.created().map(|t| t.duration_since(std::time::UNIX_EPOCH).unwrap());
    let born = born.map_or("-1 0".into(), |t| format!("{} {}", t.as_secs(), t.subsec_nanos()));
    let id = format!("{} {} {} {born}", m.dev(), m.ino(), m.mode() & 0o170000);
    [p.as_os_str().as_encoded_bytes(), b"\0", id.as_bytes(), b"\0"].concat()
}

/// And what was made there, with how it looked: the item itself, or something
/// below it.
fn noted_made(root: &Path, inside: &str) -> Vec<u8> {
    let p = if inside.is_empty() { root.to_path_buf() } else { root.join(inside) };
    let m = fs::symlink_metadata(&p).unwrap();
    let id = noted(Path::new(&p)).split_off(p.as_os_str().len() + 1);
    let id = std::str::from_utf8(&id).unwrap().trim_end_matches('\0').to_string();
    let stamp = format!("{id} {} {} {} {} {}", m.len(), m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec());
    [b"./", inside.as_bytes(), b"\0", stamp.as_bytes(), b"\0"].concat()
}

#[test]
fn copies_cut_short_are_removed_on_the_next_start() {
    let d = setup();
    let notes = PathBuf::from(std::env::var("XDG_STATE_HOME").unwrap()).join("platter/unfinished");
    // A process number that is certainly gone: that of a program that has ended.
    let mut child = std::process::Command::new("true").spawn().unwrap();
    let gone = child.id();
    child.wait().unwrap();
    let to = d.path();
    let folder = to.join(format!(".platter-{gone}-00.part"));
    put(&folder.join("half/file"), "x");
    let file = put(&to.join(format!(".platter-{gone}-01.part")), "x");
    // The same two, but it was not written down what was made in them or how
    // they looked. What is in them could be anybody's.
    let (unknown, unknown_file) = (to.join(format!(".platter-{gone}-03.part")), format!(".platter-{gone}-04.part"));
    put(&unknown.join("half/file"), "whose?");
    let unknown_file = put(&to.join(unknown_file), "whose too?");
    // None of these may be touched, not even those with just such a name:
    // nobody has written down that they are ours.
    let keep = [
        format!(".platter-{gone}-0.part"),
        format!(".platter-{gone}-02.part"),
        format!(".platter-{gone}-notes.part"),
        format!(".platter-{gone}-2.partly"),
        format!(".platter-{}-0.part", gone + 1),
        "mine.txt".into(),
    ];
    for k in &keep {
        put(&to.join(k), "keep");
    }
    // One that is written down, but is another file by now. And one that is
    // ours by its number, but does not have such a name.
    let swapped = noted(&to.join(&keep[1]));
    fs::write(to.join("new"), "keep").unwrap();
    fs::rename(to.join("new"), to.join(&keep[1])).unwrap();
    let odd = noted(&to.join("mine.txt"));
    let note = |name: &str, all: &[&[u8]]| {
        fs::create_dir_all(&notes).unwrap();
        fs::write(notes.join(name), [b"copies\0", &*all.concat()].concat()).unwrap();
        notes.join(name)
    };
    let whole = [
        noted(&folder),
        noted_made(&folder, ""),
        noted_made(&folder, "half"),
        noted_made(&folder, "half/file"),
        noted(&file),
        noted_made(&file, ""),
    ];
    let one = note(&format!("copies-{gone}-a"), &[&whole.concat(), &swapped, &odd]);
    let less = note(&format!("copies-{gone}-d"), &[&noted(&unknown), &noted(&unknown_file)]);
    // A drive that is not plugged in is remembered for next time.
    let away = note(&format!("copies-{gone}-b"), &[b"/nowhere/at/all/.platter-1-1.part\0", b"1 1 32768 1 1\0"]);
    // Written by an older version, which did not say what was its own.
    let old = put(&notes.join(format!("{gone}-0")), to.to_str().unwrap());
    // Cut off in the middle of a word.
    let cut = note(&format!("copies-{gone}-c"), &[&noted(&to.join(&keep[0]))[..40]]);

    let done = platter::core::unfinished::tidy();
    assert_eq!((done.removed, done.kept.len()), (2, 2), "{done:?}");
    // Kept, where it can be seen.
    let mut found: Vec<String> = Vec::new();
    for p in &done.kept {
        assert_eq!(p.parent(), Some(to));
        assert!(p.file_name().unwrap().to_str().unwrap().starts_with("Unfinished copy"), "{p:?}");
        found.push(if p.is_dir() { text(p.join("half/file")) } else { text(p) });
        if p.is_dir() { fs::remove_dir_all(p).unwrap() } else { fs::remove_file(p).unwrap() }
    }
    found.sort();
    assert_eq!(found, ["whose too?", "whose?"]);
    let mut want = keep.to_vec();
    want.sort();
    assert_eq!(names(to), want);
    assert!(want.iter().all(|k| text(to.join(k)) == "keep"));
    assert!(!one.exists() && !old.exists() && !cut.exists() && !less.exists());
    assert!(away.exists());

    // Copying still works as usual next to them.
    let a = put(&d.path().join("a/one"), "1");
    fs::create_dir(d.path().join("b")).unwrap();
    assert!(copy(&[&a], &d.path().join("b"), Conflict::KeepBoth).errors.is_empty());
    assert_eq!(names(&d.path().join("b")), ["one"]);
}

/// The work must grow with the number of items, not with its square.
#[test]
fn renaming_very_many_does_not_take_ever_longer() {
    let there_and_back = |n: usize| {
        let d = setup();
        let p = |i: usize| d.path().join(format!("holiday picture number {i}.jpg"));
        for i in 0..n {
            fs::File::create(p(i)).unwrap();
        }
        // Everyone moves along by one, so each has to wait for the next.
        let list = (0..n).map(|i| (p(i), format!("holiday picture number {}.jpg", i + 1))).collect::<Vec<_>>();
        let t = std::time::Instant::now();
        let undo = ops::rename_many(&list).unwrap();
        assert!(!p(0).exists() && p(n).exists());
        let back = go(Op::Undo(undo));
        let t = t.elapsed();
        assert!(back.errors.is_empty(), "{:?}", back.errors.first());
        assert!(p(0).exists() && !p(n).exists());
        t
    };
    let (few, many) = (there_and_back(5_000), there_and_back(20_000));
    // Four times as many: about four times as long, and not sixteen times. A
    // busy computer alone does not take it over both limits.
    assert!(many < few * 8 || many.as_secs() < 3, "{few:?}, then {many:?}");
}

#[test]
fn renaming_many_at_once() {
    let d = setup();
    let p = |n: &str| d.path().join(n);
    for (n, t) in [("1.txt", "one"), ("2.txt", "two"), ("3.txt", "three"), ("other", "o")] {
        put(&p(n), t);
    }
    let list = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (p(a), b.to_string())).collect::<Vec<_>>();
    // Everyone moves along by one, the last one back to the start.
    let undo = ops::rename_many(&list(&[("1.txt", "2.txt"), ("2.txt", "3.txt"), ("3.txt", "1.txt")])).unwrap();
    assert_eq!([text(p("1.txt")), text(p("2.txt")), text(p("3.txt"))], ["three", "one", "two"]);
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 4);
    let back = go(Op::Undo(undo));
    assert!(back.errors.is_empty());
    assert_eq!([text(p("1.txt")), text(p("2.txt")), text(p("3.txt"))], ["one", "two", "three"]);
    // Refused before anything is touched.
    for bad in [
        &[("1.txt", "a"), ("2.txt", "a")][..],
        &[("1.txt", "x"), ("2.txt", "other")],
        &[("1.txt", "x"), ("2.txt", "a/b")],
    ] {
        assert!(ops::rename_many(&list(bad)).is_err());
        assert_eq!(text(p("1.txt")), "one");
    }
    // Something goes wrong half way: put back.
    assert!(ops::rename_many(&list(&[("1.txt", "x"), ("gone", "y")])).is_err());
    assert_eq!(text(p("1.txt")), "one");
    assert!(!p("x").exists());
}

#[test]
fn new_files_have_contents_and_never_replace() {
    let d = setup();
    let (f, _) = ops::create(d.path(), "run.sh", false, b"#!/bin/sh\n", true).unwrap();
    assert_eq!(text(&f), "#!/bin/sh\n");
    assert!(fs::metadata(&f).unwrap().permissions().mode() & 0o100 != 0);
    assert!(ops::create(d.path(), "run.sh", false, b"other", false).is_err());
    assert_eq!(text(&f), "#!/bin/sh\n");
    let (plain, _) = ops::create(d.path(), "a.txt", false, b"", false).unwrap();
    assert_eq!(fs::metadata(plain).unwrap().permissions().mode() & 0o111, 0);
}

#[test]
fn a_paused_copy_waits_and_then_finishes() {
    let d = setup();
    for i in 0..200 {
        put(&d.path().join(format!("from/{i}")), "some text");
    }
    let to = d.path().join("to");
    fs::create_dir(&to).unwrap();
    let p = std::sync::Arc::new(Progress::default());
    p.pause.store(true, Relaxed);
    let (q, op) =
        (p.clone(), Op::Copy { items: vec![d.path().join("from")], to: to.clone(), conflict: Conflict::KeepBoth });
    let job = std::thread::spawn(move || ops::run(op, &q, false));
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(!job.is_finished());
    assert_eq!(names(&to), Vec::<String>::new(), "goes on while paused");
    p.pause.store(false, Relaxed);
    assert!(job.join().unwrap().errors.is_empty());
    assert_eq!(names(&to.join("from")).len(), 200);
    // The time spent waiting is no time spent working.
    assert!(p.worked() < p.started.elapsed().as_secs_f64() - 0.1);
}

#[test]
fn rights_for_everything_inside() {
    let d = setup();
    let root = d.path().join("root");
    fs::create_dir_all(root.join("a/b")).unwrap();
    fs::write(root.join("a/b/file"), "x").unwrap();
    fs::write(root.join("run.sh"), "x").unwrap();
    fs::write(d.path().join("outside"), "x").unwrap();
    symlink(d.path().join("outside"), root.join("link")).unwrap();
    let set = |p: &Path, m: u32| fs::set_permissions(p, fs::Permissions::from_mode(m)).unwrap();
    let get = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o7777;
    set(&d.path().join("outside"), 0o644);
    set(&root.join("a/b/file"), 0o644);
    set(&root.join("run.sh"), 0o755);
    // Not even its owner can look into this one.
    set(&root.join("a/b"), 0o000);
    set(&root, 0o750);
    let out = ops::run(Op::Access { root: root.clone() }, &Progress::default(), false);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(
        [
            get(&root.join("a")),
            get(&root.join("a/b")),
            get(&root.join("a/b/file")),
            get(&root.join("run.sh")),
            get(&d.path().join("outside"))
        ],
        [0o750, 0o750, 0o640, 0o750, 0o644]
    );
    let back = ops::run(Op::Undo(out.undo.unwrap()), &Progress::default(), false);
    assert!(back.errors.is_empty(), "{:?}", back.errors);
    assert_eq!([get(&root.join("a/b")), get(&root.join("run.sh"))], [0o000, 0o755]);
    set(&root.join("a/b"), 0o755);
    assert_eq!(get(&root.join("a/b/file")), 0o644);
}

/// Many items that were moved to another drive come back in one go, each to its
/// own folder and under its own name.
#[test]
fn a_move_across_drives_is_taken_back_together() {
    let d = setup();
    let Some(far) = elsewhere(d.path()) else { return };
    let at = |n: &str| d.path().join(n);
    // The names are taken there, so these get others, one of which is that of
    // another file here.
    put(&far.path().join("x"), "far");
    let mut all = vec![put(&at("a/x"), "1"), put(&at("a/x_2"), "2"), put(&at("b/x"), "3"), put(&at("b/y"), "4")];
    all.extend((0..200).map(|k| put(&at(&format!("c/{k}")), &k.to_string())));
    let changed = put(&at("c/changed"), "before");
    all.push(changed.clone());
    let items: Vec<&Path> = all.iter().map(|p| p.as_path()).collect();
    let o = mv(&items, far.path(), Conflict::KeepBoth);
    assert!(o.errors.is_empty(), "{:?}", o.errors);
    assert!(names(&at("c")).is_empty());
    // One folder is gone by now, and one file is another one.
    fs::remove_dir(at("b")).unwrap();
    fs::remove_file(far.path().join("changed")).unwrap();
    put(&far.path().join("changed"), "after");
    let o = undo(o);
    assert_eq!(o.errors.len(), 1, "{:?}", o.errors);
    assert_eq!(names(far.path()), ["changed", "x"]);
    assert_eq!((names(&at("a")), names(&at("b"))), (vec!["x".into(), "x_2".into()], vec!["x".into(), "y".into()]));
    assert_eq!(["a/x", "a/x_2", "b/x", "b/y"].map(|n| text(at(n))), ["1", "2", "3", "4"]);
    assert_eq!(names(&at("c")).len(), 200);
    assert!((0..200).all(|k| text(at(&format!("c/{k}"))) == k.to_string()));
    assert_eq!(o.results.len(), 204);
    no_leftovers(d.path());
}
