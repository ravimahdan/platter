//! What seldom happens to files: odd kinds, files that change while they are
//! worked on, folders one may not change, answers that stop everything.

mod common;

use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use common::*;
use platter::core::archive::pack::Making;
use platter::core::archive::{Format, Level, Secret};
use platter::core::ops::{self, Choice, Conflict, Op, Outcome, Progress, Question, Reply};
use platter::core::trash;

fn said(o: &Outcome) -> String {
    o.errors.iter().map(|e| e.1.as_str()).collect::<Vec<_>>().join(" / ")
}
fn rights(p: &Path, mode: u32) {
    fs::set_permissions(p, fs::Permissions::from_mode(mode)).unwrap();
}
fn root() -> bool {
    rustix::process::geteuid().is_root()
}
fn fifo(p: &Path) {
    rustix::fs::mknodat(rustix::fs::CWD, p, rustix::fs::FileType::Fifo, 0o644.into(), 0).unwrap();
}
fn pack_with(items: &[&Path], to: &Path, format: Format, level: Level, password: Option<&str>) -> Op {
    let items = items.iter().map(|p| p.to_path_buf()).collect();
    Op::Pack(Making { items, to: to.into(), format, level, password: password.map(|p| Secret(p.into())) })
}
fn unpack(a: &Path, to: &Path) -> Outcome {
    asked(Op::Unpack { items: vec![a.into()], to: to.into(), own_folder: false }, no_questions)
}

/// A pipe never ends, and a socket cannot be read at all.
#[test]
fn pipes_and_sockets_are_left_out_and_said() {
    let d = setup();
    let src = d.path().join("s");
    put(&src.join("a"), "1");
    fifo(&src.join("pipe"));
    let _s = UnixListener::bind(src.join("sock")).unwrap();
    let to = d.path().join("to");
    fs::create_dir(&to).unwrap();
    let o = copy(&[&src], &to, Conflict::Ask);
    assert_eq!(names(&to.join("s")), ["a"]);
    assert_eq!(o.errors.len(), 2, "{}", said(&o));
    assert!(said(&o).contains("pipes"));
    // One chosen by itself.
    let o = copy(&[&src.join("pipe")], &to, Conflict::Ask);
    assert_eq!((o.errors.len(), names(&to)), (1, vec!["s".to_string()]));
    for f in Format::ALL {
        let a = d.path().join(format!("x{}", f.ending()));
        let o = go(pack_with(&[&src], &a, f, Level::Normal, None));
        assert_eq!(o.errors.len(), 2, "{f:?}: {}", said(&o));
        assert!(said(&o).contains("left out"));
        let out = d.path().join(format!("out{}", f.ending()));
        fs::create_dir(&out).unwrap();
        unpack(&a, &out);
        assert_eq!(text(out.join("s/a")), "1");
    }
    // They can still be moved and thrown away.
    let o = mv(&[&src.join("pipe")], &to, Conflict::Ask);
    assert!(o.errors.is_empty(), "{}", said(&o));
    assert!(go(Op::Trash(vec![to.join("pipe"), src.join("sock")])).errors.is_empty());
    no_leftovers(d.path());
}

/// Where the original may not be removed, a move across drives must not turn
/// into a copy, or everything would be there twice.
#[test]
fn moving_what_may_not_be_removed() {
    let d = setup();
    let Some(far) = elsewhere(d.path()) else { return };
    if root() {
        return;
    }
    let src = d.path().join("s");
    let f = put(&src.join("a"), "1");
    rights(&src, 0o555);
    let o = mv(&[&f], far.path(), Conflict::Ask);
    rights(&src, 0o755);
    assert!(said(&o).contains("Copy it instead"), "{}", said(&o));
    assert!(names(far.path()).is_empty() && f.exists());
}

#[test]
fn a_target_that_cannot_be_opened() {
    let d = setup();
    let f = put(&d.path().join("a"), "1");
    let locked = d.path().join("locked");
    fs::create_dir_all(locked.join("in")).unwrap();
    if root() {
        return;
    }
    rights(&locked, 0);
    for op in [
        Op::Copy { items: vec![f.clone()], to: locked.join("in"), conflict: Conflict::Ask },
        Op::Link { items: vec![f.clone()], to: locked.join("in") },
        Op::Unpack { items: vec![f.clone()], to: locked.join("in"), own_folder: true },
        pack_with(&[&f], &locked.join("in/a.zip"), Format::Zip, Level::Fast, None),
    ] {
        let o = go(op.clone());
        assert!(said(&o).contains("cannot be opened"), "{op:?}: {}", said(&o));
        assert!(o.results.is_empty());
    }
    rights(&locked, 0o755);
    assert_eq!(text(f), "1");
}

