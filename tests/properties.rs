//! What must hold for any name and any order of steps, tried with many that
//! nobody would think of. A failure is made as small as possible and printed.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use platter::core::archive::{Format, Level, pack::Making};
use platter::core::config::Config;
use platter::core::ops::{self, Conflict, Op};
use platter::core::{bookmarks, fmt, listing, thumbs, trash};
use proptest::prelude::*;

mod common;
use common::*;

/// They share one Trash, so one at a time.
static TRASH: Mutex<()> = Mutex::new(());

/// Any name Linux allows: all bytes but `/` and zero.
fn name() -> impl Strategy<Value = OsString> {
    prop_oneof![
        "[ -.0-~]{1,40}".prop_map(OsString::from),
        "\\PC{1,30}".prop_map(|s| OsString::from(s.replace('/', "_"))),
        proptest::collection::vec(1u8..=255, 1..60)
            .prop_map(|v| OsString::from_vec(v.into_iter().map(|b| if b == b'/' { b'_' } else { b }).collect())),
    ]
    .prop_filter("not a name", |n| n != "." && n != ".." && n.len() < 250 && !n.as_bytes().contains(&0))
}

/// Everything below a folder: the contents of files, `None` for a folder.
fn tree(d: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    fn walk(d: &Path, top: &Path, out: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
        for e in fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            let dir = e.file_type().unwrap().is_dir();
            out.insert(p.strip_prefix(top).unwrap().into(), (!dir).then(|| fs::read(&p).unwrap()));
            if dir {
                walk(&p, top, out);
            }
        }
    }
    let mut m = BTreeMap::new();
    walk(d, d, &mut m);
    m
}

fn plant(at: &Path, files: &[(OsString, OsString, Vec<u8>)]) {
    fs::create_dir_all(at).unwrap();
    for (dir, name, data) in files {
        let _ = fs::create_dir(at.join(dir));
        let _ = fs::write(at.join(dir).join(name), data);
    }
}

