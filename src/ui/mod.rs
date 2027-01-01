//! The window. Listing, measuring, copying, previews and drives are all handled
//! by threads that answer with a message, so a slow drive does not freeze it.

mod changes;
mod chooser;
mod chrome;
pub mod clipboard;
mod connect;
mod dialogs;
pub mod dragout;
mod files;
pub mod frame;
mod icons;
mod jobs;
mod keys;
mod loading;
mod menus;
mod messages;
mod overview;
mod preview;
mod props;
mod quick;
mod run;
mod settings;
mod sidebar;
mod space;
mod sysicons;
mod tab;
pub mod theme;
mod unlock;
pub mod wayland;

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use eframe::egui::{self, Key, Modifiers};

use crate::core::actions::{self, Custom};
use crate::core::apps::{self, App as Program};
use crate::core::archive::pack::Making;
use crate::core::bookmarks::{self, Bookmark};
use crate::core::config::{APP_SIZES, Config, Icons, Look, View};
use crate::core::desktop::{self, Desktop, Palette};
use crate::core::drives::{self, Disk, Snapshot, Volume};
use crate::core::identity::{Identity, Seen};
use crate::core::jobs::{Event, Jobs};
use crate::core::kinds::Class;
use crate::core::listing::{self, Listing, SortKey};
use crate::core::looks;
use crate::core::newfile::NewFile;
use crate::core::ops::{self, Conflict, Failure, Op, Undo};
use crate::core::places::{self, Place};
use crate::core::servers::{self, Login, Trouble};
use crate::core::sync::{lock, spawn, within};
use crate::core::views::{self, FolderView, Views};
use crate::core::{
    appicon, custom_icon, fmt, icontheme, perms, recent, scan, search, single, themes, thumbs, trash, unfinished, watch,
};
use chooser::Purpose;
use dialogs::Dialog;
use menus::Menu;
use preview::Preview;
use sidebar::{Placed, Section};
use sysicons::SysIcons;
pub use tab::{Loc, Tab};
use theme::Theme;

/// Something the user asked for. Views collect these while painting and they
/// are carried out afterwards.
pub enum Action {
    Go(Loc),
    GoSelect(PathBuf),
    NewTab(Loc),
    CloseTab(usize),
    SwitchTab(usize),
    Back,
    Forward,
    Up,
    Reload,
    OpenSelection,
    OpenPath(PathBuf),
    OpenWith(Program, Vec<PathBuf>),
    Terminal(PathBuf),
    Mount {
        dev: String,
        open: bool,
    },
    /// Ask for the password of an encrypted one. Its name is for the question.
    Unlock {
        dev: String,
        name: String,
    },
    Unmount(String),
    Eject(Disk),
    Rescan,
    Copy,
    Cut,
    Paste,
    PastePaths(Vec<PathBuf>),
    Drop {
        items: Vec<PathBuf>,
        to: PathBuf,
    },
    Transfer {
        items: Vec<PathBuf>,
        to: PathBuf,
        moving: bool,
    },
    /// Copies next to the originals.
    Duplicate(Vec<PathBuf>),
    /// Links in this folder that point to the items.
    Link {
        items: Vec<PathBuf>,
        to: PathBuf,
    },
    Extract {
        items: Vec<PathBuf>,
        to: PathBuf,
        own_folder: bool,
    },
    /// Only what has these names in the archive. Without a folder it is asked for.
    TakeOut {
        archive: PathBuf,
        names: Vec<String>,
        to: Option<PathBuf>,
    },
    AskCompress(Vec<PathBuf>),
    Compress(Box<Making>),
    /// Choose a folder first.
    AskWhere(Purpose, Vec<PathBuf>),
    /// Do the rest of a job again.
    TryAgain(u64),
    ShowJobs,
    Trash(Vec<PathBuf>),
    AskDelete(Vec<PathBuf>),
    /// Exactly what was asked about.
    Delete(Deleting),
    Restore(Vec<PathBuf>),
    AskEmptyTrash,
    StartRename,
    /// `false`: ask first if the ending of the name changes. Folders have none.
    FinishRename(PathBuf, String, bool),
    NewFolder,
    NewFile(Box<NewFile>),
    OpenTemplates,
    Undo,
    SelectAll,
    CopyText(String),
    Pin(PathBuf),
    /// Bookmark a folder, or remove the bookmark it has.
    Bookmark(PathBuf),
    Place {
        section: Section,
        at: usize,
        what: Placed,
    },
    Unplace(Section, String),
    LabelBookmark(String, String),
    SetLabel(String, String),
    OpenUri(String),
    /// Ask for a server, and begin at once if there is an address already.
    Connect(Login),
    Sort(SortKey),
    View(View),
    /// Show all folders like this one that have no view of their own.
    MakeViewUsual,
    /// Show this folder like the others again.
    UseUsualView,
    /// Remember how each folder is shown, or show all in the same way.
    FolderViews(bool),
    ForgetViews,
    Look(Look),
    Icons(Icons),
    /// The icon of the app itself follows the desktop, or no longer does.
    AppIcon,
    Dates(crate::core::dates::Dates),
    /// One step smaller or larger; 0 for the usual size.
    Zoom(i8),
    OpenInPlace(PathBuf, bool),
    /// Two sides, or one again.
    Split,
    PasteInto {
        items: Vec<PathBuf>,
        to: PathBuf,
        moving: bool,
    },
    Send {
        items: Vec<PathBuf>,
        to: PathBuf,
        moving: bool,
    },
    RenameMany(Vec<(PathBuf, String)>),
    AsRoot(PathBuf),
    SearchBelow,
    OtherApp(Vec<PathBuf>),
    Custom(Box<Custom>, Vec<actions::Item>, PathBuf),
    EditAction(Box<Custom>),
    /// Make one, for the empty space of a folder or for files and folders.
    NewAction {
        space: bool,
    },
    SaveAction(Box<Custom>),
    RemoveAction(PathBuf),
    ManageActions,
    NemoActions(bool),
    NewWindow,
    FullScreen,
    ToggleHidden,
    TogglePreview,
    ToggleSizes,
    QuickLook,
    ToggleSide,
    Properties(Vec<PathBuf>),
    Settings,
    Shortcuts,
    /// One step smaller or larger for the whole app; 0 for the usual size.
    AppSize(i8),
    OwnFrame(bool),
    SetMode(PathBuf, u32),
    SetGroup(PathBuf, u32),
    /// Give this very item to another user.
    SetOwner(PathBuf, Identity, u32),
    /// Give everything inside a folder the rights of the folder.
    Spread(PathBuf),
    /// Open every file of this type with that app.
    DefaultApp(String, Program),
    /// A picture, the name of an icon, or the usual one again.
    SetIcon(PathBuf, Option<String>),
}

