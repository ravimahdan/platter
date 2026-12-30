//! Names of owners and groups. Each number is looked up once.

use super::sync::lock;
use std::collections::HashMap;
use std::ffi::CStr;
use std::sync::{Arc, Mutex, OnceLock};

type Names = Mutex<HashMap<u32, Arc<str>>>;

fn cached(all: &'static OnceLock<Names>, id: u32, find: fn(u32) -> Option<String>) -> Arc<str> {
    let all = all.get_or_init(Default::default);
    if let Some(n) = lock(all).get(&id) {
        return n.clone();
    }
    let name: Arc<str> = find(id).unwrap_or_else(|| id.to_string()).into();
    lock(all).insert(id, name.clone());
    name
}

/// The name that belongs to a number, or the number itself.
pub fn user(uid: u32) -> Arc<str> {
    static ALL: OnceLock<Names> = OnceLock::new();
    cached(&ALL, uid, |id| {
        let mut buf = vec![0; 16 * 1024];
        // SAFETY: every pointer is to memory that lives through the call, and
        // the name is copied out before the buffer goes away.
        unsafe {
            let mut e: libc::passwd = std::mem::zeroed();
            let mut found = std::ptr::null_mut();
            libc::getpwuid_r(id, &mut e, buf.as_mut_ptr(), buf.len(), &mut found);
            (!found.is_null()).then(|| CStr::from_ptr(e.pw_name).to_string_lossy().into_owned())
        }
    })
}

/// The same for a group.
pub fn group(gid: u32) -> Arc<str> {
    static ALL: OnceLock<Names> = OnceLock::new();
    cached(&ALL, gid, |id| {
        let mut buf = vec![0; 64 * 1024];
        // SAFETY: as above.
        unsafe {
            let mut e: libc::group = std::mem::zeroed();
            let mut found = std::ptr::null_mut();
            libc::getgrgid_r(id, &mut e, buf.as_mut_ptr(), buf.len(), &mut found);
            (!found.is_null()).then(|| CStr::from_ptr(e.gr_name).to_string_lossy().into_owned())
        }
    })
}

/// The groups this user is in, which are those a file can be given to.
pub fn mine() -> Vec<(u32, Arc<str>)> {
    let mut v: Vec<u32> = rustix::process::getgroups().unwrap_or_default().into_iter().map(|g| g.as_raw()).collect();
    v.push(rustix::process::getegid().as_raw());
    v.sort_unstable();
    v.dedup();
    let mut v: Vec<(u32, Arc<str>)> = v.into_iter().map(|g| (g, group(g))).collect();
    v.sort_by(|a, b| a.1.cmp(&b.1));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_has_a_name_and_strangers_a_number() {
        // Not in the sandboxes that packages are built in.
        let there = |f| std::fs::read_to_string(f).is_ok_and(|s: String| s.starts_with("root:"));
        if there("/etc/passwd") && there("/etc/group") {
            assert_eq!((&*user(0), &*group(0)), ("root", "root"));
        }
        assert_eq!(&*user(3_999_999_999), "3999999999");
    }
}
