//! The window with drives and files that are made up, for the pictures in the
//! documentation: nothing of the computer it runs on can be seen in them.
//! Only for the sandbox of `scripts/screenshots.sh`.

use std::fs;
use std::path::{Path, PathBuf};

use platter::core::drives::{self, Bus, Disk, Role, Usage, Volume};
use platter::core::places;

const GB: u64 = 1_000_000_000;

/// Hills under an evening or a morning sky.
fn picture(to: &Path, seed: u32) {
    let (w, h) = (1200u32, 800u32);
    let s = seed as f32;
    let tone = |k: f32| 0.5 + 0.5 * (s * 1.7 + k).sin();
    let sky = [[0.95 - 0.3 * tone(0.0), 0.62, 0.45 + 0.4 * tone(1.0)], [0.25 + 0.3 * tone(2.0), 0.45, 0.75]];
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
        let mut c = [0, 1, 2].map(|k| sky[1][k] + (sky[0][k] - sky[1][k]) * (v * 1.6).min(1.0));
        let (dx, dy) = (u - 0.2 - 0.6 * tone(3.0), (v - 0.38) * h as f32 / w as f32);
        if dx.hypot(dy) < 0.055 {
            c = [1.0, 0.95, 0.82];
        }
        for layer in 0..4 {
            let l = layer as f32;
            let ridge = 0.5
                + 0.12 * l
                + 0.07 * (u * (5.0 + 2.0 * l) + s * 1.3 + l).sin()
                + 0.03 * (u * (13.0 + 3.0 * l) + s * 2.1).sin();
            if v > ridge {
                let d = 0.62 - 0.15 * l;
                c = [d * (0.45 + 0.3 * tone(4.0)), d * 0.75, d * (0.7 + 0.2 * tone(5.0))];
            }
        }
        image::Rgb(c.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8))
    });
    img.save(to).unwrap();
}

fn sized(p: PathBuf, bytes: u64, days_ago: u64) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    let f = fs::OpenOptions::new().create(true).append(true).open(&p).unwrap();
    if f.metadata().unwrap().len() < bytes {
        f.set_len(bytes).unwrap();
    }
    f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(days_ago * 86_400 + days_ago * 977))
        .unwrap();
}

fn files(home: &Path) {
    for (k, name) in
        ["Lake at dawn", "Hills", "Evening", "Valley", "Ridge", "First snow", "Coast", "Late summer"].iter().enumerate()
    {
        let p = home.join(format!("Pictures/{name}.jpg"));
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        picture(&p, k as u32 + 2);
        sized(p, 0, k as u64 * 3);
    }
    let docs = home.join("Documents");
    for d in ["Invoices", "Letters", "Recipes", "Travel"] {
        fs::create_dir_all(docs.join(d)).unwrap();
        sized(docs.join(d).join("notes.txt"), 900, 9);
    }
    let text = "# Garden plan\n\nWhat to plant in spring, and where.\n\n- Tomatoes by the south wall\n- Beans behind the shed\n- Herbs close to the kitchen door\n\n## Before March\n\n1. Turn the compost\n2. Mend the fence\n3. Order seeds\n";
    fs::write(docs.join("Garden plan.md"), text).unwrap();
    for (name, size, ago) in [
        ("Garden plan.md", 0, 0),
        ("Budget.ods", 48_200, 1),
        ("Contract.pdf", 312_000, 4),
        ("Backup of letters.zip", 18_400_000, 8),
        ("Presentation.odp", 5_120_000, 12),
        ("House.svg", 23_000, 30),
        ("script.py", 1_900, 41),
        ("Holiday film.mp4", 734_000_000, 60),
    ] {
        sized(docs.join(name), size, ago);
    }
    for (name, size) in [("linux.iso", 2_900_000_000u64), ("song.flac", 31_000_000), ("manual.pdf", 4_100_000)] {
        sized(home.join("Downloads").join(name), size, 2);
    }
    for d in ["Desktop", "Music", "Videos", "Projects", "Templates"] {
        fs::create_dir_all(home.join(d)).unwrap();
    }
    // For the picture of what is using the space: really this large.
    let used = [("photos/2024", 9), ("photos/2025", 14), ("photos/2026", 6), ("music", 11), ("films", 24), ("work", 8)];
    for (d, mb) in used {
        for k in 0..4u8 {
            let p =
                home.join("Projects").join(d).join(format!("part {k}.{}", ["jpg", "mp4", "zip", "txt"][k as usize]));
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, vec![k + 1; mb * 65_536 * (k as usize + 1)]).unwrap();
        }
    }
}

fn disks(media: &Path) -> Vec<Disk> {
    let volume = |dev: &str, name: &str, at: Option<PathBuf>, size: u64, used: u64, role| {
        if let Some(m) = &at {
            fs::create_dir_all(m).unwrap();
        }
        let usage = at.is_some().then_some(Usage { total: size, used, free: size - used, reserved: 0 });
        Volume { dev: dev.into(), name: name.into(), fs: "ext4".into(), size, mount: at, usage, role, read_only: false }
    };
    let disk = |id: &str, model: &str, bus, rotational, removable, volumes: Vec<Volume>| {
        let size = volumes.iter().map(|v| v.size).sum();
        Disk { id: id.into(), model: model.into(), bus, rotational, removable, size, volumes }
    };
    let at = |n: &str| Some(media.join(n));
    vec![
        disk(
            "nvme0n1",
            "SSD 1 TB",
            Bus::Nvme,
            false,
            false,
            vec![
                volume("/dev/nvme0n1p1", "EFI", None, GB / 2, 0, Role::System("Starts the computer")),
                volume("/dev/nvme0n1p2", "System", Some("/".into()), 220 * GB, 96 * GB, Role::Data),
                volume("/dev/nvme0n1p3", "Work", at("Work"), 779 * GB, 421 * GB, Role::Data),
            ],
        ),
        disk(
            "sda",
            "Hard disk 4 TB",
            Bus::Sata,
            true,
            false,
            vec![volume("/dev/sda1", "Archive", at("Archive"), 4000 * GB, 3510 * GB, Role::Data)],
        ),
        disk(
            "sdb",
            "Portable SSD",
            Bus::Usb,
            false,
            false,
            vec![volume("/dev/sdb1", "Photos", at("Photos"), 2000 * GB, 1930 * GB, Role::Data)],
        ),
        disk(
            "sdc",
            "USB stick",
            Bus::Usb,
            false,
            true,
            vec![volume("/dev/sdc1", "STICK", at("STICK"), 64 * GB, 12 * GB, Role::Data)],
        ),
    ]
}

fn main() -> eframe::Result {
    assert!(std::env::var_os("PLATTER_SANDBOX").is_some(), "only for the sandbox of scripts/screenshots.sh");
    let home = places::home();
    files(&home);
    drives::pretend(disks(Path::new("/media")));
    let place =
        std::env::args_os().nth(1).map_or(platter::args::Place::Drives, |p| platter::args::Place::Path(home.join(p)));
    platter::open(place, None, false, None, std::time::Instant::now())
}