enum Msg {
    Listing {
        tab: u64,
        generation: u64,
        listing: Listing,
    },
    Column(PathBuf, Listing),
    Changed(PathBuf),
    Drives,
    Desktop(Desktop),
    /// The window this one was opened from looks like this now.
    Looks(String),
    Icon(sysicons::Drawn),
    IconThemes(Vec<String>),
    Programs(Vec<Program>),
    /// Which bookmarks and which pinned folders are there right now.
    Kept {
        id: u64,
        bookmarks: Vec<(Bookmark, bool)>,
        missing: HashSet<PathBuf>,
    },
    Actions(Vec<Custom>),
    MenuAsked(u64, Vec<Custom>),
    Failed(String),
    Connected(u64, Result<PathBuf, Trouble>),
    Unlocked(u64, String, Result<PathBuf, drives::NotOpened>),
    /// The key file that was chosen for this drive.
    KeyFile(String, Result<Option<PathBuf>, String>),
    /// A rename that was cut short the last time has been put right.
    NamesBack(unfinished::Tidied),
    /// The settings, or these views of folders, could not be written.
    Unsaved(String, views::Changes),
    Found {
        tab: u64,
        generation: u64,
        batch: search::Batch,
    },
    SearchDone {
        tab: u64,
        generation: u64,
    },
    Scanned {
        root: PathBuf,
        id: u64,
        result: Result<scan::Dir, String>,
    },
    Sizes {
        parent: PathBuf,
        sizes: HashMap<Box<OsStr>, u64>,
    },
    Thumb(thumbs::Thumb),
    Preview {
        path: PathBuf,
        mtime: i64,
        loaded: preview::Loaded,
    },
    Mounted {
        dev: String,
        open: bool,
        result: Result<PathBuf, String>,
    },
    Released {
        dev: String,
        said: Result<String, String>,
    },
    /// Something to tell.
    Say(String),
    /// Copied in another program and looked up: these can be pasted.
    Pasted {
        items: Vec<PathBuf>,
        to: PathBuf,
        cut: bool,
    },
    Job(Event),
    Did(Did),
    /// The folder of this tab does not exist any more.
    Gone(u64, PathBuf),
    /// The folders in a folder, for choosing one.
    Folders(u64, PathBuf, Result<Vec<String>, String>),
    Apps(String, Vec<Program>),
    NewFiles(Vec<NewFile>),
    /// How many folders and files are in a folder that last changed then.
    Counted(PathBuf, i64, (u64, u64)),
    /// The files and folders in a folder that have an icon of their own.
    Marks(PathBuf, HashMap<OsString, String>),
    Props(u64, props::Found),
    LinkTo(PathBuf, Option<String>),
    Look(u64, quick::Sight),
    /// Another app opens files of some type now.
    AppsChanged,
}

/// Something small that a thread has done, as any drive can be slow.
enum Did {
    Renamed(Result<Undo, String>),
    RenamedMany {
        to: Vec<PathBuf>,
        result: Result<Undo, String>,
    },
    Made {
        dir: PathBuf,
        result: Result<(PathBuf, Undo), String>,
    },
    Rights(Result<Undo, String>),
    Group(Result<(), String>),
    Owner(Result<bool, String>),
    /// What there is to delete, to ask about it. And what cannot be looked at.
    ToDelete {
        what: Deleting,
        errors: Vec<Failure>,
    },
}

/// What is to be deleted for good.
#[derive(Default)]
pub struct Deleting {
    items: Vec<Seen>,
    /// It is all that is in the Trash, at home and on these drives.
    trash_of: Option<Vec<PathBuf>>,
}

#[derive(Clone)]
struct Sender {
    tx: mpsc::Sender<Msg>,
    ctx: egui::Context,
}
impl Sender {
    fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
        self.ctx.request_repaint();
    }
}

enum Thumb {
    Pending,
    Nothing(i64),
    Ready { tex: egui::TextureHandle, size: egui::Vec2, mtime: i64, used: u64 },
}

/// A folder being measured.
pub struct Scan {
    pub id: u64,
    pub progress: Arc<scan::Progress>,
    pub started: Instant,
    pub took: Option<Duration>,
    /// Space in use on the drive, when all of it is being scanned.
    pub expected: Option<u64>,
    pub result: Option<Arc<scan::Dir>>,
    pub error: Option<String>,
}

struct Toast {
    text: String,
    undo: bool,
    error: bool,
    until: Instant,
}

struct Clip {
    items: Vec<PathBuf>,
    cut: bool,
    /// What was put on the system clipboard, to notice when it changes.
    text: String,
    /// The job that moves it.
    job: Option<u64>,
}

/// Files being dragged.
struct Dragged {
    items: Vec<PathBuf>,
    /// The folders among them, which can be bookmarked.
    folders: Vec<PathBuf>,
}

/// A line of the sidebar or a part of the path being dragged. Letting go of it
/// never moves the folder itself.
struct DragPlace {
    name: String,
    uri: String,
    path: Option<PathBuf>,
    from: Option<Section>,
}

/// Something looked up by a thread the first time it is needed.
enum Lookup<T> {
    Not,
    Asked,
    Done(T),
}

#[derive(Default)]
struct Column {
    listing: Arc<Listing>,
    rows: Arc<Vec<u32>>,
    /// Its folders by name, for the tree. `None` until it has been read.
    folders: Option<Arc<Vec<u32>>>,
}

/// What the app is started with.
pub struct Start {
    pub config: Config,
    /// How single folders are shown.
    pub views: Views,
    /// What was wrong with the settings, to be said once the window is open.
    pub bad: Option<String>,
    pub place: crate::args::Place,
    pub look: Option<Look>,
    /// Another window tells how to look.
    pub follow: Option<Follow>,
    pub born: Instant,
    /// What is needed on Wayland, made before the window.
    pub way: Option<Arc<wayland::Link>>,
}

/// How to look like the window this one was opened from: `core/looks.rs`.
pub struct Follow {
    /// The desktop as that one sees it, if it has said so in time.
    pub desktop: Option<Desktop>,
    pub later: mpsc::Receiver<String>,
}

