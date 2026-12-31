//! Finds every drive and says how full it is.
//!
//! Reads `/sys`, the udev database and `/proc/self/mountinfo` directly, so a
//! full refresh takes well under a millisecond and needs no root access.

use std::collections::HashMap;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Duration;

use super::archive::Secret;
use super::proc;
use super::sync::lock;

/// How a drive is connected.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bus {
    Nvme,
    Sata,
    Usb,
    Card,
    Optical,
    Virtual,
    Network,
    Other,
}

/// What a partition is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    /// Holds files a person would open.
    Data,
    /// Boot, recovery, swap and reserved partitions.
    System(&'static str),
    /// Encrypted and still locked.
    Locked,
    /// No file system we recognise.
    Unknown,
}

/// How full a file system is, in bytes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Usage {
    pub total: u64,
    pub used: u64,
    /// What an ordinary user can still write.
    pub free: u64,
    /// Kept back for root by the file system (5 % on ext4 by default).
    pub reserved: u64,
}

impl Usage {
    /// The part that is used, from 0 to 1.
    pub fn fraction(&self) -> f32 {
        // Same rule as `df`: measured against the space a user can fill.
        let usable = self.used + self.free;
        if usable == 0 { 0.0 } else { (self.used as f64 / usable as f64) as f32 }
    }
}

/// A partition, or a folder on a server.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Volume {
    /// `/dev/sda1`, or `host:/share` for a network mount.
    pub dev: String,
    pub name: String,
    pub fs: String,
    pub size: u64,
    pub mount: Option<PathBuf>,
    pub usage: Option<Usage>,
    pub role: Role,
    pub read_only: bool,
}

/// A drive with its partitions.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Disk {
    /// Kernel name, such as `nvme0n1`.
    pub id: String,
    pub model: String,
    pub bus: Bus,
    pub rotational: bool,
    /// Says of itself that its storage can be taken out. USB sticks do;
    /// external disks and SSDs do not.
    pub removable: bool,
    pub size: u64,
    pub volumes: Vec<Volume>,
}

/// What a person would call the thing in their hand.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Form {
    /// Built in, no moving parts.
    Ssd,
    /// Built in, spinning.
    HardDisk,
    ExternalSsd,
    ExternalDisk,
    Stick,
    Card,
    Disc,
    Network,
}

impl Disk {
    /// What it looks like, for its icon.
    pub fn form(&self) -> Form {
        match self.bus {
            Bus::Usb if self.rotational => Form::ExternalDisk,
            Bus::Usb if self.removable => Form::Stick,
            Bus::Usb => Form::ExternalSsd,
            Bus::Card => Form::Card,
            Bus::Optical => Form::Disc,
            Bus::Network => Form::Network,
            _ if self.rotational => Form::HardDisk,
            _ => Form::Ssd,
        }
    }

    /// The same in words.
    pub fn kind(&self) -> &'static str {
        match (self.form(), self.bus) {
            (_, Bus::Virtual) => "Virtual disk",
            (Form::Ssd, Bus::Nvme) => "Internal SSD, NVMe",
            (Form::Ssd, _) => "Internal SSD",
            (Form::HardDisk, _) => "Internal hard disk",
            (Form::ExternalSsd, _) => "External SSD, USB",
            (Form::ExternalDisk, _) => "External hard disk, USB",
            (Form::Stick, _) => "USB stick",
            (Form::Card, _) => "Memory card",
            (Form::Disc, _) => "Optical drive",
            (Form::Network, _) => "Network",
        }
    }

    /// Can it be unplugged?
    pub fn external(&self) -> bool {
        matches!(self.bus, Bus::Usb | Bus::Card)
    }

    /// Those with files of a person on them.
    pub fn data_volumes(&self) -> impl Iterator<Item = &Volume> {
        self.volumes.iter().filter(|v| !matches!(v.role, Role::System(_)))
    }

    /// Used and free space added up over the volumes that can be measured.
    pub fn totals(&self) -> Option<(u64, u64)> {
        let mut any = false;
        let mut sum = (0, 0);
        for u in self.data_volumes().filter_map(|v| v.usage) {
            any = true;
            sum.0 += u.used;
            sum.1 += u.free;
        }
        any.then_some(sum)
    }
}

