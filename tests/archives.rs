//! Making archives and unpacking them, also those that others made, and those
//! that somebody made to do harm.

use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, UNIX_EPOCH};

use platter::core::archive::{Format, Level, Secret, pack::Making};
use platter::core::ops::{self, Choice, Op, Outcome, Progress, Question, Reply};

mod common;
use common::*;

fn making(items: &[&Path], to: &Path, format: Format, password: Option<&str>) -> Op {
    Op::Pack(Making {
        items: items.iter().map(|p| p.to_path_buf()).collect(),
        to: to.into(),
        format,
        level: Level::Fast,
        password: password.map(|p| Secret(p.into())),
    })
}
fn pack(items: &[&Path], to: &Path, format: Format) -> Outcome {
    go(making(items, to, format, None))
}
fn unpack(archive: &Path, to: &Path) -> Outcome {
    let op = Op::Unpack { items: vec![archive.into()], to: to.into(), own_folder: false };
    asked(op, no_questions)
}
fn good(o: &Outcome) {
    assert!(o.errors.is_empty() && !o.cancelled, "{:?}", o.errors);
}

/// A folder with a bit of everything.
fn sample(at: &Path) -> PathBuf {
    let d = at.join("Some things");
    put(&d.join("a file.txt"), "hello");
    put(&d.join("empty"), "");
    put(&d.join("deep/er/日本語 ü.txt"), "deep");
    put(&d.join("-rf"), "dash");
    fs::create_dir(d.join("nothing in here")).unwrap();
    let mut noise = vec![0u8; 3 << 20];
    let mut x = 7u32;
    for b in &mut noise {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *b = (x >> 24) as u8;
    }
    fs::write(d.join("noise"), noise).unwrap();
    fs::write(d.join("zeros"), vec![0u8; 5 << 20]).unwrap();
    let run = put(&d.join("run.sh"), "#!/bin/sh\n");
    fs::set_permissions(&run, fs::Permissions::from_mode(0o755)).unwrap();
    symlink("a file.txt", d.join("link")).unwrap();
    symlink("../../empty", d.join("deep/er/up")).unwrap();
    let old = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    fs::File::open(d.join("a file.txt")).unwrap().set_modified(old).unwrap();
    d
}

fn same(a: &Path, b: &Path) {
    let o = Command::new("diff").args(["-r", "--no-dereference"]).args([a, b]).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
    assert_eq!(names(&b.join("nothing in here")), Vec::<String>::new());
    let m = |p: &Path, n: &str| fs::metadata(p.join(n)).unwrap();
    assert_eq!(m(b, "run.sh").mode() & 0o777, 0o755);
    assert_eq!(m(b, "a file.txt").mtime().abs_diff(1_000_000_000) / 2, 0, "ZIP counts in steps of two seconds");
}

#[test]
fn every_format_there_and_back() {
    let d = setup();
    let src = sample(d.path());
    std::thread::scope(|s| {
        for f in Format::ALL {
            let (src, d) = (&src, d.path());
            s.spawn(move || {
                let at = d.join(format!("out {}", f.ending()));
                fs::create_dir(&at).unwrap();
                let a = at.join(format!("x{}", f.ending()));
                let o = pack(&[src], &a, f);
                good(&o);
                assert_eq!((&o.results[..], names(&at).len()), (&[a.clone()][..], 1));
                let to = at.join("to");
                fs::create_dir(&to).unwrap();
                let u = unpack(&a, &to);
                good(&u);
                assert_eq!(u.results, [to.join("Some things")]);
                same(src, &to.join("Some things"));
                // Both can be taken back.
                undo(u);
                assert_eq!(names(&to), Vec::<String>::new());
                undo(o);
                assert!(!a.exists());
            });
        }
    });
}

