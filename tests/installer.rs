//! `scripts/install.sh`, which comes with the portable archive: it may only touch
//! what it has installed itself. All of it happens in folders made for the test,
//! with a stand-in for the program.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use common::*;

const LIST: &str = "share/doc/platter/installed-files";
const ENTRY: &str = "share/applications/io.github.ravimahdan.Platter.desktop";

/// An unpacked archive with a program of this version.
fn package(d: &Path, version: &str, more: &[&str]) -> PathBuf {
    let p = d.join(format!("platter-{version}"));
    put(&p.join("bin/platter"), &format!("#!/bin/sh\necho platter {version}\n"));
    fs::set_permissions(p.join("bin/platter"), fs::Permissions::from_mode(0o755)).unwrap();
    let entry = "[Desktop Entry]\nType=Application\nName=Platter\nExec=platter %F\nTryExec=platter\nActions=home;\n\n[Desktop Action home]\nName=Home\nExec=platter --home\n";
    put(&p.join(ENTRY), entry);
    put(&p.join("share/doc/platter/README.md"), &format!("about {version}\n"));
    for m in more {
        put(&p.join(m), &format!("{m} of {version}\n"));
    }
    fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/install.sh"), p.join("install.sh")).unwrap();
    p
}

fn read(p: &Path) -> String {
    fs::read_to_string(p).unwrap()
}

fn command(package: &Path, prefix: &Path, more: &[&str]) -> Command {
    let mut c = Command::new("sh");
    c.arg(package.join("install.sh")).arg("--prefix").arg(prefix).args(more);
    // The programs that refresh the menu would only add files of their own.
    c.env("HOME", package.parent().unwrap().join("home")).env_remove("XDG_CONFIG_HOME").env("LC_ALL", "C.UTF-8");
    c.env("PATH", tools(package.parent().unwrap(), "")).stdin(Stdio::null());
    c
}

const TOOLS: [&str; 20] = [
    "basename",
    "cat",
    "chmod",
    "cp",
    "cut",
    "dirname",
    "find",
    "grep",
    "ls",
    "mkdir",
    "mv",
    "rm",
    "rmdir",
    "sed",
    "sh",
    "sha256sum",
    "sort",
    "sync",
    "tr",
    "sleep",
];

