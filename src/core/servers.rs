//! Folders on servers: SFTP (SSH), Windows shares, FTP, WebDAV, NFS.
//!
//! The desktop's own service (GVfs) does the work, as for its file manager. So
//! what is connected in one shows up in the other, and passwords go nowhere but
//! there. It shows every server as a folder, with which all of Platter works.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::{proc, sync, trash};

const KINDS: [&str; 8] = ["sftp", "smb", "ftp", "ftps", "dav", "davs", "nfs", "afp"];
/// A server far away may take its time.
const LONGEST: Duration = Duration::from_secs(45);

/// Where to, and as whom.
#[derive(Clone, Default, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub struct Login {
    pub address: String,
    pub user: String,
    pub password: String,
    /// The user has seen the key of a server that is not known yet, and wants
    /// to go on.
    pub trust: bool,
}

/// Why it did not work, and what would help.
#[derive(Debug, PartialEq)]
pub enum Trouble {
    /// `true`: there was one, and it was wrong.
    Password(bool),
    /// What the service says about a server that is not known, or that has
    /// another key than last time.
    Unknown(String),
    Other(String),
}

/// Is this the address of a server that can be connected?
pub fn knows(uri: &str) -> bool {
    uri.split_once("://").is_some_and(|(s, _)| KINDS.contains(&s.to_ascii_lowercase().as_str()) || s == "ssh")
}

impl Login {
    /// From what somebody has typed: `me@box`, `\\server\share` and
    /// `ssh://box` are understood too. A password in it goes to its own place.
    pub fn read(typed: &str) -> Self {
        let typed = typed.trim();
        let full = if let Some(share) = typed.strip_prefix(r"\\") {
            format!("smb://{}", share.replace('\\', "/"))
        } else if let Some(rest) = typed.strip_prefix("ssh://") {
            format!("sftp://{rest}")
        } else if typed.contains("://") || typed.is_empty() {
            typed.into()
        } else {
            format!("sftp://{typed}")
        };
        let mut l = Self { address: full, ..Self::default() };
        let Some((scheme, rest)) = l.address.split_once("://") else { return l };
        let (server, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        if let Some((who, server)) = server.rsplit_once('@') {
            let (user, password) = who.split_once(':').unwrap_or((who, ""));
            let plain = |s: &str| trash::decode(s).to_string_lossy().into_owned();
            (l.user, l.password) = (plain(user), plain(password));
            l.address = format!("{scheme}://{server}{path}");
        }
        l
    }

    /// The address with the user in it, and never with the password.
    fn uri(&self) -> String {
        let (scheme, rest) = self.address.split_once("://").unwrap_or(("sftp", &self.address));
        if self.user.is_empty() {
            return format!("{scheme}://{rest}");
        }
        let mut who = String::new();
        for b in self.user.bytes() {
            if b.is_ascii_alphanumeric() || b"-._~;".contains(&b) {
                who.push(b as char);
            } else {
                who += &format!("%{b:02X}");
            }
        }
        format!("{scheme}://{who}@{rest}")
    }
}

/// `gio`, with words that do not depend on the language.
fn gio(args: &[&str]) -> Command {
    let mut c = Command::new("gio");
    c.args(args).env("LC_ALL", "C.UTF-8").env("LANGUAGE", "C");
    c
}

/// Connect, and say in which folder it is. Takes long, so not for the main
/// thread.
pub fn connect(l: &Login) -> Result<PathBuf, Trouble> {
    if !knows(&l.address) {
        return Err(Trouble::Other("An address begins with sftp://, smb://, ftp://, davs:// or nfs://".into()));
    }
    let uri = l.uri();
    let missing = || Trouble::Other("Install “gvfs-backends” and “gvfs-fuse” to connect to servers.".into());
    let mut child = gio(&["mount", &uri])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| missing())?;
    let (Some(mut to), Some(out), Some(err)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
        proc::end(child);
        return Err(Trouble::Other("It could not be asked".into()));
    };
    let (tx, rx) = mpsc::channel();
    let hear = |mut from: Box<dyn Read + Send>, bad: bool| {
        let tx = tx.clone();
        sync::spawn("gio", move || {
            let mut b = [0; 1024];
            while let Ok(n @ 1..) = from.read(&mut b) {
                if tx.send((bad, b[..n].to_vec())).is_err() {
                    break;
                }
            }
        })
    };
    let heard = hear(Box::new(out), false) & hear(Box::new(err), true);
    drop(tx);
    let mut talk = Talk { login: l, new: String::new(), asked: 0 };
    let (mut bad, end) = (String::new(), Instant::now() + LONGEST);
    let mut result = if heard { Ok(()) } else { Err(Trouble::Other("The system is too busy".into())) };
    while result.is_ok() {
        match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok((true, b)) => bad += &String::from_utf8_lossy(&b),
            Ok((false, b)) => match talk.hear(&String::from_utf8_lossy(&b)) {
                Ok(Some(answer)) => {
                    let _ = to.write_all(format!("{answer}\n").as_bytes()).and_then(|()| to.flush());
                }
                Ok(None) => {}
                Err(t) => result = Err(t),
            },
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => result = Err(Trouble::Other("The server does not answer".into())),
        }
    }
    if result.is_err() {
        proc::end(child);
        return result.map(|()| PathBuf::new());
    }
    drop(to);
    let ok = child.wait().is_ok_and(|s| s.success());
    if !ok && !bad.contains("already mounted") {
        return Err(refused(&bad, l));
    }
    let o = proc::run(&mut gio(&["info", "-a", "standard::type", &uri]), proc::LONG).map_err(|_| missing())?;
    let text = o.text();
    text.lines()
        .find_map(|t| t.strip_prefix("local path: "))
        .map(PathBuf::from)
        .ok_or_else(|| if text.is_empty() { Trouble::Other(plain(&o.why())) } else { missing() })
}

