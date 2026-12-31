//! The window together with other programs. Stand-ins that only note how they
//! were called take the place of the real ones.

mod common;
#[path = "common/win.rs"]
mod win;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Once;

use eframe::egui::{Key, Modifiers, vec2};
use platter::core::config::{Config, Icons};

use common::*;
use win::{CTRL, NONE, Win};

const ALT: Modifiers = Modifiers::ALT;

fn bin() -> PathBuf {
    home().join("no-programs")
}

/// Put the stand-ins where the window looks for programs.
fn programs() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let d = bin();
        fs::create_dir_all(&d).unwrap();
        let add = |name: &str, script: &str| {
            let p = d.join(name);
            fs::write(&p, format!("#!/bin/sh\necho \"$@\" >>'{}.called'\n{script}\n", p.display())).unwrap();
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        };
        add("pdfinfo", "for i in 1 2 3; do echo \"Page $i size: 300 x 200 pts\"; done");
        add("pdftoppm", "printf 'P6\\n2 1\\n255\\nabcdef'");
        add("libreoffice", "while [ \"$1\" != --outdir ]; do shift; done; echo made >\"$2/a.pdf\"");
        add(
            "ffprobe",
            "s='[STREAM]\ncodec_type=audio\n[/STREAM]\nduration=9\nTAG:title=A song\nTAG:artist=Somebody\nTAG:album=Some album'
             case \"$*\" in *.mp4) echo '[STREAM]\ncodec_type=video\nwidth=64\nheight=32\navg_frame_rate=25/1\n[/STREAM]' ;; esac
             echo \"$s\"",
        );
        add(
            "ffmpeg",
            "case \"$*\" in *s16le*) exec /bin/sleep 1 ;; esac
             i=0; while [ $i -lt 40 ]; do printf 'P6 2 1 255 abcdef'; i=$((i+1)); done",
        );
        add("pkexec", "exec /bin/cat >>\"$0.told\"");
        add("pacat", "exec /bin/cat >/dev/null");
        // Mounts one drive, and cannot let go of another.
        fs::create_dir_all(d.join("mounted here")).unwrap();
        add(
            "udisksctl",
            &format!(
                "case \"$*\" in
                 unlock*) read -r w; case $w in right*) echo 'Unlocked /dev/sdx3 as /dev/dm-9.'; exit ;; esac
                 echo 'Error: GDBus.Error:org.x: Operation not permitted' >&2; exit 1 ;;
                 mount*) echo 'Mounted /dev/sdx2 at {}' ;;
                 *sdz1*) echo 'Error: GDBus.Error:org.x: target is busy' >&2; exit 1 ;; esac",
                d.join("mounted here").display()
            ),
        );
        for quiet in ["xdg-open", "gtk-launch", "gio", "notify-send", "xterm"] {
            add(quiet, "exit 0");
        }
        add("xdg-mime", "echo ed.desktop");
        // The desktop remembers files unless a test says otherwise.
        add("gsettings", "case \"$*\" in *remember-recent-files) [ -e \"$0.off\" ] && echo false ;; *) exit 1 ;; esac");
        add("zenity", &format!("echo '{}'", d.join("own.png").display()));
        image::RgbImage::from_pixel(8, 8, image::Rgb([9, 9, 200])).save(d.join("own.png")).unwrap();
        // Two programs, and a set of icons, in the folder for data.
        for (id, name) in [("ed", "Editor"), ("view", "Viewer")] {
            let text = format!("[Desktop Entry]\nType=Application\nName={name}\nIcon=folder\nExec={id} %F\n");
            put(&d.join(format!("applications/{id}.desktop")), &text);
        }
        put(&d.join("applications/mimeinfo.cache"), "[MIME Cache]\ntext/plain=ed.desktop;view.desktop;\n");
        put(&d.join("mime/globs2"), "50:text/plain:*.txt\n");
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='48' height='48'><rect width='40' height='30'/></svg>";
        for theme in ["Test", "Test-Red", "Test-Blue"] {
            let t = d.join("icons").join(theme);
            let head = format!(
                "[Icon Theme]\nName={theme}\nInherits=hicolor\nDirectories=places/48,mimes/scalable\n\
                 [places/48]\nSize=48\nContext=Places\nType=Fixed\n[mimes/scalable]\nSize=48\nMinSize=8\nMaxSize=512\nType=Scalable\n"
            );
            put(&t.join("index.theme"), &head);
            for n in ["folder", "user-home", "drive-harddisk", "face-smile"] {
                put(&t.join(format!("places/48/{n}.svg")), svg);
            }
            for n in ["text-x-generic", "text-plain", "video-x-generic"] {
                put(&t.join(format!("mimes/scalable/{n}.svg")), svg);
            }
        }
    });
}

