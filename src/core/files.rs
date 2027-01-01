//! Small files of our own: written whole or not at all.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::unfinished::{new_file, temp_name};

/// Replace the contents of a file. After a crash or on a full disk either the
/// old or the new contents are there, never half of them.
pub fn write(file: &Path, contents: &[u8]) -> io::Result<()> {
    // Settings are often links into a folder that is kept elsewhere: change
    // the file there, and leave the link alone.
    let file = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let dir = file.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    file.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let tmp = temp_name(&file);
    // Closed to others until it has the rights of the old one. A new one gets the
    // usual rights.
    let old = fs::metadata(&file).ok();
    let id = new_file(&tmp, if old.is_some() { 0o600 } else { 0o666 }, |f| {
        if let Some(m) = &old {
            f.set_permissions(m.permissions())?;
        }
        f.write_all(contents)?;
        f.sync_all()
    })?;
    fs::rename(&tmp, &file).inspect_err(|_| {
        // Only what was made here, whatever else has that name by now.
        if id.still_at(&tmp).unwrap_or(false) {
            let _ = fs::remove_file(&tmp);
        }
    })
}

/// Make an empty file that only its owner can read, if there is none yet.
pub fn make_private(file: &Path) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::create_dir_all(file.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    fs::OpenOptions::new().append(true).create(true).mode(0o600).open(file)?;
    Ok(())
}

/// Read a text. What is no text in it is replaced, so that one bad byte does
/// not lose the rest. A file that is not there is empty.
pub fn read(file: &Path) -> io::Result<String> {
    match fs::read(file) {
        Ok(b) => Ok(String::from_utf8(b).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e),
    }
}

/// Put a file that cannot be used out of the way, under a name that is free.
pub fn set_aside(file: &Path) -> io::Result<PathBuf> {
    let mut name = file.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_os_string();
    name.push(".damaged");
    let to = super::ops::free_name(&file.with_file_name(name));
    super::ops::rename_new(file, &to)?;
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_or_not_at_all() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a/b/settings");
        write(&f, b"one").unwrap();
        fs::set_permissions(&f, fs::Permissions::from_mode(0o600)).unwrap();
        // Through a link, which stays one.
        let l = d.path().join("link");
        symlink(&f, &l).unwrap();
        write(&l, b"two").unwrap();
        assert_eq!(
            (read(&f).unwrap().as_str(), fs::metadata(&f).unwrap().permissions().mode() & 0o777),
            ("two", 0o600)
        );
        assert!(l.is_symlink());
        assert_eq!(fs::read_dir(f.parent().unwrap()).unwrap().count(), 1);
        // Where a folder has the name nothing is lost.
        assert!(write(d.path(), b"x").is_err());
        assert_eq!(read(&d.path().join("none")).unwrap(), "");
        fs::write(&f, b"a\xffb").unwrap();
        assert_eq!(read(&f).unwrap(), "a\u{fffd}b");
        assert_eq!(set_aside(&f).unwrap(), f.with_file_name("settings.damaged"));
        assert!(!f.exists());
    }

    #[test]
    fn many_at_once_leave_one_whole_file() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("f");
        std::thread::scope(|s| {
            for i in 0..8u8 {
                let f = &f;
                s.spawn(move || (0..10).for_each(|_| write(f, &vec![b'a' + i; 50_000]).unwrap()));
            }
        });
        let b = fs::read(&f).unwrap();
        assert!(b.len() == 50_000 && b.iter().all(|c| *c == b[0]));
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);
    }
}
