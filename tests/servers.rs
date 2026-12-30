//! Folders on servers, with real servers. Does nothing by itself:
//! `scripts/test-servers.sh` starts them in a container and runs this there.

mod common;

use std::fs;

use common::*;
use platter::core::ops::{self, Conflict, Op, Progress};
use platter::core::servers::{Login, Trouble, connect, connected, disconnect, is_one};

fn login(address: &str, password: &str, trust: bool) -> Login {
    Login { password: password.into(), trust, ..Login::read(address) }
}

#[test]
fn a_real_server() {
    let Ok(list) = std::env::var("PLATTER_SERVERS") else { return };
    let password = std::env::var("PLATTER_SERVER_PASSWORD").unwrap();
    for address in list.split_whitespace() {
        println!("== {address}");
        if address.starts_with("sftp") {
            // Nobody has seen its key yet.
            let r = connect(&login(address, &password, false));
            assert!(matches!(&r, Err(Trouble::Unknown(s)) if s.contains("SHA256") || s.contains("identity")), "{r:?}");
        }
        assert_eq!(connect(&login(address, "", true)), Err(Trouble::Password(false)));
        assert_eq!(connect(&login(address, "wrong", true)), Err(Trouble::Password(true)));
        let at = connect(&login(address, &password, true)).unwrap();
        // Again does no harm.
        assert_eq!(connect(&login(address, &password, true)).as_ref(), Ok(&at));
        let all = connected();
        println!("   {all:?}, {}", at.display());
        let root = at.ancestors().find(|p| is_one(p)).unwrap().to_path_buf();
        assert!(all.iter().any(|c| c.2 == root));
        work(&at);
        disconnect(&root).unwrap();
        assert!(connected().iter().all(|c| c.2 != root), "it is still there");
    }
}

/// There and back again.
fn work(at: &std::path::Path) {
    let t = setup();
    let d = t.path();
    let run = |op| ops::run(op, &Progress::default(), true);
    let there = at.join("platter test");
    fs::create_dir_all(&there).unwrap();
    for (n, s) in [("from/a.txt", "one"), ("from/deep/ü b.txt", "two"), ("from/empty", "")] {
        put(&d.join(n), s);
    }
    let large: Vec<u8> = (0..20_000_000u32).map(|i| (i / 7) as u8).collect();
    fs::write(d.join("from/large"), &large).unwrap();
    let same = |a: &std::path::Path| {
        assert_eq!(text(a.join("a.txt")), "one");
        assert_eq!(text(a.join("deep/ü b.txt")), "two");
        assert!(fs::read(a.join("large")).unwrap() == large, "the large one is different");
        assert_eq!(names(a).len(), 4);
    };
    let o = run(Op::Copy { items: vec![d.join("from")], to: there.clone(), conflict: Conflict::Ask });
    println!("   copied: {:?}", o.errors);
    same(&there.join("from"));
    assert_eq!(names(&there), ["from"], "something was left over");
    // Nothing is replaced.
    put(&d.join("a.txt"), "other");
    let o = run(Op::Copy { items: vec![d.join("a.txt")], to: there.join("from"), conflict: Conflict::KeepBoth });
    assert_eq!(o.results.len(), 1, "{:?}", o.errors);
    assert_eq!((text(there.join("from/a.txt")), text(&o.results[0])), ("one".into(), "other".into()));
    fs::remove_file(&o.results[0]).unwrap();
    // Moved back, and only then gone there.
    let back = d.join("back");
    fs::create_dir(&back).unwrap();
    let o = run(Op::Move { items: vec![there.join("from")], to: back.clone(), conflict: Conflict::Ask });
    println!("   moved back: {:?}", o.errors);
    same(&back.join("from"));
    assert_eq!(names(&there), Vec::<String>::new());
    same(&d.join("from"));
    fs::remove_dir(&there).unwrap();
}