fn called(name: &str, with: &str) -> bool {
    fs::read_to_string(bin().join(format!("{name}.called"))).is_ok_and(|t| t.contains(with))
}

fn open(d: &Path) -> Win {
    programs();
    let config = Config { icons: Icons::Theme("Test".into()), ..Config::default() };
    Win::with(Some(d), config, vec2(1200.0, 800.0))
}

#[test]
fn looks_at_documents_films_and_music() {
    let t = setup();
    let d = t.path();
    for n in ["a.pdf", "b.odt", "c.mp4", "d.mp3", "e.gif"] {
        put(&d.join(n), n);
    }
    let mut w = open(d);
    w.click("a.pdf");
    w.write(" ");
    w.until("the pages", |w| w.sees_part("Page 1 of 3"));
    w.steps(20);
    w.key(NONE, Key::End);
    w.until("the last page", |w| w.sees_part("Page 3 of 3"));
    for k in [Key::PageUp, Key::Home, Key::PageDown] {
        w.key(NONE, k);
        w.steps(3);
    }
    w.key(CTRL, Key::Plus);
    w.key(CTRL, Key::Num0);
    w.key(NONE, Key::ArrowDown);
    w.until("the document as pages", |w| w.sees_part("Page 1 of 3") && called("libreoffice", "b.odt"));
    w.key(NONE, Key::ArrowDown);
    w.until("the film", |w| w.sees("Pause") || w.sees("Play"));
    // The window takes the size of the film once the first picture is there.
    w.steps(20);
    // It is short, and may be over at any moment.
    for word in ["Play", "Pause"] {
        if w.sees(word) {
            w.click(word);
        }
    }
    w.until("it to stop", |w| w.sees("Play"));
    w.click("Place in the file");
    w.steps(20);
    w.key(NONE, Key::ArrowDown);
    w.until("the music", |w| w.sees_part("Play") || w.sees("Pause"));
    w.steps(30);
    w.key(NONE, Key::ArrowDown);
    w.steps(30);
    w.key(NONE, Key::Escape);
    // The same beside the list.
    w.key(CTRL, Key::I);
    for _ in 0..5 {
        w.key(NONE, Key::ArrowUp);
        w.steps(10);
    }
    assert_eq!(names(d).len(), 5);
}