#[test]
fn links_get_free_names_and_need_something_to_lead_to() {
    let d = setup();
    let f = put(&d.path().join("a.txt"), "1");
    let o = go(Op::Link { items: vec![f.clone(), f.clone(), d.path().join("gone")], to: d.path().into() });
    assert_eq!(o.errors.len(), 1, "{}", said(&o));
    assert!(o.again.is_none(), "trying again cannot help");
    assert_eq!(names(d.path()), ["a.txt", "a_2.txt", "a_3.txt"]);
    assert_eq!(fs::read_link(&o.results[1]).unwrap(), f);
    assert!(undo(o).errors.is_empty());
    assert_eq!(names(d.path()), ["a.txt"]);
}

/// Stopped before it begins: nothing is touched, whatever it is.
#[test]
fn stopped_before_it_begins() {
    let d = setup();
    let f = put(&d.path().join("s/a"), "1");
    let mode = fs::metadata(&f).unwrap().mode();
    let to = d.path().join("to");
    fs::create_dir(&to).unwrap();
    let t = trash::trash(&put(&d.path().join("old"), "2")).unwrap();
    let s = d.path().join("s");
    for op in [
        Op::Copy { items: vec![s.clone()], to: to.clone(), conflict: Conflict::Ask },
        Op::Move { items: vec![s.clone()], to: to.clone(), conflict: Conflict::Ask },
        Op::Link { items: vec![s.clone()], to: to.clone() },
        Op::Trash(vec![s.clone()]),
        Op::Delete(vec![s.clone()]),
        Op::Access { root: s.clone() },
        Op::Restore { items: vec![t.now.clone()], conflict: Conflict::Ask },
        pack_with(&[&s], &to.join("a.zip"), Format::Zip, Level::Fast, None),
    ] {
        let p = Progress::default();
        p.cancel.store(true, Relaxed);
        let o = ops::run(op.clone(), &p, true);
        assert!(o.cancelled, "{op:?}");
        assert!(names(&to).is_empty() && f.exists() && t.now.exists() && !t.original.exists(), "{op:?}");
        assert_eq!(fs::metadata(&f).unwrap().mode(), mode);
    }
    trash::restore(&t.now).unwrap();
}

/// Each answer when something has taken the place of what is restored.
#[test]
fn restoring_where_something_else_is() {
    let answers = [
        (Choice::Skip, "new", None),
        (Choice::Cancel, "new", None),
        (Choice::KeepBoth, "new", Some("a_2")),
        (Choice::Replace, "old", None),
        (Choice::Rename("b".into()), "new", Some("b")),
    ];
    for (choice, stays, more) in answers {
        let d = setup();
        let f = put(&d.path().join("a"), "old");
        let t = trash::trash(&f).unwrap();
        put(&f, "new");
        let mut bad = matches!(choice, Choice::Rename(_));
        let say = choice.clone();
        let o = asked(Op::Restore { items: vec![t.now.clone()], conflict: Conflict::Ask }, move |q| {
            assert!(matches!(q, Question::Clash(_)));
            // A name that is no name is asked about again.
            let choice = if std::mem::take(&mut bad) { Choice::Rename("a/b".into()) } else { say.clone() };
            Reply::Clash { choice, all: false }
        });
        assert!(o.errors.is_empty(), "{choice:?}: {}", said(&o));
        assert_eq!(text(&f), stays, "{choice:?}");
        assert_eq!(o.cancelled, choice == Choice::Cancel);
        assert_eq!(t.now.exists(), matches!(choice, Choice::Skip | Choice::Cancel), "{choice:?}");
        if let Some(m) = more {
            assert_eq!(text(d.path().join(m)), "old");
        }
    }
}