/// All drives at one moment.
pub type Snapshot = Arc<Vec<Disk>>;

// ---------------------------------------------------------------- mountinfo

/// One line of `/proc/self/mountinfo`.
#[derive(Clone, Debug, PartialEq)]
pub struct Mount {
    pub devno: String,
    pub root: String,
    pub point: PathBuf,
    pub fs: String,
    pub source: String,
    pub read_only: bool,
}

/// mountinfo writes spaces and tabs as `\040`, `\011` and so on.
fn unescape(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c)) {
            let v = b[i + 1..i + 4].iter().fold(0u32, |a, c| a * 8 + (c - b'0') as u32);
            out.push(v as u8);
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

/// Read the text of `/proc/self/mountinfo`.
pub fn parse_mountinfo(text: &str) -> Vec<Mount> {
    use std::os::unix::ffi::OsStringExt;
    text.lines()
        .filter_map(|line| {
            let (left, right) = line.split_once(" - ")?;
            let l: Vec<&str> = left.split(' ').collect();
            let mut r = right.split(' ');
            let fs = r.next()?.to_string();
            let source = String::from_utf8_lossy(&unescape(r.next()?)).into_owned();
            Some(Mount {
                devno: l.get(2)?.to_string(),
                root: String::from_utf8_lossy(&unescape(l.get(3)?)).into_owned(),
                point: PathBuf::from(std::ffi::OsString::from_vec(unescape(l.get(4)?))),
                read_only: l.get(5)?.split(',').any(|o| o == "ro"),
                fs,
                source,
            })
        })
        .collect()
}

/// Everything that is mounted right now. Read as bytes, because one folder with
/// an odd name must not hide all the others.
pub fn mounts() -> Vec<Mount> {
    let text = std::fs::read("/proc/self/mountinfo").unwrap_or_default();
    parse_mountinfo(&String::from_utf8_lossy(&text))
}

/// The mount a file lives on: the longest mount point that contains it.
pub fn mount_of(path: &Path) -> Option<Mount> {
    mounts()
        .into_iter()
        .filter(|m| path.starts_with(&m.point))
        // `max_by_key` keeps the last of equals, which is the topmost mount.
        .max_by_key(|m| m.point.as_os_str().len())
}

// ------------------------------------------------------------------- lookups

fn read(p: impl AsRef<Path>) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

fn sectors(dir: &Path) -> u64 {
    // sysfs counts in 512-byte units whatever the real sector size is.
    read(dir.join("size")).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0) * 512
}

/// udev escapes awkward characters as `\x20`.
fn unhex(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && b.get(i + 1) == Some(&b'x')
            && let Some(v) = s.get(i + 2..i + 4).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).trim().to_string()
}