#[test]
fn looks_into_archives_texts_and_fonts() {
    use std::io::Write;
    let t = setup();
    let d = t.path();
    let mut z = zip::ZipWriter::new(fs::File::create(d.join("a.zip")).unwrap());
    let o = zip::write::SimpleFileOptions::default();
    z.add_directory("in", o).unwrap();
    for k in 0..300 {
        z.start_file(format!("in/file {k}.txt"), o).unwrap();
        z.write_all(b"x").unwrap();
    }
    z.finish().unwrap();
    fs::copy("assets/Inter-Regular.otf", d.join("b.otf")).unwrap();
    put(&d.join("c.txt"), &"a long line of a text ".repeat(20_000));
    put(&d.join("d.rs"), &"fn main() {}\n".repeat(3000));
    put(&d.join("e.docx"), "x");
    let mut w = open(d);
    w.click("a.zip");
    w.write(" ");
    w.until("what is inside", |w| w.sees_part("300 "));
    for k in [Key::PageDown, Key::End, Key::PageUp, Key::Home] {
        w.key(NONE, k);
        w.steps(2);
    }
    w.key(NONE, Key::ArrowDown);
    w.steps(60);
    w.key(NONE, Key::ArrowDown);
    for k in [Key::PageDown, Key::PageDown, Key::PageUp, Key::PageUp, Key::End, Key::PageUp, Key::Home] {
        w.steps(3);
        w.key(NONE, k);
    }
    w.key(NONE, Key::ArrowDown);
    for k in [Key::PageDown, Key::End, Key::PageUp, Key::PageUp, Key::Home] {
        w.steps(3);
        w.key(NONE, k);
    }
    w.key(CTRL, Key::Plus);
    w.key(CTRL, Key::Minus);
    // A file that changes while it is looked at.
    put(&d.join("d.rs"), "// something else\n");
    for _ in 0..40 {
        w.steps(2);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    w.key(NONE, Key::Escape);
}

#[test]
fn opens_files_and_programs() {
    let t = setup();
    let d = t.path();
    put(&d.join("one.txt"), "1");
    put(&d.join("two.txt"), "2");
    fs::create_dir(d.join("sub")).unwrap();
    let mut w = open(d);
    w.click("one.txt");
    w.key(NONE, Key::Enter);
    w.until("the file to open", |_| called("xdg-open", "one.txt"));
    // Another program, from the list of all.
    w.menu_of("two.txt", "Open with");
    w.choose("Other app…");
    w.until("the list of programs", |w| w.sees("Editor") && w.sees("Viewer"));
    w.write("vie");
    w.until("only one of them", |w| !w.sees("Editor"));
    w.click("Viewer");
    w.until("it to start", |_| called("gtk-launch", "view.desktop") && called("gtk-launch", "two.txt"));
    // In a terminal, and as root.
    w.menu_of("sub", "Open in terminal");
    let sub = d.join("sub");
    w.until("the terminal", |_| bin().join("xterm.called").exists());
    w.menu_of("sub", "Open as root");
    w.until("the question", |_| called("pkexec", sub.to_str().unwrap()));
    // That window is told how this one looks, and when that changes.
    let told = || fs::read_to_string(bin().join("pkexec.told")).unwrap_or_default();
    w.until("the look", |_| told().contains("app_size = 1\n") && told().ends_with("\n\n"));
    assert!(told().contains("look = system") && told().contains("columns = "), "{}", told());
    w.key(CTRL | ALT, Key::Plus);
    w.until("the new look", |_| told().contains("app_size = 1.1\n"));
    assert_eq!(told().matches("columns = ").count(), 1, "its own columns stay");
}

/// Also with a program of one's choice, but not a program that did not start, and
/// not if the desktop is not to remember files.
#[test]
fn opened_files_are_recent_ones() {
    use platter::core::recent;
    let t = setup();
    let d = t.path();
    for n in ["first.txt", "second.txt", "third.txt", "untold.txt"] {
        put(&d.join(n), n);
    }
    let noted = |n: &str| {
        let l = recent::list(&recent::file(), |_| {});
        (0..l.entries.len()).any(|i| l.path_of(i) == d.join(n))
    };
    let mut w = open(d);
    w.click("first.txt");
    w.key(NONE, Key::Enter);
    w.until("it to be noted", |_| noted("first.txt"));
    w.menu_of("second.txt", "Open with");
    w.choose("Other app…");
    w.click("Viewer");
    w.until("the other one to be noted", |_| noted("second.txt"));
    let off = bin().join("gsettings.off");
    put(&off, "");
    w.click("untold.txt");
    w.key(NONE, Key::Enter);
    w.until("it to open", |_| called("xdg-open", "untold.txt"));
    // What would be noted by mistake is there before what is opened next.
    std::thread::sleep(std::time::Duration::from_millis(500));
    fs::remove_file(off).unwrap();
    w.click("third.txt");
    w.key(NONE, Key::Enter);
    w.until("the last one", |_| noted("third.txt"));
    assert!(!noted("untold.txt"));
    w.click("Recent");
    w.until("the list", |w| ["first.txt", "second.txt", "third.txt"].iter().all(|n| w.sees(n)));
    assert!(!w.sees("untold.txt"));
}

#[test]
fn chooses_the_usual_program_and_icons() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "1");
    fs::create_dir(d.join("sub")).unwrap();
    let mut w = open(d);
    w.click("a.txt");
    w.key(ALT, Key::Enter);
    w.until("the window", |w| w.sees("Done"));
    w.click_top("Open with");
    w.until("the programs", |w| w.sees("Editor") && w.sees("Viewer"));
    w.click_top("Viewer");
    w.until("the choice", |_| called("gio", "mime text/plain view.desktop"));
    w.click("Another app…");
    w.until("all programs", |w| w.sees("Editor"));
    w.click_top("Editor");
    w.until("the choice", |_| called("gio", "mime text/plain ed.desktop"));
    w.click("Done");
    // A folder in another colour, with an icon and with a picture.
    w.click("sub");
    w.key(ALT, Key::Enter);
    w.until("the window", |w| w.sees("Done"));
    w.click_top("Icon");
    w.until("the colours", |w| w.sees("Red") && w.sees("Blue"));
    w.click("Red");
    w.until("the colour", |_| called("gio", "custom-icon") && called("gio", "Test-Red"));
    w.write("smile");
    w.steps(5);
    if w.sees("face-smile") {
        w.click("face-smile");
        w.until("the icon", |_| called("gio", "face-smile"));
    }
    w.click("Choose a picture…");
    w.until("the picture", |_| called("gio", "own.png"));
    w.click("Done");
}

