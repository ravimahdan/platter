//! The scripts that make the packages and decide whether there may be a release.
//! They run on a copy of their files, with a stand-in for the program. Nothing
//! is loaded from the network, and `dist/` is not touched.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn have(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).is_file()))
}

fn copy(from: &Path, to: &Path) {
    if from.is_dir() {
        fs::create_dir_all(to).unwrap();
        for e in fs::read_dir(from).unwrap().map(|e| e.unwrap()) {
            copy(&e.path(), &to.join(e.file_name()));
        }
    } else {
        fs::copy(from, to).unwrap();
    }
}

/// A copy of the project as far as the scripts need it, in a folder of its own.
struct Project(tempfile::TempDir);

impl Project {
    fn new() -> Self {
        let me = Self(tempfile::tempdir().unwrap());
        let from = Path::new(env!("CARGO_MANIFEST_DIR"));
        fs::create_dir_all(me.at("assets")).unwrap();
        for f in [
            "scripts",
            "packaging",
            "assets/platter.svg",
            "assets/Inter-LICENSE.txt",
            "Cargo.toml",
            "Cargo.lock",
            "README.md",
            "INSTALL.md",
            "CHANGELOG.md",
        ] {
            copy(&from.join(f), &me.at(f));
        }
        me.write("dist/THIRD-PARTY-LICENSES.txt", "none\n");
        me.program("GLIBC_2.2.5\0GLIBC_2.17\0");
        me
    }

    fn at(&self, f: &str) -> PathBuf {
        self.0.path().join("project").join(f)
    }

    fn read(&self, f: &str) -> String {
        fs::read_to_string(self.at(f)).unwrap()
    }

    fn write(&self, f: &str, text: &str) {
        fs::create_dir_all(self.at(f).parent().unwrap()).unwrap();
        fs::write(self.at(f), text).unwrap();
    }

    fn change(&self, f: &str, from: &str, to: &str) {
        let old = self.read(f);
        assert!(old.contains(from), "{f} has no {from:?}");
        self.write(f, &old.replacen(from, to, 1));
    }