#[test]
fn others_can_read_ours_and_we_theirs() {
    let d = setup();
    let src = sample(d.path());
    let have = |p: &str| {
        Command::new("sh").args(["-c", &format!("command -v {p}")]).output().is_ok_and(|o| o.status.success())
    };
    let sh = |dir: &Path, c: &str| {
        let o = Command::new("sh").env("LC_ALL", "C.UTF-8").args(["-ec", c]).current_dir(dir).output().unwrap();
        assert!(
            o.status.success(),
            "{c}: {}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
    };
    for (f, needs, read, make) in [
        (Format::Tar, "tar", "tar xf ../a", "tar cf ../b 'Some things'"),
        (Format::TarGz, "gzip", "tar xzf ../a", "tar czf ../b 'Some things'"),
        (Format::TarBz2, "bzip2", "tar xjf ../a", "tar cjf ../b 'Some things'"),
        (Format::TarXz, "xz", "tar xJf ../a", "tar cJf ../b 'Some things'"),
        (Format::TarZst, "zstd", "tar --zstd -xf ../a", "tar --zstd -cf ../b 'Some things'"),
        (Format::Zip, "unzip", "unzip -q ../a", "zip -qry ../b.zip 'Some things'; mv ../b.zip ../b"),
        (
            Format::SevenZ,
            "7z",
            "7z x -snld ../a >/dev/null",
            "7z a -snl ../b.7z 'Some things' >/dev/null; mv ../b.7z ../b",
        ),
    ] {
        if !have(needs) {
            eprintln!("skipped: {needs} is not installed");
            continue;
        }
        let at = d.path().join(f.ending());
        for x in ["theirs", "from", "ours"] {
            fs::create_dir_all(at.join(x)).unwrap();
        }
        good(&pack(&[&src], &at.join("a"), f));
        sh(&at.join("theirs"), read);
        same(&src, &at.join("theirs/Some things"));
        sh(d.path(), &make.replace("../b", &format!("{}/b", f.ending())));
        good(&unpack(&at.join("b"), &at.join("ours")));
        same(&src, &at.join("ours/Some things"));
    }
}

#[test]
fn passwords() {
    let d = setup();
    let src = sample(d.path());
    for f in [Format::Zip, Format::SevenZ] {
        let a = d.path().join(format!("x{}", f.ending()));
        good(&go(making(&[&src], &a, f, Some("pä ss'word"))));
        assert!(!memchr_has(&fs::read(&a).unwrap(), b"hello"));
        let to = d.path().join(format!("to{}", f.ending()));
        fs::create_dir(&to).unwrap();
        let op = Op::Unpack { items: vec![a.clone()], to: to.clone(), own_folder: false };
        // Asked again as long as it is wrong.
        let mut n = 0;
        let o = asked(op.clone(), move |q| {
            let Question::Password { wrong, .. } = q else { panic!("{q:?}") };
            n += 1;
            assert_eq!(*wrong, n > 1);
            Reply::Password(["", "no", "pä ss'word"][n - 1].into())
        });
        good(&o);
        same(&src, &to.join("Some things"));
        undo(o);
        // Closing the question stops, and leaves nothing.
        let o = asked(op, |_| Reply::Cancel);
        assert!(o.cancelled && o.errors.is_empty() && o.results.is_empty());
        assert_eq!(names(&to), Vec::<String>::new());
    }
    // It is never written anywhere, also not with `{:?}`.
    assert!(!format!("{:?}", making(&[&src], &src, Format::Zip, Some("topsecret"))).contains("topsecret"));
}

fn memchr_has(b: &[u8], what: &[u8]) -> bool {
    b.windows(what.len()).any(|w| w == what)
}

/// One entry of a TAR archive, written by hand, so that it can be wrong.
fn entry(name: &[u8], kind: u8, link: &[u8], mode: u32, data: &[u8]) -> Vec<u8> {
    let mut h = [0u8; 512];
    h[..name.len()].copy_from_slice(name);
    h[100..108].copy_from_slice(format!("{mode:07o}\0").as_bytes());
    h[108..116].copy_from_slice(b"0000000\0");
    h[116..124].copy_from_slice(b"0000000\0");
    h[124..136].copy_from_slice(format!("{:011o}\0", data.len()).as_bytes());
    h[136..148].copy_from_slice(b"00000000000\0");
    h[156] = kind;
    h[157..157 + link.len()].copy_from_slice(link);
    h[257..265].copy_from_slice(b"ustar\x0000");
    h[148..156].copy_from_slice(b"        ");
    let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
    h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut v = h.to_vec();
    v.extend(data);
    v.resize(v.len().next_multiple_of(512), 0);
    v
}
fn tar_of(entries: &[Vec<u8>]) -> Vec<u8> {
    let mut v = entries.concat();
    v.resize(v.len() + 1024, 0);
    v
}

/// Unpack this into `d/to` and make sure that nothing outside has changed.
fn hostile(name: &str, bytes: &[u8]) -> (tempfile::TempDir, Outcome) {
    let d = setup();
    put(&d.path().join("precious"), "mine");
    let a = d.path().join(name);
    fs::write(&a, bytes).unwrap();
    let to = d.path().join("to");
    fs::create_dir(&to).unwrap();
    let t = to.clone();
    let o = asked(Op::Unpack { items: vec![a], to: t, own_folder: true }, |q| {
        if matches!(q, Question::Clash(_)) {
            Reply::Clash { choice: Choice::KeepBoth, all: false }
        } else {
            Reply::Cancel
        }
    });
    let mut there = names(d.path());
    there.retain(|n| n != name);
    assert_eq!(there, ["precious", "to"], "something got out");
    assert_eq!(text(d.path().join("precious")), "mine");
    no_leftovers(&to);
    (d, o)
}

fn all_below(d: &Path) -> Vec<(String, fs::Metadata)> {
    let mut v = Vec::new();
    for e in fs::read_dir(d).unwrap().flatten() {
        let m = e.metadata().unwrap();
        if m.is_dir() {
            v.extend(
                all_below(&e.path()).into_iter().map(|(n, m)| (format!("{}/{n}", e.file_name().to_string_lossy()), m)),
            );
        }
        v.push((e.file_name().to_string_lossy().into_owned(), m));
    }
    v
}

#[test]
fn names_that_lead_out() {
    let good = entry(b"good", b'0', b"", 0o644, b"1");
    for bad in [&b"../evil"[..], b"a/../../evil", b"../../../../../../tmp/evil", b"x/.."] {
        let (d, o) = hostile("a.tar", &tar_of(&[entry(bad, b'0', b"", 0o644, b"bad"), good.clone()]));
        assert_eq!(o.errors.len(), 1, "{:?}", o.errors);
        assert!(o.errors[0].1.contains("leads out"));
        assert_eq!(all_below(&d.path().join("to")).iter().filter(|e| e.1.is_file()).count(), 1);
    }
    // A full path is put into the folder like any other.
    let evil = format!("{}/precious", std::env::temp_dir().display());
    let (d, o) = hostile("a.tar", &tar_of(&[entry(evil.as_bytes(), b'0', b"", 0o644, b"bad")]));
    assert!(o.errors.is_empty(), "{:?}", o.errors);
    assert!(all_below(&d.path().join("to")).iter().any(|e| e.0.ends_with("precious")));
    // The same in a ZIP archive.
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let plain = zip::write::SimpleFileOptions::default();
    for n in ["../evil", "/../evil", "a/../../evil", "good"] {
        z.start_file(n, plain).unwrap();
        z.write_all(b"1").unwrap();
    }
    let (_d, o) = hostile("a.zip", &z.finish().unwrap().into_inner());
    assert_eq!(o.errors.len(), 3, "{:?}", o.errors);
}

#[test]
fn links_that_lead_out() {
    // First a link to a folder outside, then a file through it.
    let out = |link: &[u8], kind| {
        tar_of(&[
            entry(b"way", kind, link, 0o777, b""),
            entry(b"way/evil", b'0', b"", 0o644, b"bad"),
            entry(b"way", b'0', b"", 0o644, b"over"),
        ])
    };
    for link in [&b".."[..], b"../..", b"/tmp", b"/", b"."] {
        for kind in [b'2', b'1'] {
            let (d, _) = hostile("a.tar", &out(link, kind));
            for (n, m) in all_below(&d.path().join("to")) {
                assert!(!m.is_symlink() || link == b".", "{n} was made");
            }
        }
    }
    // A hard link to a file outside would let a change here change it there.
    for link in [&b"../precious"[..], b"/etc/passwd", b"nothing"] {
        let (d, o) =
            hostile("a.tar", &tar_of(&[entry(b"h", b'1', link, 0o644, b""), entry(b"good", b'0', b"", 0o644, b"1")]));
        assert_eq!(o.errors.len(), 1, "{:?}", o.errors);
        assert_eq!(fs::metadata(d.path().join("precious")).unwrap().nlink(), 1);
    }
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    z.add_symlink("way", "../..", zip::write::SimpleFileOptions::default()).unwrap();
    z.start_file("way/evil", zip::write::SimpleFileOptions::default()).unwrap();
    z.write_all(b"1").unwrap();
    hostile("a.zip", &z.finish().unwrap().into_inner());
}

#[test]
fn devices_pipes_and_rights() {
    let (d, o) = hostile(
        "a.tar",
        &tar_of(&[
            entry(b"disk", b'4', b"", 0o666, b""),
            entry(b"tty", b'3', b"", 0o666, b""),
            entry(b"pipe", b'6', b"", 0o666, b""),
            entry(b"become-root", b'0', b"", 0o6755, b"x"),
            entry(b"locked/", b'5', b"", 0o000, b""),
            entry(b"locked/in", b'0', b"", 0o000, b"y"),
        ]),
    );
    assert_eq!(o.errors.len(), 3, "{:?}", o.errors);
    let all = all_below(&d.path().join("to"));
    let mode = |n: &str| all.iter().find(|e| e.0.ends_with(n)).map(|e| e.1.mode()).unwrap();
    assert_eq!(mode("become-root") & 0o7777, 0o755, "it would run with the rights of its owner");
    // A folder nobody may enter could not be deleted again; a file is as it was.
    assert_eq!((mode("locked") & 0o700, mode("locked/in") & 0o777), (0o700, 0));
}

#[test]
fn the_same_name_many_times() {
    let (d, o) = hostile(
        "a.tar",
        &tar_of(&[
            entry(b"x", b'0', b"", 0o644, b"first"),
            entry(b"x", b'0', b"", 0o644, b"second"),
            entry(b"x/y", b'0', b"", 0o644, b"below"),
            entry(b"d/", b'5', b"", 0o755, b""),
            entry(b"d", b'0', b"", 0o644, b"file"),
        ]),
    );
    // As with tar itself the last one counts, but only within the archive.
    let x = d.path().join("to").join(&names(&d.path().join("to"))[0]).join("x");
    assert!(["first", "second"].contains(&text(&x).as_str()), "{:?}", o.errors);
    assert!(!o.errors.is_empty());
}

#[test]
fn what_is_no_archive() {
    let d = setup();
    let a = d.path().join("x.zip");
    for (bytes, says) in [
        (&b""[..], "empty"),
        (b"PK", "not an archive"),
        (b"only text", "not an archive"),
        (&[0; 5000], "not an archive"),
    ] {
        fs::write(&a, bytes).unwrap();
        let o = unpack(&a, d.path());
        assert_eq!(o.errors.len(), 1);
        assert!(o.errors[0].1.contains(says), "{:?}", o.errors);
        assert_eq!(names(d.path()), ["x.zip"]);
    }
    let gone = unpack(&d.path().join("gone.zip"), d.path());
    assert_eq!(gone.errors.len(), 1);
    // The ending is wrong, but what is inside counts.
    let f = put(&d.path().join("f"), "1");
    good(&pack(&[&f], &d.path().join("wrong.zip"), Format::TarXz));
    fs::remove_file(&f).unwrap();
    good(&unpack(&d.path().join("wrong.zip"), d.path()));
    assert_eq!(text(&f), "1");
}

/// Cut and changed at many places: it may fail, but it must say so, leave
/// nothing half-done, write nothing outside and never crash.
#[test]
fn damaged_archives() {
    let d = setup();
    let src = d.path().join("s");
    for i in 0..12 {
        put(&src.join(format!("{}/{i}", i % 3)), &format!("{i}").repeat(300 * i));
    }
    std::thread::scope(|s| {
        for f in Format::ALL {
            let a = d.path().join(format!("x{}", f.ending()));
            good(&pack(&[&src], &a, f));
            let whole = fs::read(&a).unwrap();
            s.spawn(move || {
                let n = whole.len();
                let mut quiet = 0;
                for i in 0..60 {
                    let mut b = whole.clone();
                    let at = n * i / 60;
                    if i % 2 == 0 {
                        b.truncate(at);
                    } else {
                        let end = (at + 1 + i % 7).min(n);
                        b[at..end].iter_mut().for_each(|b| *b = !*b);
                    }
                    let (d, o) = hostile(&format!("x{}", f.ending()), &b);
                    // An archive that ends too early is never taken for whole. The
                    // checksums of ZIP and 7z also find every changed byte.
                    if o.errors.is_empty() {
                        quiet += 1;
                        // Only the zeros at the end of a TAR archive mean nothing.
                        assert!(
                            i % 2 == 1 || (f == Format::Tar && at + 1024 >= n),
                            "{f:?}: cut at {at} of {n} and nothing was said"
                        );
                    } else if let Some(r) = o.results.first() {
                        assert!(r.starts_with(d.path().join("to")));
                    }
                }
                eprintln!("{f:?}: {quiet} of 60 damaged archives were read without a complaint");
            });
        }
    });
}

#[test]
fn something_behind_the_end_of_a_gz_harms_nothing() {
    let d = setup();
    let f = put(&d.path().join("f"), "1");
    let a = d.path().join("a.tar.gz");
    good(&pack(&[&f], &a, Format::TarGz));
    fs::remove_file(&f).unwrap();
    fs::OpenOptions::new().append(true).open(&a).unwrap().write_all(&[0; 700]).unwrap();
    good(&unpack(&a, d.path()));
    assert_eq!(text(&f), "1");
}

#[test]
fn unpacking_next_to_what_is_there() {
    let d = setup();
    let f = put(&d.path().join("a.txt"), "old");
    let a = d.path().join("a.zip");
    good(&pack(&[&f], &a, Format::Zip));
    put(&f, "newer");
    let op = |own_folder| Op::Unpack { items: vec![a.clone()], to: d.path().into(), own_folder };
    for (choice, want) in [
        (Choice::Skip, vec![("a.txt", "newer")]),
        (Choice::KeepBoth, vec![("a.txt", "newer"), ("a 2.txt", "old")]),
        (Choice::Replace, vec![("a.txt", "old")]),
    ] {
        let c = choice.clone();
        let o = asked(op(false), move |_| Reply::Clash { choice: c.clone(), all: false });
        good(&o);
        for (n, t) in want {
            assert_eq!(text(d.path().join(n)), t, "{choice:?}");
        }
        if o.undo.is_some() {
            undo(o);
        }
        assert_eq!((names(d.path()).len(), text(&f)), (2, "newer".into()), "{choice:?}");
    }
    // Into a folder of its own, five times.
    for _ in 0..5 {
        good(&go(op(true)));
    }
    assert_eq!(names(d.path()), ["a", "a 2", "a 3", "a 4", "a 5", "a.txt", "a.zip"]);
}

#[test]
fn compressing_what_is_not_easy() {
    let d = setup();
    let src = d.path().join("s");
    put(&src.join("a"), "1");
    let odd = src.join(OsStr::from_bytes(b"caf\xe9"));
    fs::write(&odd, "2").unwrap();
    for f in Format::ALL {
        // The archive is inside the folder that goes into it.
        let a = src.join(format!("in{}", f.ending()));
        let o = pack(&[&src], &a, f);
        assert_eq!(o.results, std::slice::from_ref(&a), "{f:?} {:?}", o.errors);
        let to = d.path().join(format!("to{}", f.ending()));
        fs::create_dir(&to).unwrap();
        unpack(&a, &to);
        assert_eq!(text(to.join("s/a")), "1");
        assert!(!to.join("s").join(a.file_name().unwrap()).exists(), "{f:?} is in itself");
        no_leftovers(d.path());
        fs::remove_file(&a).unwrap();
    }
    // A name that is taken: nothing is replaced.
    let a = put(&d.path().join("x.zip"), "important");
    let o = pack(&[&src.join("a")], &a, Format::Zip);
    assert_eq!((o.results, text(&a)), (vec![d.path().join("x 2.zip")], "important".into()));
    // Same names from different folders.
    let b = put(&d.path().join("other/a"), "3");
    let o = pack(&[&src.join("a"), &b], &d.path().join("two.tar"), Format::Tar);
    good(&o);
    let to = d.path().join("two");
    fs::create_dir(&to).unwrap();
    good(&unpack(&o.results[0], &to));
    assert_eq!((text(to.join("two/a")), text(to.join("two/a 2"))), ("1".into(), "3".into()));
    // Nothing there, and nowhere to put it.
    let o = pack(&[&d.path().join("gone")], &d.path().join("y.zip"), Format::Zip);
    assert!(o.errors.len() == 1 && o.results.is_empty() && !d.path().join("y.zip").exists());
    assert_eq!(pack(&[&src], &d.path().join("no/such/y.zip"), Format::Zip).errors.len(), 1);
}

#[test]
fn a_file_that_cannot_be_read_is_said() {
    let d = setup();
    if rustix::process::geteuid().is_root() {
        return;
    }
    let src = d.path().join("s");
    put(&src.join("a"), "1");
    let secret = put(&src.join("secret"), "2");
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
    for f in Format::ALL {
        let a = d.path().join(format!("x{}", f.ending()));
        let o = pack(&[&src], &a, f);
        assert_eq!((o.errors.len(), &o.errors[0].0, o.results.len()), (1, &secret, 1), "{f:?}");
    }
}

#[test]
fn stopping_leaves_nothing() {
    let d = setup();
    let src = sample(d.path());
    for f in Format::ALL {
        let ready = d.path().join(format!("ready{}", f.ending()));
        good(&pack(&[&src], &ready, f));
        for after in [0u64, 1 << 20, 5 << 20] {
            for unpacking in [false, true] {
                let at = d.path().join("at");
                fs::create_dir(&at).unwrap();
                let p = Arc::new(Progress::default());
                let q = p.clone();
                let t = std::thread::spawn(move || {
                    while q.done_bytes.load(Relaxed) < after && q.phase() != ops::Phase::Done {
                        std::hint::spin_loop();
                    }
                    q.cancel.store(true, Relaxed);
                });
                let op = if unpacking {
                    Op::Unpack { items: vec![ready.clone()], to: at.clone(), own_folder: false }
                } else {
                    making(&[&src], &at.join(format!("x{}", f.ending())), f, None)
                };
                let o = ops::run(op, &p, false);
                t.join().unwrap();
                assert_eq!(names(&at).len(), o.results.len(), "{f:?} {after} {:?}", names(&at));
                assert!(o.cancelled || !o.results.is_empty());
                fs::remove_dir_all(&at).unwrap();
            }
        }
    }
}