#[test]
fn an_action_from_the_beginning_to_the_end() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "1");
    let mut w = open(d);
    w.menu_of("a.txt", "Add to this menu…");
    w.until("the programs", |w| w.sees("Editor"));
    w.click_top("Editor");
    w.click("Save");
    w.until("it in the menu", |w| !w.sees("Save"));
    // The menu shows it once the folder with the actions has been read again.
    for _ in 0..100 {
        w.key(NONE, Key::Menu);
        if w.entry("Open in Editor").is_some() {
            break;
        }
        w.key(NONE, Key::Escape);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    w.choose("Open in Editor");
    w.until("it to start", |_| called("gtk-launch", "ed.desktop"));
    // A command, with the name put into it by the buttons.
    w.menu_of("a.txt", "Add to this menu…");
    w.click("Run a command");
    w.steps(3);
    w.click("Selected files");
    w.steps(3);
    w.click("All my actions…");
    w.until("the list", |w| w.sees("Right-click actions") && w.sees("Change Open in Editor"));
    w.click("Change Open in Editor");
    w.until("the editor", |w| w.sees("Change this action"));
    w.click("Cancel");
    w.steps(3);
    w.menu_of("a.txt", "Add to this menu…");
    w.click("All my actions…");
    w.click("Remove Open in Editor");
    w.until("it to go", |w| !w.sees("Remove Open in Editor"));
    w.click_part("made for Nemo");
    w.steps(5);
    w.click("Close");
}

/// An entry that takes a while to decide whether it fits does not push away
/// what is under the pointer: it comes at the end.
#[test]
fn a_slow_entry_comes_at_the_end() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "1");
    let to = platter::core::places::data_dir().join("nemo/actions");
    let slow = put(&d.join(".slow.sh"), "#!/bin/sh\nexec /bin/sleep 0.6\n");
    fs::set_permissions(&slow, fs::Permissions::from_mode(0o755)).unwrap();
    put(
        &to.join("slow.nemo_action"),
        &format!(
            "[Nemo Action]\nName=Slow one\nExec=xterm\nSelection=Any\nExtensions=any;\nConditions=exec {};\n",
            slow.display()
        ),
    );
    let mut w = open(d);
    w.until("the list", |w| w.sees("a.txt"));
    let mut last = None;
    for _ in 0..100 {
        w.key(NONE, Key::Escape);
        w.click("a.txt");
        w.key(NONE, Key::Menu);
        w.steps(3);
        last = w.entry("Properties");
        // The folder with the actions is read by a thread, too.
        for _ in 0..70 {
            if w.entry("Slow one").is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
            w.steps(1);
        }
        if w.entry("Slow one").is_some() {
            break;
        }
    }
    let (slow, last) = (w.entry("Slow one").unwrap(), last.unwrap());
    assert_eq!(w.entry("Properties").unwrap(), last);
    assert!(slow.y > last.y);
    fs::remove_dir_all(to).unwrap();
}

#[test]
fn drives_are_mounted_and_let_go() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "1");
    let mut w = open(d);
    w.click("Overview");
    w.until("the drives", |w| w.sees_part("Inside SSD") && w.sees_part("Stick"));
    w.steps(5);
    w.click("Eject Outside disk");
    w.until("why not", |w| w.sees_part("target is busy"));
    w.click("Eject Stick");
    w.until("it to be ready", |w| w.sees_part("Stick can be unplugged now"));
    assert!(called("udisksctl", "unmount -b /dev/sdy1") && called("udisksctl", "power-off -b /dev/sdy"));
    // One that is not mounted yet is mounted, then shown.
    w.click_part("Asleep");
    w.steps(5);
    if !called("udisksctl", "mount -b /dev/sdx2") {
        w.key(NONE, Key::Enter);
    }
    w.until("its folder", |w| called("udisksctl", "mount -b /dev/sdx2") && w.sees("mounted here"));
    // A drive opens like a folder, and is left before it is unmounted.
    w.click_part("Work, ");
    w.until("the drive", |w| w.sees("New folder  (Ctrl+Shift+N)"));
    w.steps(5);
    w.click("Eject Outside SSD");
    w.until("the overview", |w| w.sees_part("Outside SSD can be unplugged now"));
}

