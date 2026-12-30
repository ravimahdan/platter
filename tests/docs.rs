//! The documents must not promise what is not there: their links lead
//! somewhere, and the tests they name exist.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// Every file below with this ending.
fn files(dir: &Path, ending: &str, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        let name = e.file_name();
        if p.is_dir() && name != "target" && name != "dist" && name != ".git" {
            files(&p, ending, out);
        } else if p.extension().is_some_and(|x| x == ending) {
            out.push(p);
        }
    }
}

fn documents() -> Vec<(PathBuf, String)> {
    let mut v = Vec::new();
    files(root(), "md", &mut v);
    v.into_iter().map(|p| (p.clone(), fs::read_to_string(p).unwrap())).collect()
}

/// `file::name` of every test, as the documents write it.
fn tests() -> BTreeSet<String> {
    let mut v = Vec::new();
    files(&root().join("src"), "rs", &mut v);
    files(&root().join("tests"), "rs", &mut v);
    let mut all = BTreeSet::new();
    for p in v {
        let stem = p.file_stem().unwrap().to_string_lossy();
        let up = p.parent().unwrap().file_name().unwrap().to_string_lossy();
        let of = if stem == "mod" { up } else { stem };
        let text = fs::read_to_string(&p).unwrap();
        for part in text.split("#[test]").skip(1) {
            let name = part.split_once("fn ").and_then(|(_, r)| r.split_once('(')).unwrap().0;
            all.insert(format!("{of}::{name}"));
        }
    }
    all
}

#[test]
fn links_lead_somewhere() {
    let mut bad = Vec::new();
    for (p, text) in documents() {
        for part in text.split("](").skip(1) {
            let to = part.split(')').next().unwrap();
            let file = to.split('#').next().unwrap();
            if !to.contains("://") && !file.is_empty() && !p.parent().unwrap().join(file).exists() {
                bad.push(format!("{}: {to}", p.display()));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn tests_that_are_named_exist() {
    let (have, mut bad, mut seen) = (tests(), Vec::new(), 0);
    let of: BTreeSet<&str> = have.iter().map(|t| t.split_once("::").unwrap().0).collect();
    for (p, text) in documents() {
        for word in text.split('`').skip(1).step_by(2) {
            let Some((file, name)) = word.split_once("::") else { continue };
            // Names of functions of the code look the same.
            if of.contains(file) && name.matches('_').count() > 1 {
                seen += 1;
                if !have.contains(word) {
                    bad.push(format!("{}: {word}", p.display()));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
    assert!(seen > 20, "only {seen} found: does this still read them correctly?");
}