fn udev(devno: &str) -> HashMap<String, String> {
    read(format!("/run/udev/data/b{devno}"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.strip_prefix("E:")?.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// Ask how full it is. Can hang if a server does not answer.
pub fn usage(path: &Path) -> Option<Usage> {
    let s = rustix::fs::statvfs(path).ok()?;
    if s.f_blocks == 0 {
        return None;
    }
    let unit = if s.f_frsize > 0 { s.f_frsize } else { s.f_bsize };
    Some(Usage {
        total: s.f_blocks * unit,
        used: s.f_blocks.saturating_sub(s.f_bfree) * unit,
        free: s.f_bavail * unit,
        reserved: s.f_bfree.saturating_sub(s.f_bavail) * unit,
    })
}

/// A network server that has gone away makes `statvfs` hang for minutes, so
/// ask from a throwaway thread, and never have two asking about the same mount.
fn usage_with_timeout(path: &Path) -> Option<Usage> {
    static BUSY: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    {
        let mut busy = lock(&BUSY);
        if busy.iter().any(|p| p == path) {
            return None;
        }
        busy.push(path.to_path_buf());
    }
    let (tx, rx) = mpsc::channel();
    let p = path.to_path_buf();
    let started = super::sync::spawn("usage", move || {
        let u = usage(&p);
        lock(&BUSY).retain(|q| *q != p);
        let _ = tx.send(u);
    });
    if !started {
        lock(&BUSY).retain(|q| q != path);
    }
    rx.recv_timeout(Duration::from_millis(800)).ok().flatten()
}

fn role(props: &HashMap<String, String>, fs: &str, size: u64, mount: Option<&Path>) -> Role {
    let part = props.get("ID_PART_ENTRY_TYPE").map(|s| s.to_ascii_lowercase()).unwrap_or_default();
    match part.as_str() {
        "c12a7328-f81f-11d2-ba4b-00a0c93ec93b" | "0xef" => return Role::System("Boot (EFI)"),
        "e3c9e316-0b5c-4db8-817d-f92df00215ae" => return Role::System("Microsoft reserved"),
        "de94bba4-06d1-4d40-a16a-bfd50179d6ac" | "0x27" => return Role::System("Recovery"),
        "0657fd6d-a4ab-43c4-84e5-0933c84b4f4f" | "0x82" => return Role::System("Swap"),
        "21686148-6449-6e6f-744e-656564454649" => return Role::System("BIOS boot"),
        _ => {}
    }
    match fs {
        "swap" => return Role::System("Swap"),
        "crypto_LUKS" | "BitLocker" => return Role::Locked,
        "LVM2_member" | "linux_raid_member" | "zfs_member" => return Role::System("Part of a pool"),
        _ => {}
    }
    if let Some(m) = mount
        && (m.starts_with("/boot") || m.starts_with("/efi"))
    {
        return Role::System("Boot");
    }
    // FAT partitions this small on a fixed layout are boot helpers.
    if fs == "vfat" && size < 1_100_000_000 && !props.contains_key("ID_FS_LABEL") && mount.is_none() {
        return Role::System("Boot");
    }
    if fs.is_empty() && mount.is_none() {
        return if size < 64 << 20 { Role::System("Reserved") } else { Role::Unknown };
    }
    Role::Data
}

fn name_for(props: &HashMap<String, String>, mount: Option<&Path>, size: u64, fs: &str) -> String {
    if let Some(label) = props.get("ID_FS_LABEL_ENC").map(|l| unhex(l)).filter(|l| !l.is_empty()) {
        return label;
    }
    match mount {
        Some(m) if m == Path::new("/") => "System".into(),
        Some(m) if m == Path::new("/home") => "Home".into(),
        Some(m) if m.starts_with("/boot") => "Boot".into(),
        Some(m) => m.file_name().map_or_else(|| m.display().to_string(), |n| n.to_string_lossy().into_owned()),
        None if fs == "swap" => "Swap".into(),
        None => format!("{} volume", super::fmt::bytes(size)),
    }
}

/// `/sys/class/block/X/holders` leads from a partition to the LUKS, LVM or RAID
/// device on top of it, which is where the file system really is.
fn resolve_holders(dev: &str, out: &mut Vec<String>, depth: usize) {
    let holders: Vec<String> = std::fs::read_dir(format!("/sys/class/block/{dev}/holders"))
        .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    if holders.is_empty() || depth > 6 {
        out.push(dev.to_string());
    } else {
        for h in holders {
            resolve_holders(&h, out, depth + 1);
        }
    }
}

fn volume(dev: &str, mounts: &[Mount]) -> Option<Volume> {
    let sys = PathBuf::from(format!("/sys/class/block/{dev}"));
    let size = sectors(&sys);
    if size == 0 {
        return None;
    }
    let devno = read(sys.join("dev"))?;
    let props = udev(&devno);
    let mapper = read(sys.join("dm/name")).map(|n| format!("/dev/mapper/{n}"));
    let node = format!("/dev/{dev}");
    // btrfs reports an invented device number, so match on the source as well.
    let mount = mounts
        .iter()
        .filter(|m| m.devno == devno || m.source == node || mapper.as_deref() == Some(&m.source))
        .filter(|m| !m.point.starts_with("/var/lib/docker") && !m.point.starts_with("/snap"))
        .min_by_key(|m| (m.root != "/", m.point.as_os_str().len()));
    let fs = props.get("ID_FS_TYPE").cloned().or_else(|| mount.map(|m| m.fs.clone())).unwrap_or_default();
    let point = mount.map(|m| m.point.clone());
    Some(Volume {
        name: name_for(&props, point.as_deref(), size, &fs),
        role: role(&props, &fs, size, point.as_deref()),
        usage: point.as_deref().and_then(usage),
        read_only: mount.is_some_and(|m| m.read_only),
        mount: point,
        dev: node,
        fs,
        size,
    })
}

fn is_network(fs: &str) -> bool {
    matches!(
        fs,
        "nfs"
            | "nfs4"
            | "cifs"
            | "smb3"
            | "smbfs"
            | "9p"
            | "ceph"
            | "afs"
            | "davfs"
            | "fuse.sshfs"
            | "fuse.rclone"
            | "fuse.davfs2"
            | "fuse.s3fs"
            | "fuse.glusterfs"
    )
}

static PRETEND: OnceLock<Vec<Disk>> = OnceLock::new();

/// Show these drives instead of the real ones, from the first window on. For
/// tests, which must not come near a real drive, and for pictures.
#[doc(hidden)]
pub fn pretend(disks: Vec<Disk>) {
    let _ = PRETEND.set(disks);
}

/// Look at the machine once.
pub fn snapshot() -> Vec<Disk> {
    if let Some(d) = PRETEND.get() {
        return d.clone();
    }
    let mounts = mounts();
    let mut disks = Vec::new();

    let mut names: Vec<String> = std::fs::read_dir("/sys/block")
        .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    names.sort();

    for id in names {
        // Loop devices are snaps and disc images; dm and md are reached
        // through the partitions they sit on.
        if ["loop", "ram", "zram", "dm-", "md", "fd", "nbd"].iter().any(|p| id.starts_with(p)) {
            continue;
        }
        let dir = PathBuf::from(format!("/sys/block/{id}"));
        let size = sectors(&dir);
        if size == 0 {
            continue; // A card reader or DVD drive with nothing in it.
        }
        let devno = read(dir.join("dev")).unwrap_or_default();
        let props = udev(&devno);
        let real = std::fs::canonicalize(&dir).unwrap_or_default();
        let real = real.to_string_lossy();
        let bus = if real.contains("/usb") {
            Bus::Usb
        } else if id.starts_with("nvme") {
            Bus::Nvme
        } else if id.starts_with("mmcblk") {
            Bus::Card
        } else if id.starts_with("sr") {
            Bus::Optical
        } else if id.starts_with("vd") || id.starts_with("xvd") {
            Bus::Virtual
        } else if real.contains("/ata") {
            Bus::Sata
        } else {
            Bus::Other
        };
        let rotational = read(dir.join("queue/rotational")).as_deref() == Some("1");

        // The full name from udev; sysfs cuts it off at 16 characters.
        let model = props
            .get("ID_MODEL_ENC")
            .map(|m| unhex(m))
            .filter(|m| !m.is_empty())
            .or_else(|| read(dir.join("device/model")))
            .unwrap_or_else(|| id.clone());
        let vendor = read(dir.join("device/vendor")).filter(|v| v != "ATA" && !v.starts_with("0x"));
        let model = match vendor {
            Some(v) if bus == Bus::Usb && !model.to_lowercase().contains(&v.to_lowercase()) => format!("{v} {model}"),
            _ => model,
        };

        let mut parts: Vec<(u64, String)> = std::fs::read_dir(&dir)
            .map(|d| {
                d.flatten()
                    .filter(|e| e.path().join("partition").exists())
                    .map(|e| {
                        let start = read(e.path().join("start")).and_then(|s| s.parse().ok()).unwrap_or(0);
                        (start, e.file_name().to_string_lossy().into_owned())
                    })
                    .collect()
            })
            .unwrap_or_default();
        parts.sort();
        let roots = if parts.is_empty() { vec![id.clone()] } else { parts.into_iter().map(|p| p.1).collect() };

        let mut volumes: Vec<Volume> = Vec::new();
        for part in roots {
            let mut leaves = Vec::new();
            resolve_holders(&part, &mut leaves, 0);
            for leaf in leaves {
                if let Some(v) = volume(&leaf, &mounts)
                    && !volumes.iter().any(|o| o.dev == v.dev)
                {
                    volumes.push(v);
                }
            }
        }
        let removable = read(dir.join("removable")).as_deref() == Some("1");
        disks.push(Disk { id, model, bus, rotational, removable, size, volumes });
    }

    let mut network: Vec<Volume> = Vec::new();
    for m in mounts.iter().filter(|m| is_network(&m.fs)) {
        let usage = usage_with_timeout(&m.point);
        network.push(Volume {
            dev: m.source.clone(),
            name: m.point.file_name().map_or_else(|| m.source.clone(), |n| n.to_string_lossy().into_owned()),
            fs: m.fs.trim_start_matches("fuse.").into(),
            size: usage.map_or(0, |u| u.total),
            mount: Some(m.point.clone()),
            usage,
            role: Role::Data,
            read_only: m.read_only,
        });
    }
    for (kind, name, at) in super::servers::connected() {
        let usage = usage_with_timeout(&at);
        network.push(Volume {
            dev: at.to_string_lossy().into_owned(),
            name,
            fs: kind,
            size: usage.map_or(0, |u| u.total),
            mount: Some(at),
            usage,
            role: Role::Data,
            read_only: false,
        });
    }
    if !network.is_empty() {
        disks.push(Disk {
            id: "network".into(),
            model: "Network folders".into(),
            bus: Bus::Network,
            rotational: false,
            removable: false,
            size: network.iter().map(|v| v.size).sum(),
            volumes: network,
        });
    }

    // The disk with the running system first, then internal, then plugged in.
    disks.sort_by_key(|d| {
        let system = d.volumes.iter().any(|v| v.mount.as_deref() == Some(Path::new("/")));
        let rank = match d.bus {
            _ if system => 0,
            Bus::Nvme => 1,
            Bus::Sata | Bus::Virtual | Bus::Other => 2,
            Bus::Usb | Bus::Card => 3,
            Bus::Optical => 4,
            Bus::Network => 5,
        };
        (rank, d.id.clone())
    });
    disks
}

// --------------------------------------------------------------------- watch

/// Keeps a snapshot current. The kernel says when a drive is plugged in or a
/// mount changes; free space has no such signal, so that is polled slowly.
pub struct Watcher {
    current: Arc<Mutex<Snapshot>>,
    others: Arc<Mutex<Arc<Vec<PathBuf>>>>,
    wake: mpsc::Sender<()>,
}

impl Watcher {
    /// Begin to watch. `on_change` is called from a thread.
    pub fn start(on_change: impl Fn() + Send + Sync + 'static) -> Self {
        let first = snapshot();
        let others = Arc::new(Mutex::new(Arc::new(on_no_drive(&first, &mounts()))));
        let current: Arc<Mutex<Snapshot>> = Arc::new(Mutex::new(Arc::new(first)));
        let (wake, woken) = mpsc::channel::<()>();

        let signal = wake.clone();
        // Without it new drives still show up, only seconds later.
        let _ = super::sync::spawn("drive-events", move || wait_for_events(&signal));

        let (shared, beside) = (current.clone(), others.clone());
        let _ = super::sync::spawn("drives", move || {
            loop {
                match woken.recv_timeout(Duration::from_secs(4)) {
                    Ok(()) => {
                        // Events arrive in bursts; let udev finish first.
                        std::thread::sleep(Duration::from_millis(60));
                        while woken.try_recv().is_ok() {}
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
                let fresh = snapshot();
                *lock(&beside) = Arc::new(on_no_drive(&fresh, &mounts()));
                let mut cur = lock(&shared);
                if differs(&cur, &fresh) {
                    *cur = Arc::new(fresh);
                    drop(cur);
                    on_change();
                }
            }
        });
        Self { current, others, wake }
    }

    /// The drives as they are now.
    pub fn get(&self) -> Snapshot {
        lock(&self.current).clone()
    }

    /// Folders that look as if they were on a drive, but are kept in memory
    /// or come from the system.
    pub fn others(&self) -> Arc<Vec<PathBuf>> {
        lock(&self.others).clone()
    }

    /// Look again at once.
    pub fn refresh(&self) {
        let _ = self.wake.send(());
    }
}

/// Where something is mounted that is on none of these drives.
fn on_no_drive(disks: &[Disk], mounts: &[Mount]) -> Vec<PathBuf> {
    let ours = |m: &Mount| {
        disks.iter().flat_map(|d| &d.volumes).any(|v| v.dev == m.source || v.mount.as_ref() == Some(&m.point))
    };
    // One drive can be mounted in several places, and then has several numbers.
    let known: Vec<&str> = mounts.iter().filter(|m| ours(m)).map(|m| m.devno.as_str()).collect();
    mounts.iter().filter(|m| !known.contains(&m.devno.as_str())).map(|m| m.point.clone()).collect()
}

/// Free space changes all the time as programs write. Only a change big enough
/// to see (a thousandth of the drive) is worth drawing the window again.
fn differs(old: &[Disk], new: &[Disk]) -> bool {
    let mut old = old.to_vec();
    for (a, b) in old.iter_mut().zip(new) {
        for (a, b) in a.volumes.iter_mut().zip(&b.volumes) {
            if let (Some(x), Some(y)) = (a.usage, b.usage)
                && x.total == y.total
                && x.free.abs_diff(y.free).max(x.used.abs_diff(y.used)) < x.total / 1000
            {
                a.usage = b.usage;
            }
        }
    }
    old != new
}

fn wait_for_events(signal: &mpsc::Sender<()>) {
    use rustix::event::{PollFd, PollFlags, poll};
    use rustix::net::{AddressFamily, RecvFlags, SocketFlags, SocketType, bind, netlink, recv, socket_with};

    let Ok(mounts) = std::fs::File::open("/proc/self/mountinfo") else { return };
    let hotplug = socket_with(
        AddressFamily::NETLINK,
        SocketType::DGRAM,
        SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
        Some(netlink::KOBJECT_UEVENT),
    )
    .ok()
    // Group 2 is udev's own broadcast, sent once a drive's label is known.
    .filter(|s| bind(s, &netlink::SocketAddrNetlink::new(0, 2)).is_ok());

    let mut buf = vec![0u8; 16 * 1024];
    loop {
        let mut fds = vec![PollFd::new(&mounts, PollFlags::PRI | PollFlags::ERR)];
        if let Some(s) = &hotplug {
            fds.push(PollFd::from_borrowed_fd(s.as_fd(), PollFlags::IN));
        }
        if poll(&mut fds, None).is_err() {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        let mut relevant = !fds[0].revents().is_empty();
        if let Some(s) = &hotplug {
            while let Ok((n, _)) = recv(s, &mut buf[..], RecvFlags::DONTWAIT) {
                if n == 0 {
                    break;
                }
                relevant |= memchr::memmem::find(&buf[..n.min(buf.len())], b"SUBSYSTEM=block").is_some();
            }
        }
        if relevant && signal.send(()).is_err() {
            return;
        }
        // mountinfo stays "ready" until it is read again.
        let mut sink = String::new();
        use std::io::{Read, Seek};
        let _ = (&mounts).rewind();
        let _ = (&mounts).read_to_string(&mut sink);
    }
}

// ------------------------------------------------------------------- actions

fn udisks(args: &[&str]) -> Result<String, String> {
    udisks_told(args, None)
}

fn udisks_told(args: &[&str], tell: Option<&[u8]>) -> Result<String, String> {
    let mut cmd = Command::new("udisksctl");
    // What it says is read below, so it must not be translated. Writing what
    // is still in memory to a slow stick can take very long.
    let (cmd, limit) = (cmd.env("LC_ALL", "C").args(args), Duration::from_secs(3600));
    let out = match tell {
        Some(what) => proc::tell_apart(cmd, what, limit),
        None => proc::run_apart(cmd, limit),
    }
    .map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "Install “udisks2” to mount and unmount drives.".to_string(),
        _ => e.to_string(),
    })?;
    if out.ok() {
        return Ok(out.text().trim().to_string());
    }
    let err = out.err;
    // "Error mounting /dev/x: GDBus.Error:org...Failed: the useful part"
    let msg = err.rsplit("GDBus.Error:").next().unwrap_or(&err);
    let msg = msg.split_once(": ").map_or(msg, |(_, m)| m).trim();
    Err(if msg.is_empty() { "The drive did not respond.".into() } else { msg.to_string() })
}

/// Mount a partition with udisks. Gives back where.
pub fn mount(dev: &str) -> Result<PathBuf, String> {
    let said = udisks(&["mount", "-b", dev]);
    // Whoever mounted it: the desktop may have been a moment earlier.
    if let Some(p) = mounted_at(dev) {
        return Ok(p);
    }
    // "Mounted /dev/sda1 at /media/user/Label"
    let said = said?;
    let at = said.split_once(" at ").map(|(_, p)| p.trim().trim_end_matches('.'));
    at.map(PathBuf::from).ok_or(said)
}

/// Why an encrypted drive could not be opened.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum NotOpened {
    /// The password or the key file does not fit.
    Password,
    Other(String),
}

/// Unlock an encrypted partition and mount what is in it. Gives back where.
pub fn unlock(dev: &str, password: &Secret) -> Result<PathBuf, NotOpened> {
    unlock_with(dev, password.0.as_bytes())
}

/// The largest one that the usual tools take.
const LARGEST_KEY: u64 = 8 << 20;

/// The same with a key file. All of it is the key, also a line end.
pub fn unlock_with_file(dev: &str, file: &Path) -> Result<PathBuf, NotOpened> {
    use std::io::Read;
    let not = |e: &str| NotOpened::Other(format!("The key file cannot be used: {e}"));
    let read = || {
        // Something else, such as a pipe, could keep us waiting for ever.
        if !std::fs::metadata(file)?.is_file() {
            return Ok(Err("it is not a file"));
        }
        let mut b = Vec::new();
        std::fs::File::open(file)?.take(LARGEST_KEY + 1).read_to_end(&mut b)?;
        Ok(match b.len() as u64 {
            0 => Err("it is empty"),
            n if n > LARGEST_KEY => Err("it is larger than 8 MB"),
            _ => Ok(b),
        })
    };
    let key = read().map_err(|e: std::io::Error| not(&super::ops::why(&e)))?.map_err(not)?;
    unlock_with(dev, &key)
}

fn unlock_with(dev: &str, key: &[u8]) -> Result<PathBuf, NotOpened> {
    // With what is in this file as the password: a pipe from here.
    let said = udisks_told(&["unlock", "-b", dev, "--key-file", "/dev/stdin"], Some(key));
    // "Unlocked /dev/sda1 as /dev/dm-3.", or "Device /dev/sda1 is already
    // unlocked as /dev/dm-3" if the desktop was a moment earlier.
    let (said, ok) = match said {
        Ok(s) => (s, true),
        Err(s) => (s, false),
    };
    let inside = said.rsplit_once(" as /dev/").map(|(_, d)| format!("/dev/{}", d.trim().trim_end_matches('.')));
    match inside.filter(|_| ok || said.contains("already unlocked")) {
        Some(d) => mount(&d).map_err(NotOpened::Other),
        // What the kernel, cryptsetup and BitLocker say about a wrong one.
        None if ["Operation not permitted", "No key available", "incorrect passphrase", "Incorrect passphrase"]
            .iter()
            .any(|s| said.contains(s)) =>
        {
            Err(NotOpened::Password)
        }
        None => Err(NotOpened::Other(said)),
    }
}

/// The encrypted partition this one is inside of.
fn locked_around(dev: &str) -> Option<String> {
    let sys = PathBuf::from("/sys/class/block").join(std::fs::canonicalize(dev).ok()?.file_name()?);
    if !read(sys.join("dm/uuid"))?.starts_with("CRYPT-") {
        return None;
    }
    let below = std::fs::read_dir(sys.join("slaves")).ok()?.flatten().next()?;
    Some(format!("/dev/{}", below.file_name().to_str()?))
}

/// Lock it again after use, so that the password is needed next time. Not worth
/// a question, nor a word if it does not work.
fn lock_again(around: Option<String>) {
    if let Some(d) = around
        && let Err(e) = udisks(&["lock", "-b", &d, "--no-user-interaction"])
    {
        log::info!("an encrypted drive stays unlocked: {e}");
    }
}

fn mounted_at(dev: &str) -> Option<PathBuf> {
    mounts().into_iter().find(|m| m.source == dev).map(|m| m.point)
}

/// Unmount it, after everything has been written.
pub fn unmount(dev: &str) -> Result<(), String> {
    if super::servers::is_one(Path::new(dev)) {
        return super::servers::disconnect(Path::new(dev));
    }
    let around = locked_around(dev);
    udisks(&["unmount", "-b", dev])?;
    lock_again(around);
    Ok(())
}

/// Unmount everything on a drive and power it down so it can be unplugged.
pub fn eject(disk: &Disk) -> Result<(), String> {
    for v in disk.volumes.iter().filter(|v| v.mount.is_some()) {
        unmount(&v.dev)?;
    }
    for v in disk.volumes.iter().filter(|v| v.mount.is_none()) {
        lock_again(locked_around(&v.dev));
    }
    let node = format!("/dev/{}", disk.id);
    udisks(&["power-off", "-b", &node]).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_on_no_drive() {
        let v = Volume {
            dev: "/dev/x1".into(),
            name: "x".into(),
            fs: "btrfs".into(),
            size: 1,
            mount: Some("/".into()),
            usage: None,
            role: Role::Data,
            read_only: false,
        };
        let d = Disk {
            id: "x".into(),
            model: "x".into(),
            bus: Bus::Sata,
            rotational: false,
            removable: false,
            size: 1,
            volumes: vec![v],
        };
        let m = parse_mountinfo(
            "1 0 0:30 /root / rw - btrfs /dev/x1 rw\n2 1 0:30 /home /home rw - btrfs /dev/x1 rw\n3 1 0:40 / /tmp rw - tmpfs tmpfs rw\n4 1 0:41 / /dev/shm rw - tmpfs tmpfs rw\n",
        );
        assert_eq!(on_no_drive(&[d], &m), [PathBuf::from("/tmp"), "/dev/shm".into()]);
    }

    #[test]
    fn small_changes_in_free_space_are_not_drawn() {
        let disk = |free: u64, name: &str| {
            let usage = Usage { total: 1_000_000, used: 1_000_000 - free, free, reserved: 0 };
            let v = Volume {
                dev: "/dev/x1".into(),
                name: name.into(),
                fs: "ext4".into(),
                size: 1_000_000,
                mount: Some("/x".into()),
                usage: Some(usage),
                role: Role::Data,
                read_only: false,
            };
            vec![Disk {
                id: "x".into(),
                model: "X".into(),
                bus: Bus::Usb,
                rotational: false,
                removable: true,
                size: 1_000_000,
                volumes: vec![v],
            }]
        };
        let old = disk(500_000, "A");
        assert!(!differs(&old, &disk(500_900, "A")));
        assert!(differs(&old, &disk(501_000, "A")));
        assert!(differs(&old, &disk(500_000, "B")));
        assert!(differs(&old, &[]));
    }

    #[test]
    fn mountinfo_with_spaces_and_optional_fields() {
        let text = "972 34 8:18 / /media/me/One\\040Touch rw,nosuid shared:923 - exfat /dev/sdb2 rw\n\
                    34 2 259:4 / / ro,relatime - ext4 /dev/nvme1n1p2 rw\n\
                    garbage\n";
        let m = parse_mountinfo(text);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].point, PathBuf::from("/media/me/One Touch"));
        assert_eq!(m[0].fs, "exfat");
        assert!(!m[0].read_only);
        assert!(m[1].read_only);
    }

    #[test]
    fn udev_names() {
        assert_eq!(unhex(r"One\x20Touch\x20w\x2fPW\x20\x20"), "One Touch w/PW");
        assert_eq!(unhex(r"plain"), "plain");
        assert_eq!(unhex(r"bad\xZZ"), r"bad\xZZ");
    }

    #[test]
    fn fraction_ignores_reserved_blocks() {
        let u = Usage { total: 100, used: 45, free: 50, reserved: 5 };
        assert!((u.fraction() - 45.0 / 95.0).abs() < 1e-6);
        let empty = Usage { total: 0, used: 0, free: 0, reserved: 0 };
        assert_eq!(empty.fraction(), 0.0);
    }

    #[test]
    fn system_partitions_are_recognised() {
        let mut p = HashMap::new();
        assert_eq!(role(&p, "swap", 1 << 33, None), Role::System("Swap"));
        assert_eq!(role(&p, "crypto_LUKS", 1 << 40, None), Role::Locked);
        assert_eq!(role(&p, "ntfs", 1 << 40, None), Role::Data);
        p.insert("ID_PART_ENTRY_TYPE".into(), "C12A7328-F81F-11D2-BA4B-00A0C93EC93B".into());
        assert_eq!(role(&p, "vfat", 1 << 28, None), Role::System("Boot (EFI)"));
    }

    #[test]
    fn the_root_mount_is_found() {
        let m = mount_of(Path::new("/")).unwrap();
        assert_eq!(m.point, PathBuf::from("/"));
    }
}
