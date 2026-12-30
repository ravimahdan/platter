//! A drive that fills up while something is written to it. Never the real
//! one: these only run where `PLATTER_SMALL` names a folder on a tiny file
//! system of its own, as `scripts/test-full-disk.sh` makes it.

use std::fs;
use std::path::{Path, PathBuf};

use platter::core::archive::{Format, Level, pack::Making};
use platter::core::ops::{self, Conflict, Op};
use platter::core::{files, trash};

mod common;
use common::*;

/// The tiny drive, emptied. `None`: skip.
fn small() -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var_os("PLATTER_SMALL")?);
    let s = rustix::fs::statvfs(&d).unwrap();
    assert!(s.f_blocks * s.f_frsize <= 64 << 20, "this drive is not tiny, so it must not be filled");
    for e in fs::read_dir(&d).unwrap().flatten() {
        if e.path().is_dir() { fs::remove_dir_all(e.path()).unwrap() } else { fs::remove_file(e.path()).unwrap() }
    }
    Some(d)
}

fn noise(p: &Path, kib: usize) -> PathBuf {
    let mut x = kib as u32 | 1;
    let b: Vec<u8> = std::iter::repeat_with(|| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as u8
    })
    .take(kib << 10)
    .collect();
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, b).unwrap();
    p.into()
}

/// Leave only so much room.
fn fill(small: &Path, leave_kib: u64) {
    let s = rustix::fs::statvfs(small).unwrap();
    let free = s.f_bavail * s.f_frsize / 1024;
    noise(&small.join("filler"), (free - leave_kib) as usize);
}

/// One after the other: there is only one tiny drive.
#[test]
fn a_tiny_drive() {
    let Some(small) = small() else {
        eprintln!("skipped: PLATTER_SMALL is not set, see scripts/test-full-disk.sh");
        return;
    };
    the_shared_trash(&small);
    a_full_drive(small);
}

/// `.Trash` at the top of a drive, made for all of its users.
fn the_shared_trash(small: &Path) {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let me = rustix::process::getuid().as_raw();
    let (shared, own) = (small.join(".Trash"), small.join(format!(".Trash-{me}")));
    let round = |where_to: &Path| {
        let f = put(&small.join("sub/a.txt"), "a");
        let o = go(Op::Trash(vec![f.clone()]));
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert!(!f.exists() && where_to.join("files/a.txt").exists(), "{where_to:?}");
        assert!(text(where_to.join("info/a.txt.trashinfo")).contains("Path=sub/a.txt"));
        let o = undo(o);
        assert!(o.errors.is_empty() && f.exists(), "{:?}", o.errors);
    };
    // Safe only if nobody can remove what belongs to others, and if it is no link.
    fs::create_dir(&shared).unwrap();
    fs::set_permissions(&shared, fs::Permissions::from_mode(0o777)).unwrap();
    round(&own);
    fs::set_permissions(&shared, fs::Permissions::from_mode(0o1777)).unwrap();
    round(&shared.join(me.to_string()));
    fs::remove_dir_all(&shared).unwrap();
    fs::remove_dir_all(&own).unwrap();
    symlink("/tmp", &shared).unwrap();
    round(&own);
    fs::remove_file(&shared).unwrap();
    // Something else has the name of the Trash: said, and nothing is lost.
    fs::remove_dir_all(&own).unwrap();
    symlink("/tmp", &own).unwrap();
    let f = small.join("sub/a.txt");
    let o = go(Op::Trash(vec![f.clone()]));
    assert!(o.errors[0].1.contains("not a real folder") && f.exists());
    fs::remove_file(&own).unwrap();
    fs::remove_dir_all(small.join("sub")).unwrap();
}

fn a_full_drive(small: PathBuf) {
    let d = setup();
    let full = |o: &ops::Outcome, what: &str| {
        assert!(!o.errors.is_empty(), "{what}: nothing was said");
        let said = o.errors.iter().map(|e| e.1.to_lowercase()).collect::<String>();
        assert!(
            said.contains("full") || said.contains("room") || said.contains("space") || said.contains("free"),
            "{what}: {:?}",
            o.errors
        );
        no_leftovers(&small);
    };

    // Known before it starts: nothing is written at all.
    let big = noise(&d.path().join("big"), 20 << 10);
    for moving in [false, true] {
        let o =
            if moving { mv(&[&big], &small, Conflict::KeepBoth) } else { copy(&[&big], &small, Conflict::KeepBoth) };
        full(&o, "too large");
        assert_eq!((names(&small), fs::metadata(&big).unwrap().len()), (vec![], 20 << 20));
    }

    // Found out on the way, as someone else takes all the room meanwhile.
    in_time(|| {
        let small = self::small().unwrap();
        let src = d.path().join("src");
        let whole: Vec<_> = (0..10).map(|i| fs::read(noise(&src.join(format!("{i}")), 100 + i)).unwrap()).collect();
        fill(&small, 1500);
        let op = Op::Move { items: vec![src.clone()], to: small.clone(), conflict: Conflict::KeepBoth };
        let o = while_paused(op, &ops::Progress::default(), items(2), || {
            let mut taken = 0;
            while fs::write(small.join(format!("taker.{taken}")), [1; 4096]).is_ok() {
                taken += 1;
                assert!(taken < 2000, "this drive is never full");
            }
        })?;
        full(&o, "someone else took the room");
        for (i, b) in whole.iter().enumerate() {
            assert!(fs::read(src.join(format!("{i}"))).is_ok_and(|now| now == *b), "{i} is no longer whole");
        }
        Some(())
    });

    // Archives, both ways.
    let small = self::small().unwrap();
    let a = d.path().join("a.tar");
    let o = go(Op::Pack(Making {
        items: vec![big.clone()],
        to: a.clone(),
        format: Format::Tar,
        level: Level::Fast,
        password: None,
    }));
    assert!(o.errors.is_empty());
    full(&go(Op::Unpack { items: vec![a.clone()], to: small.clone(), own_folder: true }), "unpacking");
    assert_eq!(names(&small), Vec::<String>::new());
    let chosen = vec![big.file_name().unwrap().to_string_lossy().into_owned()];
    full(&go(Op::TakeOut { archive: a, names: chosen, to: small.clone() }), "taking out");
    assert_eq!(names(&small), Vec::<String>::new());
    for f in Format::ALL {
        let o = go(Op::Pack(Making {
            items: vec![big.clone()],
            to: small.join("a"),
            format: f,
            level: Level::Fast,
            password: None,
        }));
        full(&o, "packing");
        assert_eq!(names(&small), Vec::<String>::new());
    }

    // Settings: the old ones stay whole.
    let f = small.join("settings");
    files::write(&f, b"old").unwrap();
    fill(&small, 0);
    assert!(files::write(&f, &[1; 100_000]).is_err());
    assert_eq!((text(&f), names(&small)), ("old".into(), vec!["filler".to_string(), "settings".into()]));
    // With no room left things can still be deleted, and names changed.
    ops::rename(&f, "renamed").unwrap();
    let o = go(Op::Delete(vec![small.join("renamed")]));
    assert!(o.errors.is_empty(), "{:?}", o.errors);
    let o = go(Op::Trash(vec![small.join("filler")]));
    if o.errors.is_empty() {
        assert!(!trash::list(&[trash::home_trash()]).entries.is_empty() || !names(&small).is_empty());
    } else {
        assert!(small.join("filler").exists(), "neither here nor in the Trash");
    }
}