/// All that the window knows.
pub struct App {
    t: &'static Theme,
    desktop: Desktop,
    /// The theme made from the desktop's colours.
    system: Option<(Palette, &'static Theme)>,
    /// Asked for on the command line; not a setting.
    look: Option<Look>,
    /// Another window tells how to look.
    told: bool,
    /// Windows as root, which are told how this one looks, and what they were
    /// told last.
    followers: Vec<mpsc::Sender<String>>,
    followed: String,
    is_root: bool,
    /// How the recent files are sorted. Not with the folders: the last one comes first,
    /// whatever was chosen there.
    recent_order: (SortKey, bool),
    sys: SysIcons,
    was_focused: bool,
    cfg: Config,
    saved: (Config, Instant),
    views: Views,
    tabs: Vec<Tab>,
    active: usize,
    next_id: u64,
    drives: drives::Watcher,
    watcher: Arc<watch::Watcher>,
    thumb_maker: thumbs::Maker,
    thumbs: HashMap<PathBuf, Thumb>,
    out: Sender,
    rx: mpsc::Receiver<Msg>,
    actions: Vec<Action>,
    places: Vec<Place>,
    clip: Option<Clip>,
    /// The clipboard of the desktop.
    files: clipboard::Clipboard,
    /// When Ctrl+V came last.
    pasted: Option<Instant>,
    silent: keys::Silent,
    undo: Vec<Undo>,
    jobs: Jobs,
    /// The list of jobs was opened, or hidden, by hand.
    jobs_open: bool,
    jobs_hidden: bool,
    /// Where the button for them is.
    jobs_at: egui::Rect,
    /// What this window shows, for a second one that is about to open.
    shown: single::Shown,
    jobs_detailed: HashSet<u64>,
    asking: Option<jobs::Asking>,
    toast: Option<Toast>,
    dialog: Option<Dialog>,
    /// Come up when the open one is closed.
    waiting: VecDeque<Dialog>,
    scans: HashMap<PathBuf, Scan>,
    columns: HashMap<PathBuf, Column>,
    tree: sidebar::Tree,
    sizes: HashMap<PathBuf, Option<HashMap<Box<OsStr>, u64>>>,
    /// The ones still being added up.
    sizing: HashMap<PathBuf, Arc<scan::Progress>>,
    /// A selected item pressed with Ctrl: either a click to deselect it or the
    /// start of a drag that copies.
    ctrl_down_on: Option<u32>,
    previews: HashMap<PathBuf, Preview>,
    previewer: preview::Loader,
    /// The selected file, and since when.
    resting: Option<(PathBuf, Instant)>,
    /// A press on something that was not selected before.
    pressed_new: bool,
    /// The menu key was pressed: the next row that is drawn opens its menu.
    menu_key: bool,
    /// Where the menu that the key has opened belongs.
    menu_at: Option<(egui::Id, egui::Pos2)>,
    /// The first entry of that menu gets the focus, for the arrow keys.
    menu_focus: bool,
    band_start: Option<egui::Pos2>,
    band: Option<files::Band>,
    bookmarks: Vec<(Bookmark, bool)>,
    missing: HashSet<PathBuf>,
    kept_id: u64,
    custom: Vec<Custom>,
    menu: Menu,
    new_files: Option<Vec<NewFile>>,
    all_programs: Lookup<Arc<Vec<Program>>>,
    icon_themes: Lookup<Vec<String>>,
    /// Tabs shown side by side, left and right, and where they are.
    panes: Option<[u64; 2]>,
    pane_rects: [egui::Rect; 2],
    quick: Option<Box<quick::Quick>>,
    path_edit: Option<(String, bool)>,
    /// Programs that open a kind of file. `None` while they are looked up.
    programs: HashMap<String, Option<Vec<Program>>>,
    busy: HashSet<String>,
    /// Items per line in the icon view, for the up and down keys.
    per_line: usize,
    page_rows: usize,
    focus_search: bool,
    /// Measure again once the running job is done.
    remeasure: bool,
    quitting: bool,
    /// Close the window when the last job is done.
    quit_after: bool,
    title: String,
    frame: u64,
    born: Instant,
    /// The size it has just been given, and since when.
    resized: Option<((f32, f32), Instant)>,
    /// It has been maximised since it was opened.
    was_maximised: bool,
    edge: frame::Frame,
    /// The room around the window it was made with, in pixels before zooming.
    rim: f32,
    counts: HashMap<PathBuf, (i64, Option<(u64, u64)>)>,
    /// Where links lead to, as far as somebody wanted to know.
    links: HashMap<PathBuf, Option<String>>,
    marked: HashMap<PathBuf, HashMap<OsString, String>>,
    /// Too narrow for a sidebar next to the files. It can be shown for a
    /// moment, until something in it has been chosen.
    narrow: bool,
    side_peek: bool,
    /// How far the wheel has turned towards the next size of the app.
    turned: f32,
    told_unsaved: bool,
    /// Colours of the icon that this window has. `None`: the usual ones.
    own_icon: Option<String>,
    /// Files on their way into another program.
    out_drag: dragout::Source,
    /// What the window library cannot do, if this is Wayland.
    way: Option<Arc<wayland::Link>>,
    /// Dropped into the window there.
    brought: Vec<PathBuf>,
}

/// Do something in the background. If the system cannot start another thread,
/// it is not done; that has been written to the log by then.
fn thread(name: &str, f: impl FnOnce() + Send + 'static) {
    let _ = spawn(name, f);
}

impl App {
    /// Called once the window is there, before its first frame.
    pub fn new(cc: &eframe::CreationContext<'_>, start: Start) -> Self {
        let Start { config: cfg, views, bad, place, look, follow, born, way } = start;
        let trash = place == crate::args::Place::Trash;
        let (start, server) = match place {
            crate::args::Place::Path(p) => (Some(p), None),
            crate::args::Place::Server(l) => (None, Some(l)),
            _ => (None, None),
        };
        let ctx = cc.egui_ctx.clone();
        theme::install_fonts(&ctx);
        let (tx, rx) = mpsc::channel();
        let out = Sender { tx, ctx: ctx.clone() };

        let (desk_tx, desk_rx) = mpsc::channel();
        let o = out.clone();
        thread("clean", move || {
            let t = unfinished::tidy();
            if !(t.renamed.is_empty() && t.renamed_else.is_empty() && t.kept.is_empty()) {
                o.send(Msg::NamesBack(t));
            }
            trash::sweep();
        });
        // One that is told does not ask by itself: root has another desktop.
        let told = follow.is_some();
        let known = follow.and_then(|f| {
            let o = out.clone();
            thread("follow", move || f.later.iter().for_each(|l| o.send(Msg::Looks(l))));
            f.desktop
        });
        let ask = known.is_none();
        thread("theme", move || {
            if ask {
                let _ = desk_tx.send(desktop::read());
            }
        });
        let o = out.clone();
        let drives = drives::Watcher::start(move || o.send(Msg::Drives));
        let o = out.clone();
        let watcher = Arc::new(watch::Watcher::start(move |p| o.send(Msg::Changed(p))));
        let o = out.clone();
        let thumb_maker = thumbs::Maker::start(move |t| o.send(Msg::Thumb(t)));
        let sys = SysIcons::start(&out);
        let previewer = preview::Loader::start(&out);
        let o = Mutex::new(out.clone());
        let jobs = Jobs::new(move |e| lock(&o).send(Msg::Job(e)));
        let desktop = known.unwrap_or_else(|| {
            desk_rx.recv_timeout(Duration::from_millis(120)).unwrap_or(Desktop { dark: true, ..Default::default() })
        });

        if let Some(w) = &way {
            w.window(cc);
        }
        let edge = frame::Frame::new(cc, cfg.maximised);
        let mut app = Self {
            t: &theme::LIGHT,
            desktop,
            system: None,
            look,
            told,
            followers: Vec::new(),
            followed: String::new(),
            is_root: rustix::process::geteuid().is_root(),
            recent_order: (SortKey::Accessed, true),
            sys,
            was_focused: true,
            saved: (cfg.clone(), Instant::now()),
            views,
            cfg,
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            drives,
            watcher,
            thumb_maker,
            thumbs: HashMap::new(),
            out,
            rx,
            actions: Vec::new(),
            places: places::places(),
            clip: None,
            pasted: None,
            silent: keys::Silent::default(),
            undo: Vec::new(),
            jobs,
            jobs_open: false,
            jobs_hidden: false,
            jobs_at: egui::Rect::NOTHING,
            shown: Default::default(),
            jobs_detailed: HashSet::new(),
            asking: None,
            toast: None,
            dialog: None,
            waiting: VecDeque::new(),
            scans: HashMap::new(),
            columns: HashMap::new(),
            tree: Default::default(),
            sizes: HashMap::new(),
            sizing: HashMap::new(),
            ctrl_down_on: None,
            previews: HashMap::new(),
            previewer,
            resting: None,
            pressed_new: false,
            menu_key: false,
            menu_at: None,
            menu_focus: false,
            band_start: None,
            band: None,
            bookmarks: bookmarks::load(&bookmarks::file()).into_iter().map(|b| (b, true)).collect(),
            missing: HashSet::new(),
            kept_id: 0,
            custom: Vec::new(),
            menu: Menu::default(),
            new_files: None,
            all_programs: Lookup::Not,
            icon_themes: Lookup::Not,
            panes: None,
            pane_rects: [egui::Rect::NOTHING; 2],
            quick: None,
            path_edit: None,
            programs: HashMap::new(),
            busy: HashSet::new(),
            per_line: 1,
            page_rows: 10,
            focus_search: false,
            remeasure: false,
            quitting: false,
            quit_after: false,
            title: String::new(),
            frame: 0,
            born,
            resized: None,
            was_maximised: false,
            edge,
            files: clipboard::Clipboard::of(cc, way.clone()),
            rim: 0.0,
            counts: HashMap::new(),
            links: HashMap::new(),
            marked: HashMap::new(),
            narrow: false,
            side_peek: false,
            turned: 0.0,
            told_unsaved: false,
            own_icon: None,
            out_drag: dragout::Source::of(cc, way.clone()),
            way,
            brought: vec![],
        };
        if let Some(b) = bad {
            app.say_error(b);
        }
        app.rim = app.edge.rim(app.cfg.own_frame);
        if let Some(front) = app.edge.front() {
            single::listen(app.shown.clone(), move |_| front());
        } else if let Some(way) = app.way.clone() {
            // Only for somebody whom the desktop has given a word for it.
            single::listen(app.shown.clone(), move |token| token.is_some_and(|t| way.front(t)));
        }
        ctx.set_zoom_factor(app.cfg.app_size);
        app.edge.zoom = app.cfg.app_size;
        app.apply_look();
        app.look_at_kept();
        app.load_actions();
        let last = if start.is_none() && server.is_none() && !trash && app.cfg.reopen {
            app.cfg.tabs.clone()
        } else {
            Vec::new()
        };
        // A server that does not answer must not keep the window from opening.
        let there = within(Duration::from_millis(300), move || {
            last.into_iter().filter(|p| p.is_dir()).take(20).collect::<Vec<_>>()
        });
        for p in there.unwrap_or_default() {
            app.new_tab(Loc::Folder(p));
        }
        if app.tabs.is_empty() {
            app.new_tab(if trash { Loc::Trash } else { app.first_place() });
        }
        app.active = 0;
        if let Some(p) = start {
            let q = p.clone();
            if within(Duration::from_secs(1), move || q.is_dir()).unwrap_or(true) {
                app.tabs[0].loc = Loc::Folder(p);
                app.load(0);
            } else {
                app.run(Action::GoSelect(p));
                app.tabs[0].back.clear();
            }
        }
        if let Some(l) = server {
            app.run(Action::Connect(l));
        }
        app
    }