#[test]
fn renaming_many_when_one_fails() {
    let d = setup();
    let p = |n: &str| d.path().join(n);
    put(&p("a"), "a");
    put(&p("b"), "b");
    let o = go(Op::Rename(vec![(p("a"), "c".into()), (p("gone"), "d".into())]));
    assert!(!o.errors.is_empty());
    assert_eq!(names(d.path()), ["a", "b"], "all or nothing");
    let o = go(Op::Rename(vec![(p("a"), "b".into()), (p("b"), "a".into())]));
    assert!(o.errors.is_empty(), "{}", said(&o));
    assert_eq!((text(p("a")), text(p("b"))), ("b".into(), "a".into()));
    undo(o);
    assert_eq!((text(p("a")), text(p("b"))), ("a".into(), "b".into()));
}

#[test]
fn rights_of_what_cannot_be_read() {
    let d = setup();
    let o = go(Op::Access { root: d.path().join("gone") });
    assert_eq!(o.errors.len(), 1);
    assert!(o.undo.is_none());
    if root() {
        return;
    }
    let dir = d.path().join("d");
    put(&dir.join("a"), "1");
    rights(&dir, 0o300);
    let o = go(Op::Access { root: dir.clone() });
    rights(&dir, 0o755);
    assert_eq!(o.errors.len(), 1, "{}", said(&o));
}

/// A log that somebody cuts off, or a download that begins again.
#[test]
fn a_file_that_becomes_shorter_while_it_is_packed() {
    for f in [Format::Zip, Format::Tar, Format::TarZst, Format::SevenZ] {
        let d = setup();
        let src = d.path().join("s");
        put(&src.join("z-last"), "still here");
        let big = src.join("big");
        let mut w = fs::File::create(&big).unwrap();
        w.write_all(b"begins").unwrap();
        w.set_len(400 << 20).unwrap();
        let a = d.path().join(format!("a{}", f.ending()));
        let p = Progress::default();
        let o = in_the_middle(pack_with(&[&src], &a, f, Level::Fast, None), &p, bytes(1), || {
            fs::OpenOptions::new().write(true).open(&big).unwrap().set_len(3).unwrap();
        });
        assert!(said(&o).contains("became shorter"), "{f:?}: {:?}", o.errors);
        assert_eq!(p.done_bytes.load(Relaxed), p.total_bytes.load(Relaxed), "{f:?}: the bar does not get to its end");
        // Everything else in it can be used.
        let out = d.path().join("out");
        fs::create_dir(&out).unwrap();
        unpack(&a, &out);
        assert_eq!(text(out.join("s/z-last")), "still here", "{f:?}");
        no_leftovers(d.path());
    }
}

/// A file another program goes on writing to.
#[test]
fn a_file_that_grows_while_it_is_copied() {
    let d = setup();
    let f = d.path().join("log");
    fs::write(&f, vec![b'x'; 200 << 20]).unwrap();
    let to = d.path().join("to");
    fs::create_dir(&to).unwrap();
    let p = Arc::new(Progress::default());
    p.pause.store(false, Relaxed);
    let (q, g) = (p.clone(), f.clone());
    let writer = std::thread::spawn(move || {
        let mut w = fs::OpenOptions::new().append(true).open(g).unwrap();
        while q.done_items.load(Relaxed) == 0 && q.phase() != ops::Phase::Done {
            w.write_all(b"more").unwrap();
            std::thread::sleep(Duration::from_micros(200));
        }
    });
    let o = ops::run(Op::Copy { items: vec![f.clone()], to: to.clone(), conflict: Conflict::Ask }, &p, false);
    writer.join().unwrap();
    if o.errors.is_empty() {
        // It shares its data with the original, which takes no time at all.
        assert!(fs::metadata(to.join("log")).unwrap().len() >= 200 << 20);
    } else {
        // What was read is kept, but not under the name of a whole copy.
        assert!(said(&o).contains("may not be complete"), "{}", said(&o));
        assert_eq!(names(&to), ["log (incomplete)"]);
        assert!(fs::metadata(to.join("log (incomplete)")).unwrap().len() >= 200 << 20);
        assert!(o.again.is_some(), "can be tried again when nobody writes to it");
    }
    no_leftovers(d.path());
}