/// What an error of the service means here.
fn refused(bad: &str, l: &Login) -> Trouble {
    let low = bad.to_lowercase();
    if ["permission denied", "authentication", "login"].iter().any(|w| low.contains(w)) {
        return Trouble::Password(!l.password.is_empty());
    }
    if low.contains("not supported") || low.contains("isn’t supported") || low.contains("doesn’t implement") {
        return Trouble::Other("Install “gvfs-backends” and “gvfs-fuse” to connect to such servers.".into());
    }
    Trouble::Other(plain(bad))
}

/// "gio: sftp://me@box/: Connection refused" without what comes before.
fn plain(bad: &str) -> String {
    let line = bad.lines().find(|l| !l.trim().is_empty()).unwrap_or("It did not work").trim();
    let line = line.strip_prefix("gio: ").unwrap_or(line);
    match line.split_once(": ") {
        Some((a, rest)) if a.contains("://") => rest.into(),
        _ => line.into(),
    }
}

/// The questions of `gio mount`, one after the other.
struct Talk<'a> {
    login: &'a Login,
    /// What it has said since the last answer.
    new: String,
    /// How often it wanted the password.
    asked: u32,
}

impl Talk<'_> {
    fn hear(&mut self, more: &str) -> Result<Option<String>, Trouble> {
        self.new += more;
        // A question ends without a new line.
        let ask = self.new.rsplit('\n').next().unwrap_or_default();
        if !ask.ends_with(": ") {
            return Ok(None);
        }
        let l = self.login;
        let answer = if ask.starts_with("User") {
            l.user.clone() // Nothing: the one it proposes.
        } else if ask.starts_with("Domain") {
            String::new()
        } else if ask.starts_with("Password") {
            self.asked += 1;
            if l.password.is_empty() || self.asked > 1 {
                return Err(Trouble::Password(!l.password.is_empty()));
            }
            l.password.clone()
        } else if ask.starts_with("Choice") {
            let said: Vec<&str> =
                self.new.lines().map(str::trim).filter(|t| !t.is_empty() && !t.starts_with("Choice")).collect();
            let (choices, words): (Vec<&str>, Vec<&str>) =
                said.into_iter().partition(|t| t.starts_with('[') && t.contains("] "));
            if !l.trust {
                return Err(Trouble::Unknown(words.join("\n")));
            }
            // "[1] Log In Anyway", "[2] Cancel Login"
            let yes = choices.iter().find(|c| !c.to_lowercase().contains("cancel"));
            match yes.and_then(|c| c.strip_prefix('[')?.split(']').next()) {
                Some(n) => n.into(),
                None => return Err(Trouble::Other("It asks something that Platter does not know".into())),
            }
        } else {
            return Ok(None);
        };
        self.new.clear();
        Ok(Some(answer))
    }
}

/// The folder in which the service shows all servers.
fn root() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("gvfs")).filter(|p| p.is_absolute())
}

/// Is it one of these?
pub fn is_one(p: &Path) -> bool {
    root().is_some_and(|r| p.parent() == Some(&r))
}