    /// What a new window and a new tab show.
    fn first_place(&self) -> Loc {
        if self.cfg.home_first { Loc::Folder(places::home()) } else { Loc::Overview }
    }

    /// No work on files is going on or waiting.
    pub fn idle(&self) -> bool {
        self.jobs.active() == 0
    }

    /// How many items the open folder shows.
    pub fn shown(&self) -> usize {
        self.tab().rows.len()
    }

    /// The folder that is open.
    pub fn looking_at(&self) -> Option<PathBuf> {
        self.tab().loc.folder().map(Path::to_path_buf)
    }

    /// Stop all work on files, and give it a moment to remove what is not
    /// finished.
    pub fn stop_work(&mut self) {
        self.jobs.stop_all(Duration::from_secs(5));
    }

    /// The theme that goes with the desktop.
    fn system_theme(&mut self) -> &'static Theme {
        match self.desktop.palette {
            Some(p) => match self.system {
                Some((q, t)) if p == q => t,
                _ => {
                    // Only when the desktop changes its theme, so what is
                    // left behind does not add up.
                    let t: &'static Theme = Box::leak(Box::new(Theme::from_palette(&p)));
                    self.system = Some((p, t));
                    t
                }
            },
            None if self.desktop.dark => &theme::DARK,
            None => &theme::LIGHT,
        }
    }

    fn custom_theme(&self) -> Theme {
        let [window, base, text] = self.cfg.colours;
        let a = theme::LIGHT.accent;
        Theme::from_palette(&Palette { base, window, text, accent: [a.r(), a.g(), a.b()], border: None })
    }

    /// The chosen theme, before the user's accent colour.
    fn plain_theme(&mut self) -> Theme {
        match self.look.unwrap_or(self.cfg.look) {
            Look::Dark => theme::DARK.clone(),
            Look::Light => theme::LIGHT.clone(),
            Look::System => self.system_theme().clone(),
            Look::Named(id) => {
                themes::find(id).map_or_else(|| theme::DARK.clone(), |n| Theme::from_palette(&n.palette))
            }
            Look::Custom => self.custom_theme(),
        }
    }

    /// How this window looks, for one that is to look the same.
    pub fn looks(&self, first: bool) -> String {
        let cfg = Config { look: self.look.unwrap_or(self.cfg.look), ..self.cfg.clone() };
        looks::text(&cfg, &self.desktop, first)
    }

    fn tell_followers(&mut self) {
        if self.followers.is_empty() {
            return;
        }
        let now = self.looks(false);
        if now != self.followed {
            self.followers.retain(|f| f.send(now.clone()).is_ok());
            self.followed = now;
        }
    }

    /// Look like the window this one was opened from.
    fn follow(&mut self, l: &str) {
        let dates = self.cfg.dates;
        looks::take(l, &mut self.cfg, &mut self.desktop);
        self.look = None;
        self.apply_look();
        self.out.ctx.set_zoom_factor(self.cfg.app_size);
        if self.cfg.dates != dates {
            self.fit_dates();
        }
    }

