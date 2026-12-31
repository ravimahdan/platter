//! Mounting through the desktop's disk service. Needs a drive to try it on, so
//! it only runs when asked to. A disc image will do, and needs no root:
//!
//!     truncate -s 32M /tmp/test.img && mkfs.vfat /tmp/test.img
//!     udisksctl loop-setup -f /tmp/test.img
//!     PLATTER_TEST_DEVICE=/dev/loopN cargo test --test mount -- --ignored

use platter::core::archive::Secret;
use platter::core::drives::{NotOpened, mount, unlock, unlock_with_file, unmount};

#[test]
#[ignore = "needs PLATTER_TEST_DEVICE"]
fn mounts_and_unmounts() {
    let dev = std::env::var("PLATTER_TEST_DEVICE").expect("PLATTER_TEST_DEVICE is set");
    assert!(dev.starts_with("/dev/loop"), "only ever try this on a disc image");
    let at = mount(&dev).unwrap();
    assert!(at.is_dir());
    assert_eq!(mount(&dev).unwrap(), at, "already mounted is not an error");
    std::fs::write(at.join("hello"), "hi").unwrap();

    // In use, so it must refuse and say why.
    let open = std::fs::File::open(at.join("hello")).unwrap();
    let why = unmount(&dev).unwrap_err();
    assert!(why.contains("busy"), "{why}");
    drop(open);

    unmount(&dev).unwrap();
    assert!(!at.join("hello").exists());
    let why = mount("/dev/does-not-exist").unwrap_err();
    assert!(!why.is_empty() && !why.contains("GDBus"), "{why}");
}

/// The same with an encrypted one. For a disc image of its own, whose password is
/// "letmein" and that a key file opens as well:
///
///     truncate -s 32M /tmp/locked.img && head -c 512 /dev/urandom > /tmp/key
///     echo -n letmein | cryptsetup luksFormat --type luks2 /tmp/locked.img -
///     echo -n letmein | cryptsetup luksAddKey -d - /tmp/locked.img /tmp/key
///
/// There has to be a file system in it.
#[test]
#[ignore = "needs PLATTER_TEST_LOCKED and PLATTER_TEST_KEY"]
fn a_real_encrypted_drive_opens_with_its_key_file() {
    let dev = std::env::var("PLATTER_TEST_LOCKED").expect("PLATTER_TEST_LOCKED is set");
    let key = std::path::PathBuf::from(std::env::var_os("PLATTER_TEST_KEY").expect("PLATTER_TEST_KEY is set"));
    assert!(["/dev/loop", "/dev/vd"].iter().any(|d| dev.starts_with(d)), "only ever try this on a disc image");
    let d = tempfile::tempdir().unwrap();
    let other = d.path().join("other");
    std::fs::write(&other, "not this one").unwrap();
    assert_eq!(unlock_with_file(&dev, &other), Err(NotOpened::Password));
    assert_eq!(unlock(&dev, &Secret("wrong".into())), Err(NotOpened::Password));

    let at = unlock_with_file(&dev, &key).unwrap();
    std::fs::write(at.join("hello"), "hi").unwrap();
    println!("OPENED at {}", at.display());
}