    /// A program that needs these versions, as they are written in a real one.
    fn program(&self, versions: &str) {
        self.write("target/release/platter", &format!("\x7fELF\0libc.so.6\0{versions}\0"));
        fs::set_permissions(self.at("target/release/platter"), fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Everything that the owner still has to decide on, made up here.
    fn decided() -> Self {
        let me = Self::new();
        me.write("LICENSE", "Do as you like.\n");
        let toml: String = me
            .read("Cargo.toml")
            .lines()
            .filter(|l| !l.starts_with("license = ") && !l.starts_with("repository = "))
            .map(|l| format!("{l}\n"))
            .collect();
        me.write("Cargo.toml", &toml);
        me.change(
            "Cargo.toml",
            "[package]\n",
            "[package]\nlicense = \"MIT\"\nrepository = \"https://code.test/a/platter\"\n",
        );
        let id = me.read("packaging/app-id").trim().to_string();
        me.write("packaging/app-id", "io.github.someone.Platter\n");
        me.write("INSTALL.md", &me.read("INSTALL.md").replace(&id, "io.github.someone.Platter"));
        me.write("packaging/deb/maintainer", "Some One <one@code.test>\n");
        let v = version();
        me.write("CHANGELOG.md", &format!("# Changelog\n\n## [Unreleased]\n\n## [{v}] - 2026-01-02\n\n- First\n"));
        me
    }

    fn run(&self, script: &str, more: &[&str]) -> Output {
        self.with(script, more, &std::env::var("PATH").unwrap())
    }

    fn with(&self, script: &str, more: &[&str], path: &str) -> Output {
        let mut c = Command::new("sh");
        c.arg(self.at("scripts").join(script)).args(more).env("PATH", path).env("HOME", self.0.path());
        for k in ["BINARY", "CARGO_TARGET_DIR", "DIST", "ARCH", "SOURCE_DATE_EPOCH", "XDG_CONFIG_HOME"] {
            c.env_remove(k);
        }
        c.stdin(Stdio::null()).output().unwrap()
    }
}

fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn good(o: Output) -> String {
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{}{err}", String::from_utf8_lossy(&o.stdout));
    err.into_owned()
}

fn refused(o: Output, why: &str) {
    let said = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(!o.status.success() && said.contains(why), "should say {why:?}: {said}");
}

/// B21: each thing that is missing is enough to refuse a release.
#[test]
fn an_incomplete_release_is_refused() {
    let tag = format!("v{}", version());
    good(Project::decided().run("check-version.sh", &[]));
    good(Project::decided().run("check-version.sh", &[&tag]));
    refused(Project::decided().run("check-version.sh", &["v9.9.9"]), "the tag is v9.9.9");
    type Spoil = fn(&Project);
    let ways: [(&str, Spoil); 9] = [
        ("no licence", |p| fs::remove_file(p.at("LICENSE")).unwrap()),
        ("no licence", |p| p.write("LICENSE", "")),
        ("no licence", |p| p.change("Cargo.toml", "license = \"MIT\"\n", "")),
        ("no address", |p| p.change("Cargo.toml", "repository = \"https://code.test/a/platter\"\n", "")),
        ("no address", |p| p.change("Cargo.toml", "https://code.test/a/platter", "http://code.test/a/platter")),
        ("is an example", |p| p.change("Cargo.toml", "code.test/a", "github.com/example")),
        ("still the example", |p| {
            p.write("packaging/app-id", "io.github.example.Platter\n");
            p.write("INSTALL.md", &p.read("INSTALL.md").replace("someone", "example"));
        }),
        ("maintainer is still the example", |p| p.change("packaging/deb/maintainer", "code.test", "example.invalid")),
        ("has no part", |p| p.change("CHANGELOG.md", "] - 2026-01-02", "]")),
    ];
    for (why, spoil) in ways {
        let p = Project::decided();
        spoil(&p);
        refused(p.run("check-version.sh", &[&tag]), why);
    }
}

#[test]
fn what_the_desktop_tools_find_is_not_passed_over() {
    if !have("appstreamcli") || !have("desktop-file-validate") || !have("python3") {
        println!("skipped: appstreamcli, desktop-file-validate or python3 is missing");
        return;
    }
    let tag = format!("v{}", version());
    // Before the owner has decided: said, but not in the way of other work.
    let p = Project::new();
    if !p.read("Cargo.toml").contains("\nrepository = ") {
        assert!(good(p.run("check-metadata.sh", &[])).contains("A release will be refused"));
        refused(p.run("check-metadata.sh", &[&tag]), "url-homepage-missing");
    }
    good(Project::decided().run("check-metadata.sh", &[&tag]));
    // Anything else ends it, with a tag and without.
    let entry = "packaging/linux/platter.desktop.in";
    let about = "packaging/linux/platter.metainfo.xml.in";
    let question = "packaging/linux/platter.policy.in";
    for (file, from, to) in [
        (question, "</policyconfig>", ""),
        (question, "@ID@.root", "@ID@_root"),
        (about, "<summary>See your drives and manage your files</summary>", ""),
        (about, "</component>", ""),
        (entry, "Type=Application", "Type=Nonsense"),
    ] {
        let p = Project::decided();
        p.change(file, from, to);
        assert!(!p.run("check-metadata.sh", &[&tag]).status.success(), "{from}");
        assert!(!p.run("check-metadata.sh", &[]).status.success(), "{from}");
    }
    // And no workflow throws an answer away.
    for e in fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows")).unwrap() {
        let text = fs::read_to_string(e.unwrap().path()).unwrap();
        for hidden in ["|| :", "|| true", "continue-on-error"] {
            assert!(!text.contains(hidden), "{hidden} hides an error: {text}");
        }
    }
}

/// The question for the password names /usr/bin/platter, so it is only for the
/// packages that put the program there.
#[test]
fn only_packages_for_the_system_bring_the_question_for_root() {
    let p = Project::new();
    let id = p.read("packaging/app-id").trim().to_string();
    let file = format!("share/polkit-1/actions/{id}.policy");
    let stage = |more: &[&str]| {
        let to = p.at("staged");
        let _ = fs::remove_dir_all(&to);
        let args: Vec<&str> = more.iter().map(|a| if *a == "TO" { to.to_str().unwrap() } else { a }).collect();
        good(p.run("stage.sh", &args));
        assert!(to.join("usr/bin/platter").exists() || to.join("bin/platter").exists());
        let there = |f: &str| fs::read_to_string(to.join(f)).ok();
        there(&format!("usr/{file}")).or(there(&file))
    };
    let text = stage(&["--system", "TO"]).expect("the system gets it");
    assert!(text.contains(&format!("<action id=\"{id}.root\">")) && !text.contains('@'), "{text}");
    assert!(text.contains("exec.path\">/usr/bin/platter<"), "{text}");
    assert_eq!(stage(&["TO"]), None, "an AppImage has a folder usr too");
    assert_eq!(stage(&["TO", ""]), None);
    refused(p.run("stage.sh", &["--system", p.at("staged").to_str().unwrap(), "/usr/local"]), "for /usr only");
    // Who asks for it.
    for (script, wants) in [
        ("scripts/package-deb.sh", true),
        ("scripts/package-rpm.sh", true),
        ("packaging/arch/PKGBUILD.in", true),
        ("scripts/package-tar.sh", false),
        ("scripts/package-appimage.sh", false),
        ("scripts/package-flatpak.sh", false),
        ("packaging/flatpak/manifest.yml.in", false),
        ("packaging/nix/package.nix", false),
    ] {
        assert_eq!(p.read(script).contains("--system"), wants, "{script}");
    }
    // A package that is really made has it.
    if !have("dpkg-deb") {
        println!("skipped: dpkg-deb is missing");
        return;
    }
    good(p.run("package-deb.sh", &[]));
    let deb = fs::read_dir(p.at("dist")).unwrap().map(|e| e.unwrap().path());
    let deb = deb.into_iter().find(|f| f.extension().is_some_and(|e| e == "deb")).unwrap();
    let o = Command::new("dpkg-deb").arg("--contents").arg(deb).output().unwrap();
    let list = String::from_utf8(o.stdout).unwrap();
    let line = list.lines().find(|l| l.ends_with(&format!("./usr/{file}"))).expect(&list);
    assert!(line.starts_with("-rw-r--r-- root/root "), "{line}");
}

/// Debian took 0.1.0-rc.1 for something later than 0.1.0, so nobody who tried the
/// test version would have been offered the real one. rpm and Arch refuse the hyphen.
#[test]
fn a_test_version_comes_before_the_real_one() {
    let real = version().split('-').next().unwrap();
    let test = format!("{real}-rc.7");
    let p = Project::decided();
    let change = |from: &str, to: &str| {
        p.change("Cargo.toml", &format!("\nversion = \"{from}\""), &format!("\nversion = \"{to}\""));
        let (old, new) = (format!("\"platter\"\nversion = \"{from}\""), format!("\"platter\"\nversion = \"{to}\""));
        p.change("Cargo.lock", &old, &new);
    };
    change(version(), &test);
    refused(p.run("check-version.sh", &[]), "INSTALL.md names");
    p.write("INSTALL.md", &p.read("INSTALL.md").replace(version(), &test));
    refused(p.run("check-version.sh", &[]), "README.md leads to");
    p.write("README.md", &p.read("README.md").replace(version(), &test));
    p.write("CHANGELOG.md", &format!("# Changelog\n\n## [{test}] - 2026-01-02\n\n- First\n"));
    good(p.run("check-version.sh", &[&format!("v{test}")]));

    // In the packages it is written as each system wants it, in the names of the
    // files as in the tag.
    good(p.run("make-pkgbuild.sh", &[]));
    let arch = p.read("dist/arch/PKGBUILD");
    assert!(arch.contains(&format!("\npkgver={real}rc.7\n")), "{arch}");
    assert!(arch.contains(&format!("\n_folder=platter-{test}\n")), "{arch}");
    assert!(!arch.contains("@PLAIN@") && !arch.contains("@VERSION@"), "{arch}");
    assert!(arch.contains(&format!("(\"platter-{test}.tar.gz\")")), "{arch}");
    good(p.run("stage.sh", &[p.at("staged").to_str().unwrap()]));
    let id = p.read("packaging/app-id").trim().to_string();
    let about = p.read(&format!("staged/usr/share/metainfo/{id}.metainfo.xml"));
    assert!(about.contains(&format!("<release version=\"{real}~rc.7\" type=\"development\" ")), "{about}");
    if have("dpkg-deb") {
        good(p.run("package-deb.sh", &[]));
        let deb = fs::read_dir(p.at("dist")).unwrap().map(|e| e.unwrap().path());
        let deb = deb.into_iter().find(|f| f.extension().is_some_and(|e| e == "deb")).unwrap();
        assert!(deb.file_name().unwrap().to_str().unwrap().starts_with(&format!("platter_{test}_")), "{deb:?}");
        let o = Command::new("dpkg-deb").arg("-f").arg(deb).arg("Version").output().unwrap();
        let inside = String::from_utf8(o.stdout).unwrap();
        assert_eq!(inside.trim(), format!("{real}~rc.7"));
        let older = Command::new("dpkg").args(["--compare-versions", inside.trim(), "lt", real]).status().unwrap();
        assert!(older.success(), "the real one has to be the later one");
    }

    // Back to the real one, with the names in INSTALL.md forgotten.
    change(&test, real);
    refused(p.run("check-version.sh", &[]), "INSTALL.md names");
    p.write("INSTALL.md", &p.read("INSTALL.md").replace(&test, real));
    refused(p.run("check-version.sh", &[]), "README.md names");
    p.write("README.md", &p.read("README.md").replace(&test, real));
    good(p.run("check-version.sh", &[]));
    good(p.run("stage.sh", &[p.at("staged").to_str().unwrap()]));
    let about = p.read(&format!("staged/usr/share/metainfo/{id}.metainfo.xml"));
    assert!(about.contains(&format!("<release version=\"{real}\" type=\"stable\" ")), "{about}");
}

/// B22: the package promised glibc 2.28 for a program that needed 2.39.
#[test]
fn the_deb_asks_for_the_glibc_that_the_program_needs() {
    if !have("dpkg-deb") {
        println!("skipped: dpkg-deb is missing");
        return;
    }
    let p = Project::new();
    let promised = p.read("packaging/glibc").trim().to_string();
    assert_eq!(promised, "2.28");
    let asks = || {
        let mut made = fs::read_dir(p.at("dist")).unwrap().map(|e| e.unwrap().path());
        let deb = made.find(|f| f.extension().is_some_and(|e| e == "deb")).unwrap();
        let o = Command::new("dpkg-deb").arg("-f").arg(deb).arg("Depends").output().unwrap();
        let text = String::from_utf8(o.stdout).unwrap();
        text.split(", ").next().unwrap().trim().to_string()
    };
    // 2.4 is older than 2.28, whatever it looks like.
    for (versions, needs) in [
        ("GLIBC_2.2.5\0GLIBC_2.28\0GLIBC_2.4\0", "2.28"),
        ("GLIBC_2.17\0", "2.28"),
        ("GLIBC_2.2.5\0GLIBC_2.39\0GLIBC_2.4\0GLIBC_PRIVATE\0", "2.39"),
    ] {
        p.program(versions);
        let note = good(p.run("package-deb.sh", &[]));
        assert_eq!(asks(), format!("libc6 (>= {needs})"));
        assert_eq!(note.contains("the program needs glibc"), needs != promised, "{note}");
    }
    p.program("");
    refused(p.run("package-deb.sh", &[]), "does not say which glibc it needs");
}

/// What the scripts find out is what the usual tool says about a real program.
#[test]
fn the_glibc_of_a_real_program() {
    if !have("objdump") {
        println!("skipped: objdump is missing");
        return;
    }
    let p = Project::new();
    p.write("scripts/ask.sh", ". \"$(dirname \"$0\")/lib.sh\"\nglibc_of \"$1\"\n");
    let real = env!("CARGO_BIN_EXE_platter");
    let ours = String::from_utf8(p.run("ask.sh", &[real]).stdout).unwrap();
    let o = Command::new("objdump").args(["-T", real]).output().unwrap();
    let number = |v: &str| -> Vec<u32> { v.split('.').map(|n| n.parse().unwrap()).collect() };
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    let theirs = text.split("GLIBC_").skip(1).filter_map(|r| {
        let v: String = r.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        (!v.is_empty()).then(|| number(&v))
    });
    assert_eq!(Some(number(ours.trim())), theirs.max(), "{ours}");
}

/// B24: the manifest held the path of the home folder.
#[test]
fn the_flatpak_manifest_names_no_folder_of_this_computer() {
    if !have("python3") {
        println!("skipped: python3 is missing");
        return;
    }
    let p = Project::new();
    let private = p.0.path().to_str().unwrap().to_string();
    let id = p.read("packaging/app-id").trim().to_string();
    let archive = format!("platter-{}.tar.gz", version());
    let manifest = |dir: &str| p.read(&format!("dist/{dir}/{id}.yml"));
    good(p.run("make-flatpak-manifest.sh", &[]));
    let local = manifest("flatpak-local");
    assert!(local.contains(&format!("        path: {archive}\n")) && !local.contains("@"), "{local}");
    for e in fs::read_dir(p.at("dist/flatpak-local")).unwrap().map(|e| e.unwrap()) {
        let b = fs::read(e.path()).unwrap();
        for bad in [private.as_bytes(), b"file:/"] {
            assert!(!b.windows(bad.len()).any(|w| w == bad), "{}", e.path().display());
        }
    }
    assert_eq!(
        fs::read(p.at("dist/flatpak-local").join(&archive)).unwrap(),
        fs::read(p.at("dist").join(&archive)).unwrap()
    );
    assert!(!p.at("dist/flatpak").exists(), "nothing for a store was asked for");
    // For a store: an address where the same archive is. `curl` is a stand-in.
    let bin = p.0.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let there = |script: &str| {
        let f = bin.join("curl");
        fs::write(&f, format!("#!/bin/sh\nwhile [ \"$1\" != -o ]; do shift; done\n{script}\n")).unwrap();
        fs::set_permissions(&f, fs::Permissions::from_mode(0o755)).unwrap();
    };
    let url = format!("https://code.test/a/{archive}");
    there("echo other >\"$2\"");
    refused(p.with("make-flatpak-manifest.sh", &[&url], &path), "is not the same as");
    there("exit 22");
    refused(p.with("make-flatpak-manifest.sh", &[&url], &path), "nothing could be loaded");
    for bad in ["http://code.test/a/x.tar.gz", "file:///tmp/x.tar.gz", "/tmp/x.tar.gz"] {
        refused(p.with("make-flatpak-manifest.sh", &[bad], &path), "https://");
    }
    assert!(!p.at("dist/flatpak").exists());
    there(&format!("exec cp '{}' \"$2\"", p.at("dist").join(&archive).display()));
    good(p.with("make-flatpak-manifest.sh", &[&url], &path));
    let public = manifest("flatpak");
    assert!(public.contains(&format!("        url: {url}\n")) && !public.contains(&private), "{public}");
}

/// Once an old program that lay in `target` was packed instead of the new one.
#[test]
fn the_program_that_was_just_built_is_packed() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/x.sh");
    let binary = |dir: Option<&str>| {
        let mut c = std::process::Command::new("sh");
        c.args(["-c", ". \"$(dirname \"$0\")/lib.sh\"; echo \"$BINARY\"", root]);
        c.env_remove("BINARY").env_remove("CARGO_TARGET_DIR");
        if let Some(d) = dir {
            c.env("CARGO_TARGET_DIR", d);
        }
        String::from_utf8(c.output().unwrap().stdout).unwrap().trim().to_string()
    };
    assert_eq!(binary(Some("/else/where")), "/else/where/release/platter");
    assert_eq!(binary(None), concat!(env!("CARGO_MANIFEST_DIR"), "/target/release/platter"));
}