    fn apply_look(&mut self) {
        self.t = match (self.look.unwrap_or(self.cfg.look), self.cfg.accent) {
            (Look::Dark, None) => &theme::DARK,
            (Look::Light, None) => &theme::LIGHT,
            (Look::System, None) => self.system_theme(),
            (_, accent) => {
                let t = self.plain_theme();
                // A few hundred bytes for every colour somebody tries out.
                Box::leak(Box::new(if let Some(a) = accent { t.with_accent(a) } else { t }))
            }
        };
        theme::apply(&self.out.ctx, self.t);
        let icons = match &self.cfg.icons {
            Icons::Theme(n) => n.clone(),
            // Programs in the menus still need icons when files have our own.
            _ => self.desktop.icons.clone(),
        };
        crate::core::dates::using(self.cfg.dates.form(self.desktop.clock_24h));
        let a = self.t.accent;
        self.sys.set(&icons, self.cfg.tint.then_some([a.r(), a.g(), a.b()]));
    }

    /// Read the bookmarks again and see which folders exist. In a thread, as a
    /// folder on a server that has gone away can take long to say so.
    fn look_at_kept(&mut self) {
        self.kept_id += 1;
        let (id, out, pinned) = (self.kept_id, self.out.clone(), self.cfg.pinned.clone());
        thread("bookmarks", move || {
            let there = |p: &Option<PathBuf>| p.as_ref().is_none_or(|p| p.is_dir());
            let bookmarks = bookmarks::load(&bookmarks::file())
                .into_iter()
                .map(|b| (there(&b.path), b))
                .map(|(t, b)| (b, t))
                .collect();
            let missing = pinned.into_iter().filter(|p| !p.is_dir()).collect();
            out.send(Msg::Kept { id, bookmarks, missing });
        });
    }

    fn change_bookmarks(&mut self, change: impl FnOnce(&mut Vec<Bookmark>)) {
        match bookmarks::edit(&bookmarks::file(), change) {
            Ok(l) => {
                let old = std::mem::take(&mut self.bookmarks);
                self.bookmarks = l
                    .into_iter()
                    .map(|b| (old.iter().find(|o| o.0.uri == b.uri).is_none_or(|o| o.1), b))
                    .map(|(t, b)| (b, t))
                    .collect();
                self.look_at_kept();
            }
            Err(e) => self.say_error(format!("Could not save the bookmarks: {e}")),
        }
    }

    fn load_actions(&self) {
        let (out, nemo) = (self.out.clone(), self.cfg.nemo_actions);
        thread("actions", move || out.send(Msg::Actions(actions::load(nemo))));
    }

    fn wanted_programs(&mut self) -> Option<Arc<Vec<Program>>> {
        if let Lookup::Not = self.all_programs {
            self.all_programs = Lookup::Asked;
            let out = self.out.clone();
            thread("programs", move || out.send(Msg::Programs(apps::all())));
        }
        if let Lookup::Done(v) = &self.all_programs { Some(v.clone()) } else { None }
    }

    fn wanted_icon_themes(&mut self) -> Option<Vec<String>> {
        if let Lookup::Not = self.icon_themes {
            self.icon_themes = Lookup::Asked;
            let out = self.out.clone();
            thread("icon-themes", move || out.send(Msg::IconThemes(icontheme::installed())));
        }
        if let Lookup::Done(v) = &self.icon_themes { Some(v.clone()) } else { None }
    }

    /// The folder on the other of two sides.
    fn other_folder(&self) -> Option<PathBuf> {
        let me = self.tab();
        let other = self.panes?.into_iter().find(|id| *id != me.id)?;
        let p = self.tabs.iter().find(|t| t.id == other)?.loc.folder()?;
        (Some(p) != me.loc.folder()).then(|| p.to_path_buf())
    }

    /// Show this tab, on the side that is in use if there are two.
    fn show_tab(&mut self, i: usize) {
        let (old, new) = (self.tabs[self.active].id, self.tabs[i].id);
        if let Some(p) = &mut self.panes
            && !p.contains(&new)
        {
            for id in p.iter_mut().filter(|id| **id == old) {
                *id = new;
            }
        }
        self.active = i;
    }

    fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }
    fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    // ------------------------------------------------------------- lookups

    fn snapshot(&self) -> Snapshot {
        self.drives.get()
    }

    fn volume_at<'a>(&self, disks: &'a [Disk], mount: &Path) -> Option<&'a Volume> {
        disks.iter().flat_map(|d| &d.volumes).find(|v| v.mount.as_deref() == Some(mount))
    }

    /// The drive that holds this path.
    fn volume_of<'a>(&self, disks: &'a [Disk], path: &Path) -> Option<(&'a Disk, &'a Volume)> {
        let long = |p: &Path| p.as_os_str().len();
        let (at, d, v) = disks
            .iter()
            .flat_map(|d| d.volumes.iter().map(move |v| (d, v)))
            .filter_map(|(d, v)| Some((v.mount.as_deref().filter(|m| path.starts_with(m))?, d, v)))
            .max_by_key(|(m, ..)| long(m))?;
        let other = self.drives.others().iter().any(|o| long(o) > long(at) && path.starts_with(o));
        (!other).then_some((d, v))
    }

    /// "Home", or the drive's label instead of a mount folder full of digits.
    fn name_of(&self, path: &Path) -> String {
        if path == places::home() {
            return "Home".into();
        }
        if let Some(v) = self.volume_at(&self.snapshot(), path) {
            return v.name.clone();
        }
        path.file_name().map_or_else(|| "System".into(), |n| n.to_string_lossy().into_owned())
    }

    fn loc_name(&self, loc: &Loc) -> String {
        match loc {
            Loc::Overview => "Overview".into(),
            Loc::Folder(p) => self.name_of(p),
            Loc::Recent => "Recent".into(),
            Loc::Trash => "Trash".into(),
            Loc::Search { text, .. } => format!("Search: {text}"),
            Loc::Space { root, .. } => {
                format!("Space in {}", self.name_of(&loc.space_path().unwrap_or_else(|| root.clone())))
            }
        }
    }

    /// The path split into parts, starting at Home or at the drive.
    fn crumbs(&self, path: &Path) -> Vec<(String, PathBuf)> {
        let disks = self.snapshot();
        let home = places::home();
        let base = if path.starts_with(&home) {
            home
        } else {
            self.volume_of(&disks, path).and_then(|(_, v)| v.mount.clone()).unwrap_or_else(|| "/".into())
        };
        let mut out = vec![(self.name_of(&base), base.clone())];
        let mut at = base.clone();
        for part in path.strip_prefix(&base).unwrap_or(Path::new("")).components() {
            at.push(part);
            out.push((part.as_os_str().to_string_lossy().into_owned(), at.clone()));
        }
        out
    }

    /// What a tab shows, in the room it is given.
    fn page(&mut self, ui: &mut egui::Ui) {
        let r = ui.max_rect();
        if !self.tab().loc.lists() {
            ui.painter().rect_filled(r, 0, self.t.page);
        }
        match self.tab().loc {
            Loc::Overview => self.overview(ui),
            Loc::Space { .. } => self.space_view(ui),
            _ => self.files_view(ui),
        }
    }

    fn two_sides(&mut self, ui: &mut egui::Ui, panes: [u64; 2]) {
        let r = ui.max_rect();
        let half = ((r.width() - 1.0) / 2.0).floor();
        // Whole pixels, so that neither side covers the line between them.
        let ppp = ui.pixels_per_point();
        let gap = ppp.round().max(1.0) / ppp;
        self.pane_rects = [r.with_max_x(r.min.x + half), r.with_min_x(r.min.x + half + gap)];
        theme::left_line(ui.painter(), r.with_min_x(r.min.x + half), self.t.line);
        let me = self.active;
        // The one in use comes last, so that what the keys need to know, such
        // as the number of rows on a page, is about that one.
        let mut order: Vec<(usize, usize)> =
            (0..2).filter_map(|k| Some((k, self.tabs.iter().position(|t| t.id == panes[k])?))).collect();
        order.sort_by_key(|o| o.1 == me);
        for (k, i) in order {
            let area = self.pane_rects[k];
            let head = area.with_max_y(area.min.y + 28.0);
            self.active = i;
            ui.scope_builder(egui::UiBuilder::new().max_rect(area.with_min_y(head.max.y)).id_salt(("side", k)), |ui| {
                ui.set_clip_rect(area.intersect(ui.clip_rect()));
                self.page(ui);
            });
            self.active = me;
            ui.scope_builder(egui::UiBuilder::new().max_rect(head).id_salt(("side-head", k)), |ui| {
                self.pane_head(ui, i)
            });
        }
    }

    /// Pressing anywhere on one of two sides makes it the one in use.
    fn use_pane(&mut self, ctx: &egui::Context) {
        let Some(panes) = self.panes else { return };
        let Some(at) = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten()) else {
            return;
        };
        let covered = self.dialog.is_some()
            || egui::Popup::is_any_open(ctx)
            || ctx.layer_id_at(at).is_some_and(|l| l.order != egui::Order::Background);
        if let Some(k) = self.pane_rects.iter().position(|r| r.contains(at)).filter(|_| !covered)
            && let Some(i) = self.tabs.iter().position(|t| t.id == panes[k])
            && i != self.active
        {
            self.active = i;
            self.path_edit = None;
        }
    }

    /// Ctrl with the wheel, or two fingers on a touchpad: the icons of the
    /// folder. With Shift or Alt as well, or where there are no icons, the
    /// whole app.
    fn zoom(&mut self, ctx: &egui::Context) {
        let (by, m) = ctx.input(|i| (i.zoom_delta(), i.modifiers));
        if self.dialog.is_some() || egui::Popup::is_any_open(ctx) {
            return;
        }
        if m.shift || m.alt || (self.quick.is_none() && !self.tab().loc.lists()) {
            // In steps, as everything moves with each of them: one for every
            // notch of the wheel, or for a short way on a touchpad.
            use egui::{Event, MouseWheelUnit as Unit};
            self.turned += ctx.input(|i| {
                let turn = |e: &Event| match e {
                    Event::MouseWheel { unit: Unit::Point, delta, .. } if m.command => (delta.x + delta.y) / 60.0,
                    Event::MouseWheel { delta, .. } if m.command => delta.x + delta.y,
                    Event::Zoom(f) => f.ln() / 0.12,
                    _ => 0.0,
                };
                i.events.iter().map(turn).sum::<f32>()
            });
            if self.turned.abs() > 0.99 {
                self.actions.push(Action::AppSize(if self.turned > 0.0 { 1 } else { -1 }));
                self.turned = 0.0;
            }
            return;
        }
        if by == 1.0 {
            return;
        }
        if self.quick.is_some() {
            return self.quick_zoom(by);
        }
        let mut f = self.folder_view();
        let (now, range) = f.size();
        self.choose_size((*now * by).clamp(*range.start(), *range.end()));
    }

    /// Is the sidebar there right now?
    fn side_now(&self) -> bool {
        if self.narrow { self.side_peek } else { self.cfg.side_shown }
    }

    /// The edge between the sidebar and the files can be pulled. What is kept
    /// is its share of the window, so it grows and shrinks with that.
    fn side_edge(&mut self, ui: &mut egui::Ui, whole: egui::Rect, x: f32) {
        // Beside the scroll bar of the sidebar, not on top of it.
        let grip = egui::Rect::from_x_y_ranges(x - sidebar::EDGE..=x + 5.0, whole.y_range());
        let resp = ui.interact(grip, ui.scope_id().with("side-edge"), theme::BACK);
        // The corners next to the sidebar are as round as those of the window.
        let p = ui.painter();
        let line = frame::beside_sidebar(whole.with_min_x(p.round_to_pixel_center(x)), frame::ROUND / self.edge.zoom);
        for (corner, arc) in [(whole.min.y, &line[..line.len() / 2]), (whole.max.y, &line[line.len() / 2..])] {
            // A fan from the corner, as the shape is hollow on one side.
            let mut m = egui::Mesh::default();
            m.colored_vertex(egui::pos2(x, corner), self.t.side);
            arc.iter().for_each(|q| m.colored_vertex(*q, self.t.side));
            (1..arc.len() as u32).for_each(|k| m.add_triangle(0, k, k + 1));
            p.add(m);
        }
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            p.line(line, egui::Stroke::new(2.0, self.t.accent.gamma_multiply(0.6)));
        } else {
            p.line(line, egui::Stroke::new(1.0, self.t.seam()));
        }
        if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.dragged()) {
            self.cfg.side = ((p.x - whole.min.x) / whole.width()).clamp(0.08, 0.42);
        }
        if resp.double_clicked() {
            self.cfg.side = 0.18;
        }
    }

    /// Everything inside the visible part of the window.
    fn window(&mut self, root: &mut egui::Ui) {
        let t = self.t;
        let whole = root.max_rect();
        self.narrow = whole.width() < 560.0;
        let bar = egui::Frame::NONE.fill(t.side);
        if self.is_root {
            egui::Panel::top("root")
                .exact_size(26.0)
                .show_separator_line(false)
                .frame(egui::Frame::NONE)
                .show(root, |ui| self.root_bar(ui));
        }
        let mut left = whole.min.x;
        let below = root.available_rect_before_wrap();
        if self.side_now() {
            let w = (whole.width() * self.cfg.side).clamp(176.0, (whole.width() * 0.42).clamp(176.0, 460.0)).round();
            egui::Panel::left("sidebar")
                .resizable(false)
                .exact_size(w)
                .show_separator_line(false)
                .frame(bar)
                .show(root, |ui| self.sidebar(ui));
            left += w;
        }
        let plain = egui::Frame::NONE.fill(t.bg);
        // One surface with the page below it, or it would be a block of its own.
        let same = egui::Frame::NONE.fill(if self.panes.is_some() || self.tab().loc.lists() { t.bg } else { t.page });
        egui::Panel::top("toolbar")
            .exact_size(50.0)
            .show_separator_line(false)
            .frame(same)
            .show(root, |ui| self.toolbar(ui));
        if self.tabs.len() > 1 {
            egui::Panel::top("tabs")
                .exact_size(34.0)
                .show_separator_line(false)
                .frame(bar)
                .show(root, |ui| self.tab_strip(ui));
        }
        // The overview has nothing to say there.
        if self.tab().loc != Loc::Overview || self.panes.is_some() {
            egui::Panel::bottom("status")
                .exact_size(28.0)
                .show_separator_line(false)
                .frame(plain)
                .show(root, |ui| self.status(ui));
        }
        // The files come first when there is not room for everything.
        let room = whole.max.x - left;
        if self.tab().loc.lists() && self.cfg.preview && room > 520.0 {
            let most = (room * 0.45).min(520.0);
            egui::Panel::right("preview")
                .resizable(true)
                .default_size(270.0)
                .size_range(200.0..=most)
                .show_separator_line(false)
                .frame(plain)
                .show(root, |ui| self.preview_pane(ui));
        }
        egui::CentralPanel::default().frame(plain).show(root, |ui| match self.panes {
            Some(p) => self.two_sides(ui, p),
            None => self.page(ui),
        });
        if left > whole.min.x {
            self.side_edge(root, below, left);
        }
    }

    /// Is there something to be written down for the next start?
    fn unsaved(&self) -> bool {
        self.cfg != self.saved.0 || self.views.changed()
    }

    /// The settings, if they have changed, and what has changed in the views of folders.
    fn take_unsaved(&mut self) -> (Option<Config>, views::Changes) {
        let c = (self.cfg != self.saved.0).then(|| self.cfg.clone());
        self.saved = (self.cfg.clone(), Instant::now());
        (c, self.views.take_changes())
    }

    /// The open folders, for the next start.
    fn note_tabs(&mut self) {
        self.cfg.tabs = if self.cfg.reopen {
            self.tabs.iter().filter_map(|t| t.loc.folder().map(Path::to_path_buf)).collect()
        } else {
            Vec::new()
        };
    }

    /// Remember the size of the window for the next start, in pixels as they
    /// are before the app is made larger or smaller, and whether it is maximised.
    fn keep_size(&mut self, ctx: &egui::Context, size: egui::Vec2) {
        /// A window gets its new size a moment before it is said to be maximised, and
        /// that size is not the one to go back to.
        const SETTLED: Duration = Duration::from_millis(300);
        /// By then it is maximised if the desktop does that at all.
        const OPENED: Duration = Duration::from_secs(3);
        let z = ctx.zoom_factor();
        let rim = self.edge.rim(self.cfg.own_frame) * z;
        if rim != self.rim {
            // The desktop has turned its effects on or off: the visible part
            // keeps its size, with or without room for a shadow around it.
            self.rim = rim;
            self.resized = None;
            if !self.edge.fills() {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(frame::outer(self.cfg.window, rim) / z));
            }
            return;
        }
        if self.edge.fills_screen(ctx) {
            (self.cfg.maximised, self.was_maximised, self.resized) = (true, true, None);
            return;
        }
        let opening = self.cfg.maximised && !self.was_maximised && self.born.elapsed() < OPENED;
        if opening || self.edge.fills() || size.x <= 100.0 {
            self.resized = None;
            if opening {
                ctx.request_repaint_after(OPENED);
            }
            return;
        }
        let now = ((size.x * z).round(), (size.y * z).round());
        if now == self.cfg.window && !self.cfg.maximised {
            self.resized = None;
            return;
        }
        match self.resized {
            Some((to, since)) if to == now => {
                if since.elapsed() >= SETTLED {
                    (self.cfg.window, self.cfg.maximised, self.resized) = (now, false, None);
                }
            }
            _ => self.resized = Some((now, Instant::now())),
        }
        ctx.request_repaint_after(SETTLED);
    }

    /// Files that are dragged out of the window are offered to the program under
    /// the pointer. Before anything in the window can take them: another window
    /// may lie on top of this one.
    fn drag_out(&mut self, ctx: &egui::Context) {
        let held = egui::DragAndDrop::payload::<Dragged>(ctx);
        let Some(d) = held.filter(|_| self.tab().loc != Loc::Trash) else { return self.out_drag.cancel() };
        let within = ctx.content_rect();
        self.out_drag.beyond = ctx.pointer_latest_pos().is_some_and(|p| !within.contains(p));
        if ctx.input(|i| i.pointer.any_released()) {
            if self.out_drag.let_go() {
                egui::DragAndDrop::clear_payload(ctx);
            }
            return;
        }
        self.out_drag.hold(&d.items);
    }

    /// Whether they can be let go out there. After everything in the window has
    /// had its say about the pointer.
    fn drag_out_pointer(&self, ctx: &egui::Context) {
        if let Some(taken) = self.out_drag.outside() {
            use egui::CursorIcon::{Copy, NoDrop};
            ctx.set_cursor_icon(if taken { Copy } else { NoDrop });
            // The pointer may rest there, and the answer still change.
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    /// While the desktop of Wayland has the files that are dragged, only it says
    /// where the pointer is, and that the button was let go.
    fn hear_drag(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        use egui::Event::{PointerButton, PointerGone, PointerMoved};
        use wayland::News;
        let Some(way) = &self.way else { return };
        let z = ctx.zoom_factor();
        let (button, modifiers) = (egui::PointerButton::Primary, ctx.input(|i| i.modifiers));
        let let_go = |raw: &mut egui::RawInput, pos| {
            raw.events.extend([PointerMoved(pos), PointerButton { pos, button, pressed: false, modifiers }]);
        };
        for n in way.news() {
            match n {
                News::Back(x, y) => raw.events.push(PointerMoved(egui::pos2(x, y) / z)),
                News::Away => raw.events.push(PointerGone),
                News::Here(x, y) => {
                    self.out_drag.over();
                    let_go(raw, egui::pos2(x, y) / z);
                }
                News::Ended => {
                    self.out_drag.over();
                    egui::DragAndDrop::clear_payload(ctx);
                    let_go(raw, egui::pos2(-1e4, -1e4));
                    raw.events.push(PointerGone);
                }
                News::Dropped(files) => self.brought.extend(files),
            }
        }
    }

    /// Give the app the icon that goes with the desktop, or its usual one.
    fn fit_app_icon(&mut self) {
        let want = self.cfg.icon_follows.then(|| appicon::picture(&self.desktop));
        if want == self.own_icon {
            return;
        }
        self.own_icon.clone_from(&want);
        // One that is told belongs to root, who has another home.
        let (ctx, told) = (self.out.ctx.clone(), self.told);
        thread("app-icon", move || {
            let svg = want.as_deref().unwrap_or(appicon::USUAL);
            if let Some((width, height, rgba)) = icontheme::svg_from(svg.as_bytes(), 256) {
                let icon = Arc::new(egui::IconData { rgba, width, height });
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Icon(Some(icon)));
            }
            if !told && let Err(e) = appicon::put(&places::home().join(".icons/hicolor"), want.as_deref()) {
                log::warn!("the icon for the menu could not be changed: {e}");
            }
        });
    }

    fn drops(&mut self, ctx: &egui::Context) {
        let mut dropped = std::mem::take(&mut self.brought);
        ctx.input(|i| dropped.extend(i.raw.dropped_files.iter().map(|f| f.path().to_path_buf())));
        if !dropped.is_empty() {
            if self.tab().loc.folder().is_some() {
                self.actions.push(Action::PastePaths(dropped));
            } else {
                self.say("Open a folder first, then drop the files into it.".into(), false);
            }
        }
    }
}

