//! Who may do what with a file or a folder, in words instead of octal digits.

use std::fs::File;
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use super::identity::Identity;

/// The three groups of people that rights are given to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Who {
    Owner,
    Group,
    Others,
}

/// What one of them may do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Access {
    Nothing,
    /// Only for folders: see the names, but open nothing.
    Names,
    Read,
    Write,
    /// A combination that has no everyday meaning. Left as it is.
    Other(u32),
}

impl Who {
    fn shift(self) -> u32 {
        match self {
            Who::Owner => 6,
            Who::Group => 3,
            Who::Others => 0,
        }
    }
}

/// What can be chosen for a file, or for a folder.
pub fn choices(dir: bool) -> &'static [Access] {
    if dir {
        &[Access::Nothing, Access::Names, Access::Read, Access::Write]
    } else {
        &[Access::Nothing, Access::Read, Access::Write]
    }
}

/// The same as a sentence.
pub fn words(a: Access, dir: bool) -> &'static str {
    match (a, dir) {
        (Access::Nothing, _) => "No access",
        (Access::Names, _) => "See the names only",
        (Access::Read, true) => "Open files",
        (Access::Read, false) => "Read",
        (Access::Write, true) => "Open, create and delete files",
        (Access::Write, false) => "Read and write",
        (Access::Other(_), _) => "Something unusual",
    }
}

/// What the rights allow someone.
pub fn access(mode: u32, who: Who, dir: bool) -> Access {
    let b = mode >> who.shift() & 7;
    match (dir, b) {
        (_, 0) => Access::Nothing,
        (true, 4) => Access::Names,
        (true, 5) | (false, 4 | 5) => Access::Read,
        (true, 7) | (false, 6 | 7) => Access::Write,
        _ => Access::Other(b),
    }
}

/// Can it be started as a program?
pub fn runs(mode: u32) -> bool {
    mode & 0o111 != 0
}

/// Whoever may read it may also run it, or nobody may.
pub fn with_run(mode: u32, on: bool) -> u32 {
    if on { mode | (mode & 0o444) >> 2 } else { mode & !0o111 }
}

/// The rights after giving someone this access.
pub fn with(mode: u32, who: Who, a: Access, dir: bool) -> u32 {
    let run = u32::from(!dir && runs(mode));
    let b = match a {
        Access::Nothing => 0,
        Access::Names => 4,
        Access::Read => 4 | if dir { 1 } else { run },
        Access::Write => 6 | if dir { 1 } else { run },
        Access::Other(b) => b & 7,
    };
    mode & !(7 << who.shift()) | b << who.shift()
}

/// What a file inside gets when its folder has the rights `folder`. Whether it
/// is a program does not change.
pub fn inside(folder: u32, file: u32) -> u32 {
    let mut m = file;
    for who in [Who::Owner, Who::Group, Who::Others] {
        let a = match access(folder, who, true) {
            Access::Names | Access::Other(_) => Access::Nothing,
            a => a,
        };
        m = with(m, who, a, false);
    }
    // Removing every right would also forget that it is a program.
    if runs(file) { with_run(m, true) } else { m }
}

/// Returns what it was before.
pub fn set(path: &Path, mode: u32) -> io::Result<u32> {
    let old = std::fs::metadata(path)?.mode() & 0o7777;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode & 0o7777))?;
    Ok(old)
}

/// Give an item to another group.
pub fn set_group(path: &Path, gid: u32) -> io::Result<()> {
    std::os::unix::fs::chown(path, None, Some(gid))
}

/// Give an item to another user. Only root can do that, so the desktop asks for a
/// password each time, and this waits for it. `id`: it has to be this one.
/// `false` if the question was closed.
///
/// Root does not get the path: until the password is typed, any other program
/// could put a link to something else there. It gets the item itself, opened
/// here and looked at, as its standard input.
pub fn set_owner(path: &Path, id: &Identity, uid: u32) -> Result<bool, String> {
    let item = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_PATH).open(path);
    let item: File = item.map_err(|e| super::ops::why(&e))?;
    if !item.metadata().is_ok_and(|m| Identity::of(&m).same(id)) {
        return Err("Something else is in its place now. Look at it again".into());
    }
    // Never found by way of `PATH`, which other programs can change.
    let chown = ["/usr/bin/chown", "/bin/chown", "/run/current-system/sw/bin/chown"];
    let chown = chown.into_iter().find(|p| Path::new(p).exists()).ok_or("“chown” is not installed")?;
    let root = rustix::process::geteuid().is_root();
    let mut c = if root { Command::new(chown) } else { Command::new("pkexec") };
    if !root {
        c.arg(chown);
    }
    c.args(["--", &uid.to_string(), "/proc/self/fd/0"]);
    // Away from the terminal, so that the desktop asks and not that.
    // SAFETY: setsid only changes the new process, and may be called between fork
    // and exec.
    unsafe { c.pre_exec(|| rustix::process::setsid().map(|_| ()).map_err(Into::into)) };
    match c.stdin(item).stdout(Stdio::null()).stderr(Stdio::null()).status() {
        Ok(s) if s.success() => Ok(true),
        Ok(s) if !root && s.code() == Some(126) => Ok(false),
        Ok(s) if !root && s.code() == Some(127) => Err("The password was not accepted".into()),
        Ok(_) => Err("The drive does not allow it".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err("“pkexec” is not installed".into()),
        Err(e) => Err(super::ops::why(&e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_bits_agree() {
        for dir in [true, false] {
            for start in [0o000, 0o644, 0o755, 0o4711] {
                for who in [Who::Owner, Who::Group, Who::Others] {
                    for &a in choices(dir) {
                        let m = with(start, who, a, dir);
                        assert_eq!(access(m, who, dir), a, "{start:o} {who:?} {a:?}");
                        // Nothing else has changed.
                        assert_eq!((m ^ start) & !(7 << who.shift()), 0);
                    }
                }
            }
        }
        assert_eq!(access(0o300, Who::Owner, true), Access::Other(3));
        assert_eq!(with(0o755, Who::Others, Access::Nothing, false), 0o750);
        assert_eq!(with(0o700, Who::Group, Access::Read, false), 0o750);
    }

    #[test]
    fn programs() {
        assert_eq!([with_run(0o644, true), with_run(0o640, true), with_run(0o755, false)], [0o755, 0o750, 0o644]);
        assert_eq!([inside(0o750, 0o644), inside(0o755, 0o700), inside(0o700, 0o666)], [0o640, 0o755, 0o600]);
    }
}
