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
        for kind in *b"21" {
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
        (Choice::KeepBoth, vec![("a.txt", "newer"), ("a_2.txt", "old")]),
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
    assert_eq!(names(d.path()), ["a", "a.txt", "a.zip", "a_2", "a_3", "a_4", "a_5"]);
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
    assert_eq!((o.results, text(&a)), (vec![d.path().join("x_2.zip")], "important".into()));
    // Same names from different folders.
    let b = put(&d.path().join("other/a"), "3");
    let o = pack(&[&src.join("a"), &b], &d.path().join("two.tar"), Format::Tar);
    good(&o);
    let to = d.path().join("two");
    fs::create_dir(&to).unwrap();
    good(&unpack(&o.results[0], &to));
    assert_eq!((text(to.join("two/a")), text(to.join("two/a_2"))), ("1".into(), "3".into()));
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

// ------------------------------------------------------- single files out of it

fn taking(archive: &Path, chosen: &[&str], to: &Path) -> Op {
    Op::TakeOut { archive: archive.into(), names: chosen.iter().map(|s| s.to_string()).collect(), to: to.into() }
}
fn take(archive: &Path, chosen: &[&str], to: &Path) -> Outcome {
    asked(taking(archive, chosen, to), no_questions)
}
/// An empty folder `name` in this one.
fn empty(d: &Path, name: &str) -> PathBuf {
    let to = d.join(name);
    fs::create_dir(&to).unwrap();
    to
}
fn listed(a: &Path) -> Vec<platter::core::archive::list::Item> {
    let c = platter::core::archive::list::Contents::default();
    platter::core::archive::list::read(a, &c, || ()).unwrap();
    c.items.into_inner().unwrap()
}
/// Files with these names and contents.
fn zip_of(at: &Path, files: &[(&str, &str)]) {
    let mut z = zip::ZipWriter::new(fs::File::create(at).unwrap());
    for (name, data) in files {
        z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(data.as_bytes()).unwrap();
    }
    z.finish().unwrap();
}

#[test]
fn single_files_and_folders_out_of_every_format() {
    let d = setup();
    let src = sample(d.path());
    std::thread::scope(|s| {
        for f in Format::ALL {
            let (src, d) = (&src, d.path());
            s.spawn(move || {
                let at = empty(d, &format!("out {}", f.ending()));
                let a = at.join(format!("x{}", f.ending()));
                good(&pack(&[src], &a, f));
                let before = fs::read(&a).unwrap();
                let to = empty(&at, "to");
                // The names are those on the list.
                let there: Vec<String> = listed(&a).into_iter().map(|i| i.name).collect();
                let want = ["Some things/noise", "Some things/deep/er/日本語 ü.txt", "Some things/run.sh"];
                assert!(want.iter().all(|w| there.contains(&w.to_string())), "{f:?} {there:?}");
                let o = take(&a, &want, &to);
                good(&o);
                assert_eq!(names(&to), ["noise", "run.sh", "日本語 ü.txt"], "{f:?}");
                assert_eq!(fs::read(to.join("noise")).unwrap(), fs::read(src.join("noise")).unwrap());
                assert_eq!(text(to.join("日本語 ü.txt")), "deep");
                assert_eq!(fs::metadata(to.join("run.sh")).unwrap().mode() & 0o777, 0o755);
                assert_eq!(o.results.len(), 3);
                undo(o);
                assert_eq!(names(&to), Vec::<String>::new());
                // A folder with all that is in it, also if some of that is
                // chosen as well. An empty file and an empty folder.
                let two = ["Some things/empty", "Some things/nothing in here"];
                good(&take(&a, &two, &to));
                assert_eq!(names(&to), ["empty", "nothing in here"], "{f:?}");
                let o = take(&a, &["Some things/deep", "Some things/deep/er"], &to);
                assert_eq!(names(&to), ["deep", "empty", "nothing in here"], "{f:?} {:?}", o.errors);
                assert_eq!(text(to.join("deep/er/日本語 ü.txt")), "deep");
                // This one points to a file that is not in the folder.
                assert_eq!(names(&to.join("deep/er")), ["日本語 ü.txt"]);
                assert_eq!(o.errors.len(), 1, "{f:?} {:?}", o.errors);
                assert!(o.errors[0].1.contains("not chosen"));
                undo(o);
                // Together with that file it is fine.
                let more = empty(&at, "more");
                good(&take(&a, &["Some things/deep", "Some things/empty"], &more));
                assert_eq!(text(more.join("deep/er/up")), "");
                // All of it is the same as extracting the archive.
                good(&take(&a, &["Some things"], &to));
                same(src, &to.join("Some things"));
                no_leftovers(&to);
                assert_eq!(fs::read(&a).unwrap(), before);
            });
        }
    });
}

#[test]
fn chosen_files_whose_name_is_taken() {
    let d = setup();
    let a = d.path().join("a.zip");
    zip_of(&a, &[("one/x.txt", "1"), ("two/x.txt", "2"), ("three/y.txt", "3")]);
    // Folders that are only in the names of files are on the list as well.
    let folders: Vec<String> = listed(&a).into_iter().filter(|i| i.dir).map(|i| i.name).collect();
    assert_eq!(folders, ["one", "two", "three"]);
    let to = empty(d.path(), "to");
    // Both have the same name, and both are wanted.
    good(&take(&a, &["one/x.txt", "two/x.txt"], &to));
    assert_eq!(names(&to), ["x.txt", "x_2.txt"]);
    assert_eq!((text(to.join("x.txt")), text(to.join("x_2.txt"))), ("1".into(), "2".into()));
    // What was there before is asked about, and stays as it is until then.
    put(&to.join("y.txt"), "mine");
    for (choice, now) in [(Choice::Skip, "mine"), (Choice::Cancel, "mine"), (Choice::Replace, "3")] {
        let o = asked(taking(&a, &["three/y.txt"], &to), move |q| {
            assert!(matches!(q, Question::Clash(_)), "{q:?}");
            Reply::Clash { choice: choice.clone(), all: false }
        });
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert_eq!((text(to.join("y.txt")), names(&to).len()), (now.into(), 3));
        if now == "3" {
            undo(o);
            assert_eq!(text(to.join("y.txt")), "mine");
        }
    }
    no_leftovers(&to);
}

#[test]
fn chosen_links_and_second_names() {
    let d = setup();
    let a = d.path().join("a.tar");
    let bytes = tar_of(&[
        entry(b"in/file", b'0', b"", 0o644, b"data"),
        entry(b"in/second", b'1', b"in/file", 0o644, b""),
        entry(b"in/third", b'1', b"in/second", 0o644, b""),
        entry(b"in/lost", b'1', b"in/nowhere", 0o644, b""),
        entry(b"in/link", b'2', b"file", 0o777, b""),
        entry(b"in/sub/up", b'2', b"../file", 0o777, b""),
        entry(b"in/sub/here", b'2', b"f", 0o777, b""),
        entry(b"in/sub/f", b'0', b"", 0o644, b"f"),
        entry(b"in/out", b'2', b"/etc/passwd", 0o777, b""),
    ]);
    fs::write(&a, bytes).unwrap();
    let to = empty(d.path(), "to");
    // The contents come with the first name, which is not wanted here.
    good(&take(&a, &["in/second"], &to));
    assert_eq!((names(&to), text(to.join("second"))), (vec!["second".into()], "data".into()));
    good(&take(&a, &["in/third"], &to));
    assert_eq!((names(&to).len(), text(to.join("third"))), (2, "data".into()));
    let o = take(&a, &["in/lost"], &to);
    assert!(o.errors.len() == 1 && o.errors[0].1.contains("not in the archive"), "{:?}", o.errors);
    // A link without what it points to would be broken, or show another file.
    put(&to.join("file"), "another one");
    for lone in ["in/link", "in/sub/up", "in/out"] {
        let o = take(&a, &[lone], &to);
        assert_eq!(o.errors.len(), 1, "{lone}: {:?}", o.errors);
        assert_eq!(names(&to), ["file", "second", "third"], "{lone}");
    }
    // Together they are fine.
    let both = empty(d.path(), "both");
    good(&take(&a, &["in/link", "in/file"], &both));
    assert_eq!((names(&both), text(both.join("link"))), (vec!["file".into(), "link".into()], "data".into()));
    let o = take(&a, &["in/sub"], &both);
    assert_eq!((names(&both.join("sub")), o.errors.len()), (vec!["f".into(), "here".into()], 1));
    assert_eq!(text(both.join("sub/here")), "f");
    no_leftovers(&to);
    no_leftovers(&both);
}

#[test]
fn chosen_files_never_lead_out() {
    let d = setup();
    put(&d.path().join("precious"), "mine");
    let a = d.path().join("a.tar");
    let evil = entry(b"../precious", b'0', b"", 0o644, b"bad");
    fs::write(&a, tar_of(&[evil, entry(b"x/fine", b'0', b"", 0o6755, b"1")])).unwrap();
    let to = empty(d.path(), "to");
    let o = take(&a, &["../precious"], &to);
    assert!(o.errors.len() == 1 && o.errors[0].1.contains("leads out"), "{:?}", o.errors);
    // One that is not wanted is no reason for a message.
    good(&take(&a, &["x/fine"], &to));
    assert_eq!(fs::metadata(to.join("fine")).unwrap().mode() & 0o7000, 0);
    // Neither do names that were never on a list.
    for odd in ["..", ".", "", "/", "../../etc/passwd", "x/../../precious"] {
        let o = take(&a, &[odd], &to);
        assert!(o.results.is_empty(), "{odd:?}");
    }
    assert_eq!((names(&to), text(d.path().join("precious"))), (vec!["fine".into()], "mine".into()));
    assert_eq!(names(d.path()), ["a.tar", "precious", "to"]);
}

#[test]
fn single_files_with_a_password() {
    let d = setup();
    let src = sample(d.path());
    for f in [Format::Zip, Format::SevenZ] {
        let a = d.path().join(format!("locked{}", f.ending()));
        good(&go(making(&[&src], &a, f, Some("sesame"))));
        let to = empty(d.path(), &format!("to{}", f.ending()));
        let op = taking(&a, &["Some things/a file.txt", "Some things/noise"], &to);
        let mut tries = 0;
        let o = asked(op, move |q| match q {
            Question::Password { wrong, .. } => {
                tries += 1;
                assert_eq!(*wrong, tries > 1);
                Reply::Password(if tries == 1 { "no" } else { "sesame" }.into())
            }
            q => panic!("{q:?}"),
        });
        good(&o);
        assert_eq!(names(&to), ["a file.txt", "noise"], "{f:?}");
        assert_eq!(text(to.join("a file.txt")), "hello");
        let o = asked(taking(&a, &["Some things/run.sh"], &to), |_| Reply::Cancel);
        assert!(o.cancelled && names(&to).len() == 2);
    }
    // Only what is locked needs it.
    let a = d.path().join("locked.zip");
    let mut z = zip::ZipWriter::new_append(fs::File::options().read(true).write(true).open(&a).unwrap()).unwrap();
    z.start_file("open.txt", zip::write::SimpleFileOptions::default()).unwrap();
    z.write_all(b"open").unwrap();
    z.finish().unwrap();
    let to = empty(d.path(), "to");
    good(&take(&a, &["open.txt"], &to));
    assert_eq!(text(to.join("open.txt")), "open");
}

#[test]
fn single_files_out_of_a_damaged_archive() {
    let d = setup();
    let a = d.path().join("a.zip");
    zip_of(&a, &[("in/bad", &"good text ".repeat(50)), ("in/fine", "fine"), ("else", "else")]);
    let mut b = fs::read(&a).unwrap();
    // In the middle of the first file.
    let at = b.windows(6).position(|w| w == b"in/bad").unwrap() + 12;
    b[at..at + 8].iter_mut().for_each(|b| *b ^= 0x55);
    fs::write(&a, b).unwrap();
    let to = empty(d.path(), "to");
    good(&take(&a, &["in/fine"], &to));
    assert_eq!(text(to.join("fine")), "fine");
    let o = take(&a, &["in/bad", "else"], &to);
    assert!(o.errors.len() == 1 && o.errors[0].1.contains("damaged"), "{:?}", o.errors);
    assert_eq!(names(&to), ["else", "fine"]);
    // A folder says that something is missing in it.
    let o = take(&a, &["in"], &to);
    assert_eq!((names(&to), o.errors.len()), (vec!["else".into(), "fine".into(), "in (incomplete)".into()], 1));
    assert_eq!(names(&to.join("in (incomplete)")), ["fine"]);
    // Another archive is there by now.
    let o = take(&a, &["gone", "else/deeper"], &to);
    assert_eq!(o.errors.len(), 2, "{:?}", o.errors);
    assert!(o.errors.iter().all(|e| e.1.contains("could not be found")) && o.results.is_empty());
    no_leftovers(&to);
}

#[test]
fn single_files_out_of_7z_blocks() {
    let d = setup();
    let src = d.path().join("many");
    for i in 0..40 {
        put(&src.join(format!("{i:02}")), &format!("number {i} ").repeat(2000));
    }
    let a = d.path().join("a.7z");
    good(&pack(&[&src], &a, Format::SevenZ));
    for (n, chosen) in
        [&["many/00"][..], &["many/39"], &["many/07", "many/21"], &["many/00", "many/39"]].into_iter().enumerate()
    {
        let to = empty(d.path(), &format!("to{n}"));
        good(&take(&a, chosen, &to));
        let want: Vec<&str> = chosen.iter().map(|c| &c[5..]).collect();
        assert_eq!(names(&to), want);
        for w in want {
            assert_eq!(fs::read(to.join(w)).unwrap(), fs::read(src.join(w)).unwrap());
        }
    }
    // Damaged at many places, a chosen file is either whole or not there.
    let whole = fs::read(&a).unwrap();
    let to = empty(d.path(), "to");
    for at in (32..whole.len()).step_by((whole.len() / 60).max(1)) {
        let mut b = whole.clone();
        b[at] ^= 0xff;
        fs::write(&a, b).unwrap();
        let o = asked(taking(&a, &["many/20", "many/30"], &to), |_| Reply::Cancel);
        assert!(o.cancelled || !o.errors.is_empty() || o.results.len() == 2, "{at}: nothing was said");
        for n in names(&to) {
            assert_eq!(fs::read(to.join(&n)).unwrap(), fs::read(src.join(&n)).unwrap(), "{at}");
            fs::remove_file(to.join(&n)).unwrap();
        }
    }
}

#[test]
fn old_names_with_backslashes_have_folders() {
    let d = setup();
    let a = d.path().join("a.zip");
    zip_of(&a, &[("dir\\sub\\f.txt", "f"), ("dir\\g.txt", "g")]);
    // Made on DOS, as the list at the end says.
    let mut b = fs::read(&a).unwrap();
    let central: Vec<usize> = (0..b.len() - 4).filter(|i| b[*i..].starts_with(b"PK\x01\x02")).collect();
    for i in central {
        b[i + 5] = 0;
        b[i + 38..i + 42].fill(0);
    }
    fs::write(&a, b).unwrap();
    let all: Vec<String> = listed(&a).into_iter().map(|i| i.name).collect();
    assert_eq!(all, ["dir", "dir/sub", "dir/sub/f.txt", "dir/g.txt"]);
    let to = empty(d.path(), "to");
    good(&take(&a, &["dir/sub"], &to));
    assert_eq!(text(to.join("sub/f.txt")), "f");
}

#[test]
fn taking_out_can_be_stopped_and_tried_again() {
    let d = setup();
    let src = sample(d.path());
    for f in [Format::Zip, Format::SevenZ, Format::TarGz] {
        let a = d.path().join(format!("a{}", f.ending()));
        good(&pack(&[&src], &a, f));
        let to = empty(d.path(), &format!("to{}", f.ending()));
        let p = Progress::default();
        p.cancel.store(true, Relaxed);
        let o = ops::run(taking(&a, &["Some things/noise"], &to), &p, false);
        assert!(o.cancelled && names(&to).is_empty(), "{f:?} {:?}", names(&to));
        // The archive is not there for a moment.
        let away = d.path().join("away");
        fs::rename(&a, &away).unwrap();
        let o = take(&a, &["Some things/noise"], &to);
        assert_eq!((o.errors.len(), names(&to).len()), (1, 0));
        fs::rename(&away, &a).unwrap();
        good(&go(*o.again.expect("can be tried again")));
        assert_eq!(names(&to), ["noise"]);
    }
    // One compressed file is all there is, whatever the list calls it.
    let gz = d.path().join("notes.txt.gz");
    let mut z = flate2::write::GzEncoder::new(fs::File::create(&gz).unwrap(), flate2::Compression::fast());
    z.write_all(b"notes").unwrap();
    z.finish().unwrap();
    let to = empty(d.path(), "to");
    good(&take(&gz, &["another name"], &to));
    assert_eq!(text(to.join("notes.txt")), "notes");
}

/// Some programs leave out the empty blocks at the end. If it was compressed, the
/// end of that says that nothing is missing.
#[test]
fn a_compressed_tar_without_the_mark_at_its_end() {
    let d = setup();
    let mut b = tar::Builder::new(Vec::new());
    for n in ["one", "two"] {
        b.append_path_with_name(put(&d.path().join(n), n), format!("s/{n}")).unwrap();
    }
    let whole = b.into_inner().unwrap();
    let bare = &whole[..whole.len() - 1024];
    let gz = {
        let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(bare).unwrap();
        z.finish().unwrap()
    };
    let zst = zstd::encode_all(bare, 1).unwrap();
    for (name, bytes) in [("a.tar.gz", gz), ("b.tar.zst", zst)] {
        for cut in [0, 1, 5] {
            let a = d.path().join(name);
            fs::write(&a, &bytes[..bytes.len() - cut]).unwrap();
            let to = d.path().join(format!("{name} {cut}"));
            fs::create_dir(&to).unwrap();
            let o = go(Op::Unpack { items: vec![a], to: to.clone(), own_folder: false });
            if cut == 0 {
                assert!(o.errors.is_empty(), "{name}: {:?}", o.errors);
                assert_eq!(names(&to.join("s")), ["one", "two"]);
            } else {
                assert_eq!(o.errors.len(), 1, "{name}, {cut} bytes are missing");
            }
        }
    }
}

/// A RAR archive as simple as they get: nothing is compressed. No program that
/// makes them is free, so it is put together here.
fn a_rar(files: &[(&str, &[u8])]) -> Vec<u8> {
    let crc = |b: &[u8]| {
        let mut c = flate2::Crc::new();
        c.update(b);
        c.sum()
    };
    let block = |rest: Vec<u8>| [&(crc(&rest) as u16).to_le_bytes()[..], &rest].concat();
    let mut out = b"Rar!\x1a\x07\0".to_vec();
    out.extend(block([&[0x73, 0, 0, 13, 0][..], &[0; 6]].concat()));
    for (name, text) in files {
        let mut h = vec![0x74];
        h.extend(0x8000u16.to_le_bytes());
        h.extend((32 + name.len() as u16).to_le_bytes());
        let size = (text.len() as u32).to_le_bytes();
        h.extend([size, size].concat());
        h.push(3); // Made on Unix.
        h.extend(crc(text).to_le_bytes());
        h.extend((40u32 << 25 | 1 << 21 | 1 << 16).to_le_bytes());
        h.extend([20, 0x30]); // Stored as it is.
        h.extend((name.len() as u16).to_le_bytes());
        h.extend(0o100_644u32.to_le_bytes());
        h.extend(name.as_bytes());
        out.extend(block(h));
        out.extend(*text);
    }
    out.extend(block(vec![0x7b, 0, 0x40, 7, 0]));
    out
}

/// The real `unrar`, if it is installed.
#[test]
fn single_files_out_of_a_rar_archive() {
    if std::process::Command::new("unrar").output().is_err() {
        return eprintln!("not tried, there is no unrar");
    }
    let d = setup();
    let a = d.path().join("a.rar");
    let all: [(&str, &[u8]); 6] = [
        ("in/one", b"1"),
        ("in/two three", b"23"),
        ("in/deep/four", b"4"),
        ("*", b"star"),
        ("one", b"another one"),
        ("@list", b"at"),
    ];
    fs::write(&a, a_rar(&all)).unwrap();
    let to = d.path().join("all");
    fs::create_dir(&to).unwrap();
    let o = go(Op::Unpack { items: vec![a.clone()], to: to.clone(), own_folder: false });
    assert!(o.errors.is_empty(), "{:?}", o.errors);
    assert_eq!(names(&to.join("a")), ["*", "@list", "in", "one"]);
    for (k, (chosen, get)) in [
        (vec!["in/one"], vec!["one"]),
        (vec!["one"], vec!["one"]),
        (vec!["in"], vec!["in"]),
        (vec!["in/deep", "in/two three"], vec!["deep", "two three"]),
        (vec!["*"], vec!["*"]),
        (vec!["@list", "one"], vec!["@list", "one"]),
    ]
    .into_iter()
    .enumerate()
    {
        let to = d.path().join(format!("to {k}"));
        fs::create_dir(&to).unwrap();
        let names_of = chosen.iter().map(|s| s.to_string()).collect();
        let o = go(Op::TakeOut { archive: a.clone(), names: names_of, to: to.clone() });
        assert!(o.errors.is_empty(), "{chosen:?}: {:?}", o.errors);
        assert_eq!(names(&to), get, "{chosen:?}");
        match k {
            0 => assert_eq!(text(to.join("one")), "1"),
            1 => assert_eq!(text(to.join("one")), "another one"),
            2 => assert_eq!(text(to.join("in/deep/four")), "4"),
            _ => {}
        }
    }
    no_leftovers(d.path());
}

/// The same with a password. `in/one` and `two`, made once and kept here, as the
/// cipher would be a lot of code for a test.
#[test]
fn a_rar_archive_with_a_password() {
    if std::process::Command::new("unrar").output().is_err() {
        return eprintln!("not tried, there is no unrar");
    }
    const LOCKED: &str = "526172211a0700cf907300000d0000000000000079b07404842e00100000000a00000003e2ebadda000021501d300600a481\
        0000696e2f6f6e65506c6174746572535fd8b04f81ba0e515c3ee58d20a58c3463037404842b00100000000b00000003a46d\
        ad93000021501d300300a481000074776f506c6174746572539beead3969f38266f4662d5d74386ce4c43d7b00400700";
    let bytes: Vec<u8> =
        (0..LOCKED.len()).step_by(2).map(|k| u8::from_str_radix(&LOCKED[k..k + 2], 16).unwrap()).collect();
    let d = setup();
    let a = d.path().join("a.rar");
    fs::write(&a, bytes).unwrap();
    let mut tries = 0;
    let op = Op::Unpack { items: vec![a.clone()], to: d.path().into(), own_folder: true };
    let o = asked(op, move |q| match q {
        Question::Password { wrong, .. } => {
            tries += 1;
            assert_eq!(*wrong, tries > 1);
            Reply::Password(if tries == 1 { "no" } else { "geheim ü" }.into())
        }
        q => panic!("{q:?}"),
    });
    assert!(o.errors.is_empty(), "{:?}", o.errors);
    assert_eq!(
        (text(d.path().join("a/in/one")), text(d.path().join("a/two"))),
        ("the first\n".into(), "the second\n".into())
    );
    no_leftovers(d.path());
}