/// Write down the settings and the views of folders. One that fails does not keep the
/// other from being written. Gives back the views that are still to be written.
fn save(c: Option<Config>, v: views::Changes) -> Result<(), (std::io::Error, views::Changes)> {
    let settings = c.map_or(Ok(()), |c| c.save());
    if let Err(e) = views::save(&views::file(), &v) {
        return Err((e, v));
    }
    settings.map_err(|e| (e, views::Changes::default()))
}

/// Put something into a list of bookmarks, before line `at`.
fn put(l: &mut Vec<Bookmark>, at: usize, what: Placed) {
    match what {
        Placed::Folders(p) => bookmarks::insert(l, &p, at),
        Placed::Again(uri) => {
            if let Some(i) = l.iter().position(|b| b.uri == uri) {
                let b = l.remove(i);
                l.insert((at - usize::from(i < at)).min(l.len()), b);
            }
        }
    }
}

fn what(items: &[PathBuf]) -> String {
    match items {
        [one] => format!("“{}”", one.file_name().unwrap_or(one.as_os_str()).to_string_lossy()),
        many => fmt::plural(many.len() as u64, "item", "items"),
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.edge.keyboard(raw);
        // The pointer has not moved, but is somewhere else counted in points.
        let z = ctx.zoom_factor();
        if self.edge.zoom != z
            && let Some(p) = ctx.pointer_latest_pos()
        {
            raw.events.insert(0, egui::Event::PointerMoved(p * (self.edge.zoom / z)));
        }
        self.edge.zoom = z;
        self.hear_drag(ctx, raw);
        self.edge.grab(ctx, self.cfg.own_frame, ctx.content_rect(), &mut raw.events);
        // Nothing is laid out in the room for the shadow.
        raw.safe_area_insets =
            Some(egui::SafeAreaInsets(egui::epaint::MarginF32::same(self.edge.rim(self.cfg.own_frame))));
    }

    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        self.frame += 1;
        if self.frame == 2 && std::env::var_os("PLATTER_TIMING").is_some() {
            // The first frame has been drawn and handed over by now.
            eprintln!("first frame after {:.0} ms", self.born.elapsed().as_secs_f64() * 1000.0);
        }
        if self.frame == 1 {
            ctx.request_repaint();
        }
        while let Ok(m) = self.rx.try_recv() {
            self.receive(m);
        }
        let focused = ctx.input(|i| i.focused);
        if self.quit_after && self.jobs.active() == 0 && self.dialog.is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if focused && !self.was_focused {
            // Meanwhile the desktop may look different, and other programs may
            // have changed the bookmarks or the actions.
            if !self.told {
                let out = self.out.clone();
                thread("theme", move || out.send(Msg::Desktop(desktop::read())));
            }
            self.look_at_kept();
            self.load_actions();
            self.new_files = None;
        }
        self.was_focused = focused;

        let own = self.cfg.own_frame;
        let whole = ctx.content_rect();
        self.edge.tell(own, ctx.viewport_rect().size(), ctx.pixels_per_point(), ctx.zoom_factor());
        self.edge.edges(&ctx, own, whole);

        self.drag_out(&ctx);
        self.use_pane(&ctx);
        self.keys(&ctx);
        self.drops(&ctx);
        self.zoom(&ctx);
        for i in 0..self.tabs.len() {
            if self.tabs[i].stale_rows && (i == self.active || self.panes.is_some()) {
                self.arrange(i);
            }
        }
        self.prepare_preview(&ctx);

        root.scope_builder(egui::UiBuilder::new().max_rect(whole), |ui| {
            ui.set_clip_rect(whole);
            self.window(ui);
        });
        if self.quick.is_some() {
            self.quick_look(&ctx);
        }
        self.overlays(&ctx);
        self.drag_out_pointer(&ctx);
        self.edge.paint(&ctx, own, self.t, whole, focused);

        let actions = std::mem::take(&mut self.actions);
        if !actions.is_empty() {
            for a in actions {
                if matches!(a, Action::Go(_) | Action::OpenUri(_)) {
                    self.side_peek = false;
                }
                self.run(a);
            }
            self.stop_unseen_sizes();
            self.note_tabs();
            ctx.request_repaint();
        }

        *lock(&self.shown) = match &self.tab().loc {
            Loc::Folder(p) => Some(Some(p.clone())),
            Loc::Overview => Some(None),
            _ => None,
        };
        let title = format!("{} – Platter", self.loc_name(&self.tab().loc));
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        self.keep_size(&ctx, whole.size());
        self.tell_followers();
        if self.unsaved() && self.saved.1.elapsed() > Duration::from_secs(2) {
            let (c, v) = self.take_unsaved();
            let out = self.out.clone();
            thread("settings", move || {
                if let Err((e, v)) = save(c, v) {
                    log::error!("the settings could not be saved: {}", e.kind());
                    out.send(Msg::Unsaved(e.to_string(), v));
                }
            });
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        single::end();
        if let Some(w) = &self.way {
            w.end();
        }
        self.note_tabs();
        if self.unsaved() {
            // A home folder on a server that is gone must not keep the window.
            let (c, v) = self.take_unsaved();
            match within(Duration::from_secs(10), move || save(c, v)) {
                Some(Ok(())) => {}
                Some(Err((e, _))) => log::error!("the settings could not be saved: {}", e.kind()),
                None => log::error!("the settings could not be saved: the drive does not answer"),
            }
        }
        self.stop_work();
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        if self.cfg.own_frame && self.edge.composed() { [0.0; 4] } else { self.t.bg.to_normalized_gamma_f32() }
    }
}

fn is_media(c: Class) -> bool {
    matches!(c, Class::Image | Class::Video | Class::Pdf)
}