/// Every strength and every format, with something that cannot be made smaller.
#[test]
fn every_strength() {
    let d = setup();
    let src = d.path().join("s");
    put(&src.join("text.txt"), &"the same again and again ".repeat(4000));
    put(&src.join("photo.jpg"), &"already packed".repeat(300));
    put(&src.join("empty"), "");
    for f in Format::ALL {
        for (k, level) in [Level::Fast, Level::Normal, Level::Small].into_iter().enumerate() {
            let a = d.path().join(format!("{k}{}", f.ending()));
            let pw = f.takes_password().then_some("p ü");
            let o = go(pack_with(&[&src], &a, f, level, pw));
            assert!(o.errors.is_empty(), "{f:?} {k}: {}", said(&o));
            let to = d.path().join(format!("{k}{}.d", f.ending()));
            fs::create_dir(&to).unwrap();
            let op = Op::Unpack { items: vec![a], to: to.clone(), own_folder: false };
            let o = asked(op, |_| Reply::Password("p ü".into()));
            assert!(o.errors.is_empty(), "{f:?} {k}: {}", said(&o));
            for n in ["text.txt", "photo.jpg", "empty"] {
                assert_eq!(text(to.join("s").join(n)), text(src.join(n)), "{f:?} {k} {n}");
            }
        }
    }
}

/// A ZIP whose second file is packed in a way nobody here knows, one with two
/// passwords, and one with names of an old Windows.
#[test]
fn zip_archives_of_other_programs() {
    let zip = |files: &[(&str, Option<&str>)]| {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (n, pw) in files {
            let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            match pw {
                Some(p) => z.start_file(*n, o.with_aes_encryption(zip::AesMode::Aes256, p)).unwrap(),
                None => z.start_file(*n, o).unwrap(),
            }
            z.write_all(b"inside").unwrap();
        }
        z.finish().unwrap().into_inner()
    };
    let patch = |b: &mut [u8], sign: &[u8], at: usize, nth: usize, new: &[u8]| {
        let i = b.windows(4).enumerate().filter(|w| w.1 == sign).nth(nth).unwrap().0 + at;
        b[i..i + new.len()].copy_from_slice(new);
    };
    let d = setup();
    let to = |n: &str| {
        let t = d.path().join(n);
        fs::create_dir(&t).unwrap();
        t
    };
    // Method 97 is WavPack.
    let mut b = zip(&[("good", None), ("odd", None), ("last", None)]);
    patch(&mut b, b"PK\x03\x04", 8, 1, &[97, 0]);
    patch(&mut b, b"PK\x01\x02", 10, 1, &[97, 0]);
    let a = d.path().join("odd.zip");
    fs::write(&a, &b).unwrap();
    let t = to("t1");
    let o = unpack(&a, &t);
    assert!(said(&o).contains("does not know"), "{}", said(&o));
    assert_eq!(names(&t.join("odd (incomplete)")), ["good", "last"]);

    // The same behind a password, which must not be asked for again and again.
    let mut b = zip(&[("odd", Some("1")), ("good", Some("1"))]);
    // The method is the last thing in the field about the encryption. There are
    // four of these: each file in its place, and each in the list at the end.
    let at: Vec<usize> = (0..b.len() - 4).filter(|i| b[*i..*i + 4] == [1, 0x99, 7, 0]).collect();
    assert_eq!(at.len(), 4);
    for i in [at[0], at[2]] {
        b[i + 9..i + 11].copy_from_slice(&[97, 0]);
    }
    let a = d.path().join("odd-locked.zip");
    fs::write(&a, &b).unwrap();
    let t = to("t4");
    let mut asked_for = 0;
    let op = Op::Unpack { items: vec![a], to: t.clone(), own_folder: false };
    let o = asked(op, move |_| {
        asked_for += 1;
        assert_eq!(asked_for, 1, "asked again");
        Reply::Password("1".into())
    });
    assert!(said(&o).contains("does not know"), "{}", said(&o));
    assert_eq!(names(&t.join("odd-locked (incomplete)")), ["good"]);

    let a = d.path().join("two.zip");
    fs::write(&a, zip(&[("one", Some("1")), ("two", Some("2")), ("open", None)])).unwrap();
    let t = to("t2");
    let op = Op::Unpack { items: vec![a], to: t.clone(), own_folder: false };
    let o = asked(op, |_| Reply::Password("1".into()));
    assert!(said(&o).contains("another password"), "{}", said(&o));
    assert_eq!(names(&t.join("two (incomplete)")), ["one", "open"]);

    // Made by DOS: a backslash is the sign between folders.
    let mut b = zip(&[("dir\\a", None)]);
    patch(&mut b, b"PK\x01\x02", 4, 0, &[20, 0]);
    let a = d.path().join("dos.zip");
    fs::write(&a, &b).unwrap();
    let t = to("t3");
    assert!(unpack(&a, &t).errors.is_empty());
    assert_eq!(text(t.join("dir/a")), "inside");
}