fn files() -> impl Strategy<Value = Vec<(OsString, OsString, Vec<u8>)>> {
    proptest::collection::vec((name(), name(), proptest::collection::vec(any::<u8>(), 0..200)), 1..8)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn copying_and_taking_it_back(files in files()) {
        let d = setup();
        let (src, to) = (d.path().join("src"), d.path().join("to"));
        plant(&src, &files);
        fs::create_dir(&to).unwrap();
        let before = tree(&src);
        let o = copy(&[&src], &to, Conflict::KeepBoth);
        prop_assert!(o.errors.is_empty(), "{:?}", o.errors);
        prop_assert_eq!(&tree(&to.join("src")), &before);
        prop_assert_eq!(&tree(&src), &before);
        undo(o);
        prop_assert_eq!(names(&to).len(), 0);
    }

    /// Whatever is moved onto whatever: no contents ever get lost.
    #[test]
    fn nothing_is_lost(a in files(), b in files(), how in 0..4usize, moving in any::<bool>()) {
        let _one = TRASH.lock().unwrap_or_else(PoisonError::into_inner);
        let d = setup();
        let (src, to) = (d.path().join("1/x"), d.path().join("2"));
        plant(&src, &a);
        plant(&to.join("x"), &b);
        let all = || {
            let mut v: Vec<Vec<u8>> = tree(d.path()).into_values().chain(tree(&trash::home_trash().join("files")).into_values()).flatten().collect();
            v.sort();
            v.dedup();
            v
        };
        let before = all();
        let (was_a, was_b) = (tree(&src), tree(&to));
        let c = [Conflict::KeepBoth, Conflict::Replace, Conflict::Skip, Conflict::Merge][how];
        let o = if moving { mv(&[&src], &to, c) } else { copy(&[&src], &to, c) };
        prop_assert!(o.errors.is_empty(), "{:?}", o.errors);
        let after = all();
        prop_assert!(before.iter().all(|x| after.contains(x)));
        // And one step back is really back.
        if o.undo.is_some() {
            let u = undo(o);
            prop_assert!(u.errors.is_empty(), "{:?}", u.errors);
        }
        prop_assert_eq!(tree(&src), was_a);
        prop_assert_eq!(tree(&to), was_b);
    }

    #[test]
    fn trash_and_back(n in name(), data in proptest::collection::vec(any::<u8>(), 0..50)) {
        let _one = TRASH.lock().unwrap_or_else(PoisonError::into_inner);
        let d = setup();
        let f = d.path().join(&n);
        fs::write(&f, &data).unwrap();
        let o = go(Op::Trash(vec![f.clone()]));
        prop_assert!(o.errors.is_empty(), "{:?}", o.errors);
        prop_assert!(fs::symlink_metadata(&f).is_err());
        let now = o.undo.as_ref().unwrap().trashed[0].now.clone();
        let o = go(Op::Restore { items: vec![now], conflict: Conflict::KeepBoth });
        prop_assert!(o.errors.is_empty(), "{:?}", o.errors);
        prop_assert_eq!(fs::read(&f).unwrap(), data);
    }

    #[test]
    fn archives_keep_names_and_contents(files in files(), f in 0..Format::ALL.len()) {
        let f = Format::ALL[f];
        let d = setup();
        let src = d.path().join("src");
        plant(&src, &files);
        let to = d.path().join(format!("x{}", f.ending()));
        let o = go(Op::Pack(Making { items: vec![src.clone()], to: to.clone(), format: f, level: Level::Fast, password: None }));
        let before = tree(&src);
        // ZIP and 7z keep names as text only: others are left out, and that is said.
        let text = |p: &Path| p.to_str().is_some();
        let odd = before.keys().filter(|p| !text(p)).count();
        if ![Format::Zip, Format::SevenZ].contains(&f) {
            prop_assert!(o.errors.is_empty(), "{:?}: {:?}", f, o.errors);
        } else if odd > 0 {
            prop_assert!(!o.errors.is_empty());
        }
        let out = d.path().join("out");
        fs::create_dir(&out).unwrap();
        let u = go(Op::Unpack { items: vec![to], to: out.clone(), own_folder: false });
        let mut want = before;
        if [Format::Zip, Format::SevenZ].contains(&f) {
            want.retain(|p, _| text(p));
        }
        prop_assert!(u.errors.is_empty(), "{:?}: {:?}", f, u.errors);
        prop_assert_eq!(tree(&out.join("src")), want);
    }

    #[test]
    fn names_are_written_and_read(n in name(), dir in name()) {
        let p = Path::new("/").join(&dir).join(&n);
        prop_assert_eq!(&trash::decode(&trash::encode(&p)), &p);
        let uri = thumbs::uri(&p);
        prop_assert_eq!(trash::decode(uri.strip_prefix("file://").unwrap()), p.clone());
        let c = Config { tabs: vec![p.clone()], pinned: vec![p], ..Config::default() };
        prop_assert_eq!(Config::parse(&c.text()), c);
    }

    /// Whatever is in a file, reading it must not panic.
    #[test]
    fn nonsense_in_settings(s in "\\PC{0,300}", k in "[a-z_]{1,14}") {
        Config::parse(&s);
        let c = Config::parse(&format!("{k} = {s}"));
        prop_assert_eq!(Config::parse(&c.text()), c);
        bookmarks::parse(&s);
        trash::decode(&s);
        fmt::name(Path::new(&s));
    }

    #[test]
    fn a_free_name_is_free(n in name(), many in 0..4u32) {
        let d = setup();
        let p = d.path().join(&n);
        for _ in 0..=many {
            let q = ops::free_name(&p);
            prop_assert!(fs::symlink_metadata(&q).is_err());
            prop_assert_eq!(q.parent(), p.parent());
            fs::write(&q, "").unwrap();
        }
        prop_assert_eq!(fs::read_dir(d.path()).unwrap().count() as u32, many + 1);
    }

    /// Sorting must always come to the same end, or it can panic.
    #[test]
    fn an_order_is_an_order(a in "[a-c0-9 ._é-]{0,8}", b in "[a-c0-9 ._é-]{0,8}", c in "[a-c0-9 ._é-]{0,8}") {
        use std::cmp::Ordering::*;
        let f = |x: &str, y: &str| listing::natural(x, y);
        prop_assert_eq!(f(&a, &b), f(&b, &a).reverse());
        if f(&a, &b) != Greater && f(&b, &c) != Greater {
            prop_assert!(f(&a, &c) != Greater);
        }
    }
}

#[test]
fn uris_are_plain_text() {
    assert!(thumbs::uri(Path::new(OsStr::from_bytes(b"/\xff a"))).is_ascii());
}