#[test]
fn an_encrypted_drive_asks_for_its_password() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "1");
    let mut w = open(d);
    w.click("Overview");
    w.until("the drives", |w| w.sees("Open Safe"));
    w.click("Open Safe");
    w.until("the question", |w| w.sees("Unlock “Safe”"));
    // Nothing to try yet.
    w.key(NONE, Key::Enter);
    w.steps(3);
    w.write("wrong");
    w.key(NONE, Key::Enter);
    w.until("a refusal", |w| w.sees("This password does not fit."));
    w.key(CTRL, Key::A);
    w.write("right");
    w.key(NONE, Key::Enter);
    w.until("its folder", |w| w.sees("mounted here") && !w.sees("Unlock “Safe”"));
    assert!(called("udisksctl", "mount -b /dev/dm-9"));
}

/// The window to choose it is another program, which gives back a picture here.
#[test]
fn an_encrypted_drive_can_have_a_key_file() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "1");
    let mut w = open(d);
    w.click("Overview");
    w.until("the drives", |w| w.sees("Open Safe"));
    w.click("Open Safe");
    w.until("the question", |w| w.sees("Unlock “Safe”"));
    w.click("Use a key file…");
    w.until("a refusal", |w| w.sees("This key file does not fit."));
    assert!(called("zenity", "--title=Choose the key file"));
    // The password is still there to be tried.
    while !w.writing() {
        w.key(NONE, Key::Tab);
    }
    w.write("right");
    w.key(NONE, Key::Enter);
    w.until("its folder", |w| w.sees("mounted here") && !w.sees("Unlock “Safe”"));
}

#[test]
fn bookmarks_have_names() {
    let t = setup();
    let d = t.path();
    fs::create_dir(d.join("kept")).unwrap();
    let mut w = open(d);
    w.menu_of("kept", "Bookmark this folder");
    w.steps(5);
    w.menu_of("kept", "Change the name…");
    w.until("the window", |w| w.sees("Name of the bookmark"));
    w.key(CTRL, Key::A);
    w.write("My place");
    w.key(NONE, Key::Enter);
    w.until("the new name", |w| w.sees("My place"));
    w.click("My place");
    w.steps(5);
    w.menu_of("My place", "Remove bookmark");
    w.until("it to go", |w| !w.sees("My place"));
    assert!(d.join("kept").is_dir());
}

#[test]
fn every_setting() {
    let t = setup();
    let d = t.path();
    put(&d.join("a.txt"), "1");
    put(&d.join("b.mp4"), "1");
    fs::create_dir(d.join("sub")).unwrap();
    let mut w = open(d);
    w.key(CTRL, Key::Comma);
    w.until("the settings", |w| w.sees("Settings"));
    let ticks = [
        "Show hidden files",
        "Show folder sizes",
        "Show the preview pane",
        "Open the same folders next time",
        "App icon in the colours of the desktop",
        "Say what a file is when I point at it",
        "Folders in this colour",
        "Title bar in the toolbar",
        "Title bar in the toolbar, with round corners",
        "Seconds",
        "Day of the week",
    ];
    for part in ["Appearance", "Files", "More"] {
        w.click_top(part);
        w.steps(4);
        for n in ["Dark", "Light", "Same as desktop", "Platter's own", "From the theme", "Your own"] {
            if w.sees(n) {
                w.click_top(n);
                w.steps(3);
            }
        }
        // Each twice: there and back.
        for n in ticks.iter().flat_map(|n| [n, n]) {
            if w.sees(n) {
                w.click_top(n);
                w.steps(3);
            }
        }
    }
    w.click("Done");
    // The size of the whole app.
    for k in [Key::Plus, Key::Plus, Key::Minus, Key::Num0] {
        w.key(CTRL | Modifiers::SHIFT, k);
        w.steps(3);
    }
    // All views, with the icons of the theme and of our own.
    for k in [Key::Num1, Key::Num2, Key::Num3] {
        w.key(CTRL, k);
        w.steps(10);
    }
    assert!(w.sees("a.txt"));
}