/// Tags and comments that other programs keep with a file.
#[test]
fn tags_are_copied_along() {
    let d = setup();
    let f = put(&d.path().join("a"), "1");
    let set = |p: &Path, n: &str, v: &[u8]| rustix::fs::setxattr(p, n, v, rustix::fs::XattrFlags::empty());
    if set(&f, "user.xdg.tags", "holiday,ü".as_bytes()).is_err() {
        eprintln!("skipped: no tags on this file system");
        return;
    }
    let to = d.path().join("to");
    fs::create_dir(&to).unwrap();
    assert!(copy(&[&f], &to, Conflict::Ask).errors.is_empty());
    let mut b = [0u8; 100];
    let n = rustix::fs::getxattr(to.join("a"), "user.xdg.tags", &mut b[..]).unwrap();
    assert_eq!(&b[..n], "holiday,ü".as_bytes());
}

/// A link in the Trash leads nowhere useful, but goes back as it was. So does a
/// name that is no text.
#[test]
fn odd_things_in_the_trash() {
    let d = setup();
    let l = d.path().join("link");
    symlink("no/where", &l).unwrap();
    let odd = d.path().join(OsStr::from_bytes(b"100%\xff\n"));
    fs::write(&odd, "x").unwrap();
    let o = go(Op::Trash(vec![l.clone(), odd.clone()]));
    assert!(o.errors.is_empty(), "{}", said(&o));
    assert!(names(d.path()).is_empty());
    assert!(undo(o).errors.is_empty());
    assert_eq!(fs::read_link(&l).unwrap(), Path::new("no/where"));
    assert_eq!(fs::read(&odd).unwrap(), b"x");
    // Gone from the Trash by the hand of another program.
    let t = trash::trash(&l).unwrap();
    fs::remove_file(&t.now).unwrap();
    assert!(trash::restore(&t.now).is_err());
    assert!(!go(Op::Restore { items: vec![t.now], conflict: Conflict::Ask }).errors.is_empty());
}

/// Looking into an archive without unpacking it.
#[test]
fn what_is_listed_of_an_archive() {
    use platter::core::archive::list::{Contents, read};
    let d = setup();
    let src = d.path().join("docs");
    for k in 0..300 {
        put(&src.join(format!("in/file {k}.txt")), "some text");
    }
    let look = |a: &Path, stop: bool| {
        let c = Contents::default();
        c.stop.store(stop, Relaxed);
        let r = read(a, &c, || ());
        assert!(c.done.load(Relaxed));
        let v = c.items.lock().unwrap();
        (r, v.iter().map(|i| i.name.clone()).collect::<Vec<_>>())
    };
    for f in Format::ALL {
        let a = d.path().join(format!("a{}", f.ending()));
        assert!(asked(pack_with(&[&src], &a, f, Level::Fast, None), no_questions).errors.is_empty());
        let (r, v) = look(&a, false);
        assert_eq!(r, Ok(()), "{f:?}");
        // Most name the folders as well.
        assert_eq!(v.iter().filter(|n| n.ends_with(".txt")).count(), 300, "{f:?}");
        assert!(v.iter().any(|n| n == "docs/in/file 7.txt"), "{f:?}: {:?}", &v[..3]);
        assert!(look(&a, true).1.len() <= 1, "{f:?}: nobody wants to know any more");
        // The end is missing.
        let b = fs::read(&a).unwrap();
        fs::write(&a, &b[..b.len() / 2]).unwrap();
        let (r, v) = look(&a, false);
        assert!(r.is_err() || !v.is_empty(), "{f:?}: nothing found and nothing said");
    }
    // One compressed file: at least its name.
    let gz = d.path().join("notes.txt.gz");
    let mut w = flate2::write::GzEncoder::new(fs::File::create(&gz).unwrap(), flate2::Compression::fast());
    w.write_all(b"some notes").unwrap();
    w.finish().unwrap();
    let (r, v) = look(&gz, false);
    assert!(r.is_ok() && v[0].ends_with("notes.txt"), "{v:?}");
    // Even the names are locked.
    let locked = d.path().join("locked.7z");
    let op = pack_with(&[&src], &locked, Format::SevenZ, Level::Fast, Some("open sesame"));
    assert!(asked(op, no_questions).errors.is_empty());
    let (r, v) = look(&locked, false);
    assert!(v.is_empty() && r.unwrap_err().contains("password"));
    assert!(
        look(&put(&d.path().join("no.zip"), "nothing of the kind"), false).0.unwrap_err().contains("not an archive")
    );
    assert!(look(&d.path().join("gone.zip"), false).0.is_err());
}