/// What is connected: the kind, a name and the folder.
pub fn connected() -> Vec<(String, String, PathBuf)> {
    let Some(root) = root() else { return Vec::new() };
    // It is a program that shows them, and any program can hang.
    let names = sync::within(Duration::from_secs(1), move || {
        let l = std::fs::read_dir(root).into_iter().flatten().flatten();
        l.map(|e| e.path()).collect::<Vec<_>>()
    });
    let mut all: Vec<_> = names
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| name(&p.file_name()?.to_string_lossy()).map(|(kind, name)| (kind, name, p)))
        .collect();
    all.sort();
    all
}

/// "sftp:host=box,user=me" is `me` on `box`. Phones and cameras, which are
/// there as well, are no servers.
fn name(folder: &str) -> Option<(String, String)> {
    let (kind, rest) = folder.split_once(':')?;
    let kind = if kind == "smb-share" { "smb" } else { kind };
    if !KINDS.contains(&kind) {
        return None;
    }
    let get = |k: &str| {
        rest.split(',').find_map(|p| p.strip_prefix(k)?.strip_prefix('=')).map(|v| {
            // Coded once more than an address is.
            trash::decode(v).to_string_lossy().into_owned()
        })
    };
    let server = get("host").or_else(|| get("server")).unwrap_or_else(|| rest.into());
    Some((
        kind.into(),
        match (get("share"), get("user")) {
            (Some(s), _) => format!("{s} on {server}"),
            (None, Some(u)) => format!("{u} on {server}"),
            _ => server,
        },
    ))
}

/// Let go of a server.
pub fn disconnect(folder: &Path) -> Result<(), String> {
    let mut c = gio(&["mount", "-u"]);
    match proc::run(c.arg(folder), proc::LONG) {
        Ok(o) if o.ok() => Ok(()),
        Ok(o) => Err(plain(&o.why())),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_as_people_type_them() {
        let l = Login::read("me@box");
        assert_eq!((l.address.as_str(), l.user.as_str()), ("sftp://box", "me"));
        assert_eq!(Login::read(r"\\nas\films").address, "smb://nas/films");
        assert_eq!(Login::read(" ssh://box:2222/srv ").address, "sftp://box:2222/srv");
        let l = Login::read("ftp://me:se%40cret@box/a@b");
        assert_eq!((l.address.as_str(), l.user.as_str(), l.password.as_str()), ("ftp://box/a@b", "me", "se@cret"));
        assert_eq!(l.uri(), "ftp://me@box/a@b");
        let l = Login { user: "a b@c".into(), ..Login::read("smb://nas/x") };
        assert_eq!(l.uri(), "smb://a%20b%40c@nas/x");
        assert!(knows("sftp://x") && !knows("https://x") && !knows("file:///x") && !knows("x"));
    }

    #[test]
    fn names_of_what_is_connected() {
        let n = |s| name(s).map(|n| n.1);
        assert_eq!(n("sftp:host=box,user=me").as_deref(), Some("me on box"));
        assert_eq!(n("smb-share:server=nas,share=our%20films").as_deref(), Some("our films on nas"));
        assert_eq!(n("ftp:host=box").as_deref(), Some("box"));
        assert_eq!(n("mtp:host=Phone"), None);
    }

    #[test]
    fn its_questions_are_answered_once() {
        let l = Login { user: "me".into(), password: "secret".into(), ..Login::read("smb://nas/x") };
        let mut t = Talk { login: &l, new: String::new(), asked: 0 };
        assert_eq!(t.hear("Password required for share x on nas\nUser [ravi"), Ok(None));
        assert_eq!(t.hear("]: "), Ok(Some("me".into())));
        assert_eq!(t.hear("Domain [WORKGROUP]: "), Ok(Some(String::new())));
        assert_eq!(t.hear("Password: "), Ok(Some("secret".into())));
        assert_eq!(t.hear("\nPassword: "), Err(Trouble::Password(true)));
    }

    #[test]
    fn a_server_that_is_not_known_is_never_trusted_unasked() {
        let mut l = Login::read("me@box");
        let q = "Can’t verify the identity of “box”.\nThe key is SHA256:abc.\n[1] Log In Anyway\n[2] Cancel Login\nChoice: ";
        let ask = |l: &Login| Talk { login: l, new: String::new(), asked: 0 }.hear(q);
        let Err(Trouble::Unknown(said)) = ask(&l) else { panic!() };
        assert!(said.contains("SHA256:abc") && !said.contains("[1]"), "{said}");
        l.trust = true;
        assert_eq!(ask(&l), Ok(Some("1".into())));
    }
}
