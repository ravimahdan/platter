//! Mounting through the desktop's disk service. Needs a drive to try it on, so
//! it only runs when asked to. A disc image will do, and needs no root:
//!
//!     truncate -s 32M /tmp/test.img && mkfs.vfat /tmp/test.img
//!     udisksctl loop-setup -f /tmp/test.img
//!     PLATTER_TEST_DEVICE=/dev/loopN cargo test --test mount -- --ignored

use platter::core::drives::{mount, unmount};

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