#[test]
fn an_archive_with_nothing_in_it() {
    let d = setup();
    let zip = d.path().join("empty.zip");
    zip::ZipWriter::new(fs::File::create(&zip).unwrap()).finish().unwrap();
    let tar = d.path().join("empty.tar.gz");
    let mut w = flate2::write::GzEncoder::new(fs::File::create(&tar).unwrap(), flate2::Compression::fast());
    w.write_all(&[0; 10240]).unwrap();
    w.finish().unwrap();
    let to = d.path().join("to");
    fs::create_dir(&to).unwrap();
    for a in [&zip, &tar] {
        let o = unpack(a, &to);
        assert!(!said(&o).is_empty(), "{a:?}");
        assert!(o.results.is_empty() && names(&to).is_empty());
    }
}

/// A second and a third time next to the first, with links of both kinds.
#[test]
fn links_inside_an_archive() {
    let d = setup();
    let a = d.path().join("links.tar");
    let mut t = tar::Builder::new(fs::File::create(&a).unwrap());
    let mut add = |name: &str, kind: tar::EntryType, link: &str, data: &[u8]| {
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(kind);
        h.set_mode(0o644);
        h.set_size(data.len() as u64);
        if link.is_empty() {
            t.append_data(&mut h, name, data).unwrap();
        } else {
            t.append_link(&mut h, name, link).unwrap();
        }
    };
    use tar::EntryType as E;
    add("x/a.txt", E::Regular, "", b"text");
    add("x/hard", E::Link, "x/a.txt", b"");
    add("x/hard", E::Link, "x/a.txt", b"");
    add("x/soft", E::Symlink, "a.txt", b"");
    add("x/late", E::Link, "x/never.txt", b"");
    t.finish().unwrap();
    drop(t);
    let to = d.path().join("to");
    fs::create_dir(&to).unwrap();
    let o = unpack(&a, &to);
    assert!(said(&o).contains("never.txt") || o.errors.iter().any(|e| e.0.ends_with("late")), "{:?}", o.errors);
    let x = fs::read_dir(&to).unwrap().next().unwrap().unwrap().path();
    let x = if x.join("x").is_dir() { x.join("x") } else { x };
    assert_eq!(text(x.join("hard")), "text");
    assert_eq!(text(x.join("soft")), "text");
    assert!(names(&x).len() >= 4, "{:?}", names(&x));
}

/// Old notes in the Trash about items that are not there go when it is emptied.
#[test]
fn old_notes_without_an_item_go_with_the_rest() {
    let d = setup();
    let (files, info) = (trash::home_trash().join("files"), trash::home_trash().join("info"));
    // So that there is a Trash.
    let o = go(Op::Trash(vec![put(&d.path().join("sweep kept"), "1")]));
    assert!(o.errors.is_empty(), "{}", said(&o));
    let note = |n: &str, text: &str, days: u64| {
        let p = put(&info.join(format!("{n}.trashinfo")), text);
        let then = std::time::SystemTime::now() - Duration::from_secs(days * 86_400);
        fs::File::options().write(true).open(&p).unwrap().set_modified(then).unwrap();
        p
    };
    let good = "[Trash Info]\nPath=/nowhere/x\nDeletionDate=2020-01-01T00:00:00\n";
    // When something was made cannot be set back, so a new one stays although
    // its date says otherwise.
    let dated = note("sweep dated", good, 9);
    let odd = note("sweep odd", "something else", 9);
    let kept = info.join("sweep kept.trashinfo");
    let empty = || go(Op::EmptyTrash { items: Vec::new(), drives: Vec::new() });
    assert!(empty().errors.is_empty());
    assert!(dated.exists() && odd.exists() && kept.exists() && files.join("sweep kept").exists());
}