/// A folder with only these programs. `first` is what each does before its work.
fn tools(d: &Path, first: &str) -> PathBuf {
    let bin = d.join(if first.is_empty() { "tools" } else { "tools that stop" });
    if !bin.exists() {
        fs::create_dir(&bin).unwrap();
        for t in TOOLS {
            let real = ["/usr/bin", "/bin"].iter().map(|b| Path::new(b).join(t)).find(|p| p.exists()).unwrap();
            if first.is_empty() || t == "sh" {
                symlink(real, bin.join(t)).unwrap();
            } else {
                fs::write(bin.join(t), format!("#!/bin/sh\n{first}\nexec {} \"$@\"\n", real.display())).unwrap();
                fs::set_permissions(bin.join(t), fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
    }
    bin
}

fn run(package: &Path, prefix: &Path, more: &[&str]) -> Output {
    command(package, prefix, more).output().unwrap()
}

fn good(o: &Output) -> String {
    let said = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(o.status.success(), "{said}{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stderr), "");
    said
}

fn refused(o: &Output) -> String {
    let said = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
    said
}

/// Every file and link below a folder with what is in it, and every folder.
fn all(d: &Path) -> BTreeMap<String, String> {
    fn go(d: &Path, top: &Path, out: &mut BTreeMap<String, String>) {
        for e in fs::read_dir(d).unwrap().map(|e| e.unwrap()) {
            let (p, name) = (e.path(), e.path().strip_prefix(top).unwrap().to_string_lossy().into_owned());
            let m = fs::symlink_metadata(&p).unwrap();
            if m.is_symlink() {
                out.insert(name, format!("-> {}", fs::read_link(&p).unwrap().display()));
            } else if m.is_dir() {
                out.insert(name + "/", String::new());
                go(&p, top, out);
            } else {
                out.insert(name, format!("{:o} {}", m.permissions().mode() & 0o777, fs::read_to_string(&p).unwrap()));
            }
        }
    }
    let mut out = BTreeMap::new();
    if d.exists() {
        go(d, d, &mut out);
    }
    out
}

fn files(d: &Path) -> Vec<String> {
    all(d).into_keys().filter(|k| !k.ends_with('/')).collect()
}

#[test]
fn installs_upgrades_and_removes() {
    let d = tempfile::tempdir().unwrap();
    let to = d.path().join("a prefix & more|x");
    let (one, two) = (package(d.path(), "1", &["share/old"]), package(d.path(), "2", &["share/new"]));
    good(&run(&one, &to, &[]));
    assert_eq!(files(&to), ["bin/platter", ENTRY, "share/doc/platter/README.md", LIST, "share/old"]);
    let program = to.join("bin/platter");
    assert_eq!(Command::new(&program).output().unwrap().stdout, b"platter 1\n");
    let entry = read(&to.join(ENTRY));
    assert_eq!(entry.matches(&format!("Exec=\"{}\"", program.display())).count(), 2, "{entry}");
    assert!(entry.contains("\" %F\n") && entry.contains("\" --home\n") && entry.contains("\nTryExec=platter\n"));
    // Each is listed with its checksum, as `sha256sum -c` reads it.
    let check = Command::new("sha256sum").args(["-c", "--quiet", "--strict", LIST]).current_dir(&to).output().unwrap();
    assert!(check.status.success(), "{check:?}");
    // The same once more, then the next version: what it no longer has goes.
    let first = all(&to);
    good(&run(&one, &to, &[]));
    assert_eq!(all(&to), first);
    good(&run(&two, &to, &[]));
    assert_eq!(files(&to), ["bin/platter", ENTRY, "share/doc/platter/README.md", LIST, "share/new"]);
    assert_eq!(Command::new(&program).output().unwrap().stdout, b"platter 2\n");
    good(&run(&two, &to, &["--uninstall"]));
    assert_eq!(files(&to), [""; 0]);
    assert!(refused(&run(&two, &to, &["--uninstall"])).contains("not installed"));
}

#[test]
fn the_menu_entry_survives_any_path() {
    let d = tempfile::tempdir().unwrap();
    let to = d.path().join("it's $HOME `x` \"q\" 100% \\ &|");
    good(&run(&package(d.path(), "1", &[]), &to, &[]));
    let entry = read(&to.join(ENTRY));
    // As the specification of desktop entries wants it: `\` before `"`, `$`,
    // the back quote and `\`, then each `\` twice, and `%` twice.
    let name = r#"it's \\$HOME \\`x\\` \\"q\\" 100%% \\\\ &|"#;
    assert!(entry.contains(&format!("Exec=\"{}/{name}/bin/platter\" %F\n", d.path().display())), "{entry}");
    good(&run(&package(d.path(), "1", &[]), &to, &["--uninstall"]));
    assert_eq!(files(&to), [""; 0]);
}

/// B11: an executable of the same name was gone, and the menu entries of others
/// were rewritten.
#[test]
fn nothing_of_others_is_touched() {
    let d = tempfile::tempdir().unwrap();
    let to = d.path().join("prefix");
    let one = package(d.path(), "1", &[]);
    put(&to.join("bin/platter"), "somebody else's\n");
    put(&to.join("share/applications/local.Platter.desktop"), "[Desktop Entry]\nExec=platter %F\n");
    put(&to.join("keep"), "x");
    let before = all(&to);
    let said = refused(&run(&one, &to, &[]));
    assert!(said.contains("bin/platter is there already") && said.contains("Nothing was changed"), "{said}");
    assert_eq!(all(&to), before);
    assert!(refused(&run(&one, &to, &["--uninstall"])).contains("not installed"));
    assert_eq!(all(&to), before);
    // Without the one in the way, the others stay as they are for ever.
    fs::remove_file(to.join("bin/platter")).unwrap();
    let before = all(&to);
    good(&run(&one, &to, &[]));
    good(&run(&one, &to, &[]));
    let now = all(&to);
    assert!(before.iter().all(|(k, v)| now.get(k) == Some(v)), "{now:#?}");
    good(&run(&one, &to, &["--uninstall"]));
    let left: Vec<_> = before.into_keys().filter(|k| !k.ends_with('/')).collect();
    assert_eq!(files(&to), left);
}

#[test]
fn every_kind_of_thing_in_the_way_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let one = package(d.path(), "1", &[]);
    let outside = put(&d.path().join("outside/precious"), "x");
    type Spoil<'a> = &'a dyn Fn(&Path);
    let ways: [(&str, Spoil); 8] = [
        ("a file", &|t| drop(put(&t.join("share/doc/platter/README.md"), "mine"))),
        ("a link", &|t| {
            fs::create_dir_all(t.join("bin")).unwrap();
            symlink(&outside, t.join("bin/platter")).unwrap();
        }),
        ("a link to nothing", &|t| {
            fs::create_dir_all(t.join("bin")).unwrap();
            symlink("nowhere", t.join("bin/platter")).unwrap();
        }),
        ("a folder", &|t| drop(put(&t.join("bin/platter/inner"), "mine"))),
        ("a file for a folder", &|t| drop(put(&t.join("bin"), "mine"))),
        ("a folder elsewhere", &|t| {
            fs::create_dir_all(t).unwrap();
            symlink(outside.parent().unwrap(), t.join("share")).unwrap();
        }),
        ("a new name", &|t| drop(put(&t.join("bin/.platter.platter-new"), "mine"))),
        ("a list that is a link", &|t| {
            fs::create_dir_all(t.join("share/doc/platter")).unwrap();
            symlink(&outside, t.join(LIST)).unwrap();
        }),
    ];
    for (i, (what, make)) in ways.iter().enumerate() {
        let to = d.path().join(format!("prefix{i}"));
        make(&to);
        let (before, others) = (all(&to), all(&d.path().join("outside")));
        for more in [&[][..], &["--uninstall"]] {
            refused(&run(&one, &to, more));
            assert_eq!(all(&to), before, "{what}");
            assert_eq!(all(&d.path().join("outside")), others, "{what}");
        }
    }
    // A prefix that is itself a link is fine.
    fs::create_dir(d.path().join("real")).unwrap();
    symlink("real", d.path().join("link")).unwrap();
    good(&run(&one, &d.path().join("link"), &[]));
    assert!(d.path().join("real/bin/platter").exists());
    good(&run(&one, &d.path().join("link/new/one"), &[]));
    assert!(d.path().join("real/new/one/bin/platter").exists());
}

#[test]
fn what_was_changed_is_kept() {
    let d = tempfile::tempdir().unwrap();
    let to = d.path().join("prefix");
    let (one, two) = (package(d.path(), "1", &["share/old"]), package(d.path(), "2", &[]));
    good(&run(&one, &to, &[]));
    put(&to.join(ENTRY), "my own entry");
    put(&to.join("share/old"), "my own old");
    let precious = put(&d.path().join("precious"), "x");
    fs::remove_file(to.join("bin/platter")).unwrap();
    symlink(&precious, to.join("bin/platter")).unwrap();
    let said = good(&run(&two, &to, &[]));
    assert_eq!(said.matches("It was kept as").count(), 3, "{said}");
    assert_eq!(read(&to.join(format!("{ENTRY}.platter-saved"))), "my own entry");
    assert_eq!(read(&to.join("share/old.platter-saved")), "my own old");
    assert!(!to.join("share/old").exists());
    assert_eq!(fs::read_link(to.join("bin/platter.platter-saved")).unwrap(), precious);
    assert_eq!(Command::new(to.join("bin/platter")).output().unwrap().stdout, b"platter 2\n");
    // Again, when that name is taken. And also when it is removed.
    put(&to.join(ENTRY), "another");
    good(&run(&two, &to, &["--uninstall"]));
    assert_eq!(read(&to.join(format!("{ENTRY}.platter-saved2"))), "another");
    assert_eq!(read(&to.join(format!("{ENTRY}.platter-saved"))), "my own entry");
    assert_eq!(read(&precious), "x");
    assert!(!to.join("bin/platter").exists() && !to.join(ENTRY).exists());
}

/// After it was installed, a folder was moved elsewhere and a link left there.
#[test]
fn a_way_that_leads_elsewhere_now_is_not_followed() {
    let d = tempfile::tempdir().unwrap();
    let to = d.path().join("prefix");
    let one = package(d.path(), "1", &["share/man/x"]);
    good(&run(&one, &to, &[]));
    let away = d.path().join("elsewhere");
    fs::rename(to.join("share/man"), &away).unwrap();
    symlink(&away, to.join("share/man")).unwrap();
    let (before, there) = (all(&to), all(&away));
    assert!(refused(&run(&one, &to, &[])).contains("leads out of"));
    assert_eq!((all(&to), all(&away)), (before, there.clone()));
    assert!(good(&run(&one, &to, &["--uninstall"])).contains("left alone"));
    assert_eq!(all(&away), there);
    assert_eq!(files(&to), ["share/man"]);
}

/// The list of the first version has no checksums, and may say anything.
#[test]
fn an_old_or_forged_list_does_no_harm() {
    let d = tempfile::tempdir().unwrap();
    let to = d.path().join("prefix");
    let (one, two) = (package(d.path(), "1", &[]), package(d.path(), "2", &[]));
    let precious = put(&d.path().join("precious"), "x");
    good(&run(&one, &to, &[]));
    put(&to.join("other"), "x");
    let zeros = "0".repeat(64);
    let sum = "2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881"; // of `x`
    let list = format!(
        "bin/platter\n{ENTRY}\nshare/doc/platter/README.md\n../precious\nshare/../../precious\nother\n{0}\n{sum}  ../precious\n{sum}  share/../../precious\n{sum}  other\n{zeros}  bin/../../precious\nshare\nbin/\n\n",
        precious.display()
    );
    put(&to.join(LIST), &list);
    // The same as in this package, so nobody has changed them.
    let before = all(&to);
    assert!(!good(&run(&one, &to, &[])).contains("kept as"));
    let now = all(&to);
    assert!(before.iter().all(|(k, v)| k == LIST || now.get(k) == Some(v)));
    // Of another version, nobody knows.
    put(&to.join(LIST), &list);
    let said = good(&run(&two, &to, &[]));
    assert_eq!(said.matches("It was kept as").count(), 2, "{said}");
    assert_eq!(read(&to.join("bin/platter.platter-saved")), "#!/bin/sh\necho platter 1\n");
    put(&to.join(LIST), &list);
    put(&to.join("bin/platter"), "mine");
    let said = good(&run(&two, &to, &["--uninstall"]));
    assert_eq!(said.matches("It was kept as").count(), 1, "{said}");
    assert_eq!(read(&to.join("bin/platter.platter-saved2")), "mine");
    assert!(!to.join("bin/platter").exists() && !to.join(ENTRY).exists());
    assert_eq!((read(&precious), read(&to.join("other"))), ("x".into(), "x".into()));
}

const NEW: &str = "share/doc/platter/installed-files.new";
const PART: &str = "share/doc/platter/.installed-files.platter-new";

/// N07: whatever had the name of one of its records was taken for one, and was
/// written over or removed.
#[test]
fn records_of_others_stay_byte_for_byte() {
    let d = tempfile::tempdir().unwrap();
    let (one, two) = (package(d.path(), "1", &[]), package(d.path(), "2", &[]));
    let sum = "0".repeat(64);
    let contents = [
        "UNRELATED\n".to_string(),
        "UNRELATED".into(),
        "\n".into(),
        "#\n".into(),
        "# Files that install.sh\n".into(),
        "first\nsecond\nthird\n".into(),
        sum.clone(),
        format!("{sum}  notes/mine\n{sum}  bin/x\n"),
        format!("UNRELATED\n{sum}  share/x\n"),
    ];
    for name in [LIST, NEW, PART] {
        for (i, text) in contents.iter().enumerate() {
            // Nothing is installed yet.
            let to = d.path().join(format!("first {i} {}", name.rsplit('/').next().unwrap()));
            put(&to.join(name), text);
            let before = all(&to);
            for more in [&[][..], &["--uninstall"]] {
                refused(&run(&one, &to, more));
                assert_eq!(all(&to), before, "{name} {text:?} {more:?}");
            }
            if name == LIST {
                continue;
            }
            // And in the middle of an upgrade, or when it is removed.
            let to = to.with_extension("upgrade");
            good(&run(&one, &to, &[]));
            put(&to.join(name), text);
            let before = all(&to);
            assert!(refused(&run(&two, &to, &[])).contains("Nothing was changed"));
            assert_eq!(all(&to), before, "{name} {text:?}");
            let o = run(&two, &to, &["--uninstall"]);
            if name == NEW {
                refused(&o);
                assert_eq!(all(&to), before, "{name} {text:?}");
            } else {
                good(&o);
                assert_eq!(files(&to), [PART], "{text:?}");
            }
            assert_eq!(read(&to.join(name)), *text, "{name}");
        }
    }
}

/// What this script itself has left there is known, also that of the version
/// before, which did not say so in the first line.
#[test]
fn its_own_records_are_known() {
    let d = tempfile::tempdir().unwrap();
    let to = d.path().join("prefix");
    let (one, two) = (package(d.path(), "1", &["share/old"]), package(d.path(), "2", &[]));
    good(&run(&two, &to, &[]));
    let new = all(&to);
    fs::remove_dir_all(&to).unwrap();
    good(&run(&one, &to, &[]));
    let list = read(&to.join(LIST));
    assert!(list.starts_with("# Files that install.sh of Platter"), "{list}");
    let old = list.split_once('\n').unwrap().1.to_string();
    let half = |s: &str| s[..s.len() - 30].to_string();
    for (names, text) in [
        (&[LIST][..], old.clone()),
        (&[LIST, NEW], old.clone()),
        (&[NEW], list.clone()),
        (&[PART], String::new()),
        (&[PART], half(&list)),
        (&[PART], half(&old)),
        (&[NEW, PART], list.clone()),
    ] {
        let _ = fs::remove_dir_all(&to);
        good(&run(&one, &to, &[]));
        for n in names {
            put(&to.join(n), &text);
        }
        good(&run(&two, &to, &[]));
        assert_eq!(all(&to), new, "{names:?}");
        for n in names {
            put(&to.join(n), &if *n == LIST { read(&to.join(LIST)) } else { text.clone() });
        }
        good(&run(&two, &to, &["--uninstall"]));
        assert_eq!(files(&to), [""; 0], "{names:?}");
    }
}

/// N13: without `find` there was nothing to put anywhere, and it said that the
/// drive might be full, or that all had worked.
#[test]
fn a_missing_program_is_said_before_anything_is_written() {
    let d = tempfile::tempdir().unwrap();
    let to = d.path().join("prefix");
    let (one, two) = (package(d.path(), "1", &[]), package(d.path(), "2", &[]));
    let bin = tools(d.path(), "");
    for prepared in [false, true] {
        if prepared {
            good(&run(&one, &to, &[]));
        }
        let before = all(&to);
        // Neither of these is needed, or `sh` itself could not start.
        for t in TOOLS.iter().filter(|t| !["sh", "cp", "ls", "tr", "sleep", "sync"].contains(t)) {
            let less = d.path().join("less");
            let _ = fs::remove_dir_all(&less);
            fs::create_dir(&less).unwrap();
            for other in TOOLS.iter().filter(|o| *o != t) {
                symlink(bin.join(other), less.join(other)).unwrap();
            }
            for more in [&[][..], &["--uninstall"]] {
                let said = refused(&command(&two, &to, more).env("PATH", &less).output().unwrap());
                assert!(
                    said.contains(&format!("missing here: {t}.")) && said.contains("Nothing was changed"),
                    "{said}"
                );
                assert_eq!(all(&to), before, "{t}");
            }
        }
        // It is there, but does not find anything, or not all.
        for script in ["exit 0", "exit 1", "echo share/doc/platter/README.md", "echo bin/platter; exit 1"] {
            let less = d.path().join("less");
            fs::remove_file(less.join("find")).unwrap();
            fs::write(less.join("find"), format!("#!/bin/sh\n{script}\n")).unwrap();
            fs::set_permissions(less.join("find"), fs::Permissions::from_mode(0o755)).unwrap();
            let _ = symlink(bin.join("sort"), less.join("sort"));
            let said = refused(&command(&two, &to, &[]).env("PATH", &less).output().unwrap());
            assert!(said.contains("Nothing was changed") && !said.contains("full"), "{script}: {said}");
            assert_eq!(all(&to), before, "{script}");
        }
    }
    good(&run(&two, &to, &[]));
}

/// Kill it before each program that it starts, one after the other. Whatever is
/// there is whole, nothing of the user is gone, and the next run repairs it.
#[test]
fn killed_at_any_moment() {
    const THREADS: usize = 8;
    let totals: Vec<(usize, usize)> = std::thread::scope(|s| {
        let all: Vec<_> = (0..THREADS).map(|i| s.spawn(move || killed_at_every(i, THREADS))).collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let (most, killed) = (totals[0].0, totals.iter().map(|t| t.1).sum::<usize>());
    // The programs of one pipe run at the same time, so the count is not exact.
    assert!(most > 100 && killed > most * 2 / 3, "{killed} of {most} were killed");
}

fn killed_at_every(first: usize, step: usize) -> (usize, usize) {
    let d = tempfile::tempdir().unwrap();
    let (one, two) = (package(d.path(), "1", &["share/old"]), package(d.path(), "2", &["share/new"]));
    let (to, count) = (d.path().join("prefix"), d.path().join("count"));
    let (readme, saved) = ("share/doc/platter/README.md", "share/doc/platter/README.md.platter-saved");
    let others = ["bin/mine", "share/applications/local.Platter.desktop"];
    let stops = tools(
        d.path(),
        &format!("echo >>'{0}'; [ \"$(/usr/bin/wc -l <'{0}')\" -ne \"$STOP\" ] || kill -9 0", count.display()),
    );
    // The first version, with other files around it and a change of the user.
    let prepare = || {
        let _ = fs::remove_dir_all(&to);
        for o in others {
            put(&to.join(o), "Exec=platter\n");
        }
        good(&run(&one, &to, &[]));
        put(&to.join(readme), "changed by me");
        let _ = fs::remove_file(&count);
    };
    // Upgrade it, but not beyond this program. `true` if it was not killed.
    let upgrade = |stop: usize| {
        let mut c = command(&two, &to, &[]);
        c.env("PATH", &stops).env("STOP", stop.to_string()).process_group(0).output().unwrap().status.success()
    };
    prepare();
    let old = all(&to);
    assert!(upgrade(1_000_000));
    let new = all(&to);
    assert_eq!(new.get(saved), old.get(readme));
    let most = fs::read_to_string(&count).unwrap().lines().count();
    let mut killed = 0;
    for stop in (1 + first..=most).step_by(step) {
        prepare();
        if upgrade(stop) {
            continue;
        }
        killed += 1;
        let now = all(&to);
        for (k, v) in now.iter().filter(|(k, _)| !k.ends_with('/')) {
            let whole = [&old, &new].iter().any(|m| m.get(k) == Some(v));
            assert!(whole || k.contains(".platter-new") || k.starts_with(LIST), "{stop}: {k} is {v:?}");
        }
        for k in others.iter().chain(&["bin/platter", ENTRY]) {
            assert!(now.contains_key(*k), "{stop}: {k} is missing");
        }
        let mine = |k| now.get(k) == old.get(readme);
        assert!(mine(readme) != mine(saved), "{stop}: what was changed is there once");
        if killed % 3 == 0 {
            good(&run(&two, &to, &["--uninstall"]));
            assert_eq!(files(&to), [others[0], others[1], saved], "{stop}");
        } else {
            good(&run(&two, &to, &[]));
            assert_eq!(all(&to), new, "{stop}");
        }
    }
    (most, killed)
}

/// The same with an ordinary signal, as from Ctrl+C: it cleans up by itself.
#[test]
fn stopped_while_it_writes() {
    let d = tempfile::tempdir().unwrap();
    let to = d.path().join("prefix");
    let one = package(d.path(), "1", &[]);
    put(&to.join("bin/mine"), "mine");
    let bin = tools(d.path(), "[ \"${0##*/}\" != chmod ] || kill -TERM $PPID");
    let before = files(&to);
    let o = command(&one, &to, &[]).env("PATH", &bin).output().unwrap();
    assert_eq!(o.status.code(), Some(143), "{o:?}");
    assert_eq!(files(&to), before);
    good(&run(&one, &to, &[]));
}

/// No room left while the new files are written: nothing has changed.
#[test]
fn a_full_drive_changes_nothing() {
    let d = tempfile::tempdir().unwrap();
    let to = d.path().join("prefix");
    let (one, two) = (package(d.path(), "1", &[]), package(d.path(), "2", &["share/new"]));
    good(&run(&one, &to, &[]));
    let before = all(&to);
    let limit = format!("ulimit -f 1; exec sh '{}' --prefix '{}'", two.join("install.sh").display(), to.display());
    // More than the limit of 512 or 1024 bytes for one file.
    put(&two.join("share/new"), &"x".repeat(5000));
    let mut c = Command::new("sh");
    c.args(["-c", &limit]).env("HOME", d.path()).env("PATH", tools(d.path(), "")).stdin(Stdio::null());
    let said = refused(&c.output().unwrap());
    assert!(said.contains("Nothing was changed"), "{said}");
    assert_eq!(all(&to), before);
    good(&run(&two, &to, &[]));
}

/// Two at once: the second one waits, and both end well.
#[test]
fn two_at_once_wait_for_each_other() {
    let Some(flock) = ["/usr/bin/flock", "/bin/flock"].iter().map(Path::new).find(|p| p.exists()) else { return };
    let d = tempfile::tempdir().unwrap();
    let to = d.path().join("to");
    let (one, two) = (package(d.path(), "1", &["share/old"]), package(d.path(), "2", &["share/new"]));
    fs::create_dir(d.path().join("home")).unwrap();
    // Slow programs, so that one is still at it when the other one begins.
    let slow = tools(d.path(), "/bin/sleep 0.005");
    symlink(flock, slow.join("flock")).unwrap();
    let start =
        |p: &Path| command(p, &to, &[]).env("PATH", &slow).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
    let all: Vec<_> = [&one, &two, &one, &two].map(|p| start(p).unwrap()).into_iter().collect();
    let said: Vec<String> = all.into_iter().map(|c| good(&c.wait_with_output().unwrap())).collect();
    assert!(said.iter().filter(|s| s.contains("Waiting for it")).count() >= 2, "{said:?}");
    // It is wholly one of them, and nothing else is left.
    let v = String::from_utf8(Command::new(to.join("bin/platter")).output().unwrap().stdout).unwrap();
    let its = if v == "platter 1\n" { "share/old" } else { "share/new" };
    assert_eq!(files(&to), ["bin/platter", ENTRY, "share/doc/platter/README.md", LIST, its]);
    good(&run(&one, &to, &["--uninstall"]));
    assert_eq!(files(&to), [""; 0]);
}
