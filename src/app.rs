//! The app's state: what's open, what's playing, and what happens when something is clicked.
use crate::backend::{Cmd, Ev, Jam};
use crate::film::Film;
use crate::gfx::Color;
use crate::sound::{Files, LOCAL, by_title, found, is_gone, is_local};
use crate::model::*;
use crate::stats::Stats;
use crate::ui::{Field, Ui, id, pic_key};
use crate::player::Status;
use crate::update::{News, Step};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, PartialEq, Debug)]
pub enum Route {
    Home,
    Browse,
    Search(String),
    Page(String),
    Shelf(String, usize),
    Lyrics,
    Settings,
    Account,
    /// What was listened to in one week, given by its Monday, or in this one.
    Stats(Option<i32>),
    /// Getting Spotify's player running.
    Setup,
    Spare,
}

/// What happens to the window while an update takes over.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fold {
    Closing,
    /// Closed, until the new copy is there.
    Waiting,
    /// This is the new copy, showing what the old one shows.
    Arrived,
    Done,
    Opening,
}

pub struct Veil {
    pub fold: Fold,
    pub since: Instant,
    pub version: String,
}

impl Veil {
    pub fn new(fold: Fold, version: &str) -> Veil {
        Veil { fold, since: Instant::now(), version: version.into() }
    }
}

#[derive(Clone, Debug)]
pub enum Act {
    Go(Route),
    Back,
    Forward,
    PlayList(String),
    /// A single song that isn't on any open page.
    PlayUri(String),
    PlayFrom { tracks: Vec<Arc<Track>>, at: usize, ctx: Named },
    Toggle,
    Next,
    Prev,
    Seek(u32),
    /// For the lyrics or for everything, and which.
    Font(bool, String),
    Volume(f32),
    Mute,
    Shuffle,
    Repeat,
    Like(Arc<Track>),
    /// Puts all of these into Liked Songs or takes them out.
    LikeAll(Vec<Arc<Track>>, bool),
    Queue(Vec<Arc<Track>>),
    SelectAll,
    /// Everything in a playlist or album.
    QueueAll(String),
    Unqueue(usize),
    /// Plays this song of the hand-made queue and drops the ones before it.
    PlayQueued(usize),
    MoveQueue(usize, usize),
    ClearQueue,
    /// Loads a page again that couldn't be loaded.
    Retry(String),
    /// Shows other suggestions under a playlist.
    Refresh(String),
    Pin(String, bool),
    Keep(String, bool),
    AddTo(String, Vec<Arc<Track>>),
    TakeFrom(String, Vec<Arc<Track>>),
    Folder(FolderEdit),
    /// Unfolds or folds a folder.
    Fold(String),
    Create(String, Vec<Arc<Track>>),
    Describe(String, String, String),
    Radio(String),
    /// Shows a playlist on the profile or hides it.
    Public(String, bool),
    SortList(String, Sort),
    Open(Sheet),
    Close,
    Jam(bool),
    EndJam,
    JoinJam(String),
    /// Volume levelling or crossfade was changed; it's in the settings already.
    Tune,
    Update,
    Restart,
    /// The curtain is closed: start the new version and leave.
    HandOver,
    /// Close the banner about this version.
    Later,
    /// The equalizer was changed; it's in the settings already.
    Eq,
    AddFolder,
    History,
    DropFolder(usize),
    Rescan,
    Startup(bool),
    ClearCache,
    Import,
    /// One of the equalizer's ready-made curves.
    Curve([f32; 6]),
    /// A line between groups of a menu.
    Line,
    JumpQueue(usize),
    Copy(String),
    Login,
    SetUp,
    ForgetKey,
    Explicit,
    /// The window's own X: hides or quits, as set.
    Shut,
    Web(&'static str),
    Logout,
    Menu(f32, f32, Vec<(String, &'static str, Act)>),
    Forget(String),
    ClearSearches,
    Right(u8),
    LibOpen,
    Full,
    Mini,
    /// Opens or closes the stage, the new look's large view of the song.
    Stage,
    /// What stands beside the cover on it.
    Beside(u8),
    /// Opens one part of the settings.
    Part(usize),
    Pulse(u8),
    Classic(bool),
    /// Pauses after this many minutes, 0 for never.
    Sleep(u32),
    Quit,
    Zoom(f32),
    Minimize,
    Maximize,
}

/// A small window over everything else.
#[derive(Clone, Debug)]
pub enum Sheet {
    /// Choose playlists for these songs, next to the button that asked.
    Pick(f32, f32, Vec<Arc<Track>>),
    /// Name a new playlist that starts with these songs.
    New(Vec<Arc<Track>>),
    Rename(String),
    /// Name a new folder that starts with this playlist, or rename the folder with this address.
    Folder(Option<String>),
    RenameFolder(String),
    Delete(String, String),
    Credits(Arc<Track>),
    Jam,
}

/// How many suggestions a playlist shows at once.
pub const IDEAS: usize = 10;

/// The songs chosen on a page, to do something with all of them.
#[derive(Default)]
pub struct Sel {
    /// The list they're in and the page it's on.
    pub ctx: String,
    pub here: usize,
    pub songs: Vec<Arc<Track>>,
    /// Where a range starts.
    pub from: Option<Arc<Track>>,
}

impl Sel {
    pub fn has(&self, ctx: &str, t: &Arc<Track>) -> bool {
        self.ctx == ctx && self.songs.iter().any(|x| Arc::ptr_eq(x, t))
    }

    /// A click on a song: alone it replaces what was chosen, with Ctrl it adds or removes one, with Shift everything up to it.
    pub fn click(&mut self, ctx: &str, here: usize, tracks: &[Arc<Track>], i: usize, ctrl: bool, shift: bool) {
        if self.ctx != ctx || self.here != here {
            *self = Sel { ctx: ctx.into(), here, ..Default::default() };
        }
        let t = &tracks[i];
        let from = self.from.as_ref().and_then(|f| tracks.iter().position(|x| Arc::ptr_eq(x, f)));
        if let (true, Some(f)) = (shift, from) {
            self.songs = tracks[f.min(i)..=f.max(i)].to_vec();
            return;
        }
        if !ctrl {
            self.songs = vec![t.clone()];
        } else if self.has(ctx, t) {
            self.songs.retain(|x| !Arc::ptr_eq(x, t));
        } else {
            self.songs.push(t.clone());
        }
        self.from = Some(t.clone());
    }

    /// In the order they have on the page.
    pub fn sorted(&self, tracks: &[Arc<Track>]) -> Vec<Arc<Track>> {
        let on: HashSet<*const Track> = self.songs.iter().map(Arc::as_ptr).collect();
        tracks.iter().filter(|t| on.contains(&Arc::as_ptr(t))).cloned().collect()
    }
}

pub struct Player {
    pub cur: Option<Arc<Track>>,
    pub playing: bool,
    anchor: u32,
    at: Instant,
    /// What the player said the time is, minus what is shown. Worked off slowly, so nothing on screen steps back.
    slew: f32,
    pub list: Vec<Arc<Track>>,
    order: Vec<usize>,
    pub idx: usize,
    pub queue: VecDeque<Arc<Track>>,
    pub ctx: Named,
    /// Loaded into the audio engine, so resuming is instant; otherwise it's loaded on play.
    loaded: bool,
    misses: u8,
    /// How long the list was when similar songs were last asked for.
    more_after: usize,
}

impl Player {
    pub fn pos(&self) -> u32 {
        let run = if self.playing { self.at.elapsed().as_millis() as f32 } else { 0.0 };
        let fix = self.slew.clamp(-run * 0.1, run * 0.1);
        (self.anchor + (run + fix) as u32).min(self.cur.as_ref().map_or(0, |t| t.ms))
    }

    fn set_pos(&mut self, ms: u32) {
        self.anchor = ms;
        self.at = Instant::now();
        self.slew = 0.0;
    }
    /// The player reports the time. A small difference is caught up with gently, a big one was a jump.
    fn hear(&mut self, ms: u32) {
        let now = self.pos();
        let off = ms as f32 - now as f32;
        if self.playing && off.abs() < 400.0 {
            self.set_pos(now);
            self.slew = off;
        } else {
            self.set_pos(ms);
        }
    }

    /// Orders the list for playing: as it is, or mixed with the current song first.
    fn arrange(&mut self, current: usize, shuffle: bool, mut seed: u64) {
        self.order = (0..self.list.len()).collect();
        self.idx = current;
        if shuffle && !self.list.is_empty() {
            for i in (1..self.order.len()).rev() {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                self.order.swap(i, (seed % (i as u64 + 1)) as usize);
            }
            let p = self.order.iter().position(|&i| i == current).unwrap_or(0);
            self.order.swap(0, p);
            self.idx = 0;
        }
    }

    /// The songs coming up from the list, after anything queued by hand.
    pub fn upcoming(&self, n: usize) -> Vec<(usize, Arc<Track>)> {
        (self.idx + 1..self.order.len()).take(n).map(|i| (i, self.list[self.order[i]].clone())).collect()
    }

    fn peek(&self, repeat: u8) -> Option<Arc<Track>> {
        self.queue.front().cloned().or_else(|| {
            let i = if self.idx + 1 < self.order.len() { self.idx + 1 } else if repeat == 1 { 0 } else { return None };
            self.order.get(i).map(|&i| self.list[i].clone())
        })
    }
}

pub struct Menu {
    pub x: f32,
    pub y: f32,
    pub items: Vec<(String, &'static str, Act)>,
    pub fresh: bool,
    /// The button that opened it.
    pub by: Option<u64>,
}

pub struct App {
    pub set: Settings,
    pub lib: Library,
    pub liked: HashSet<String>,
    pub pages: HashMap<String, Page>,
    asked: HashMap<String, Instant>,
    pub found: HashMap<String, Found>,
    pub history: Vec<Route>,
    pub here: usize,
    pub field: Field,
    pub drop_open: bool,
    pub pick: usize,
    pub menu: Option<Menu>,
    pub toast: Option<(String, Instant)>,
    pub sheet: Option<Sheet>,
    /// The library's sort menu: its corner, and whether it just opened.
    pub sort_menu: Option<(f32, f32, bool)>,
    /// How tall the settings turned out last time.
    pub settings_h: f32,
    /// How far the lyrics were scrolled away from the song, and when.
    pub look: (f32, Option<Instant>),
    pub turn: Turn,
    /// Behind the lyrics now, and before.
    pub ground: (Option<Ground>, Option<Ground>),
    pub film: Reel,
    /// Artists known for AI-made music, sorted; empty while nobody wants them blurred.
    pub ai: Vec<crate::extras::Id>,
    /// The page that's being drawn belongs to one of them.
    pub ai_page: bool,
    /// What Spotify really sends.
    pub quality: (String, u8),
    /// The levels of the music as they're drawn.
    pub bands: [f32; crate::pulse::N],
    pub swap: Swap,
    /// How tall everything beside the song turned out last time.
    pub now_h: f32,
    pub stats_h: f32,
    /// It opened in this very frame, so the click that opened it doesn't close it.
    pub sheet_new: bool,
    pub sheet_by: Option<u64>,
    /// The button whose menu the current mouse press closed. Letting go on it doesn't open that menu again.
    pub shut: Option<u64>,
    /// Fading away.
    pub menu_was: Option<Menu>,
    pub sheet_was: Option<Sheet>,
    pub sort_was: Option<(f32, f32)>,
    /// The two boxes such a window can have.
    pub box_a: Field,
    pub box_b: Field,
    pub credits: HashMap<String, Vec<Credit>>,
    credits_asked: HashSet<String>,
    pub stats: Stats,
    /// Nothing until the first answer.
    pub friends: Option<Vec<Friend>>,
    friends_asked: Option<Instant>,
    pub jam: Option<Jam>,
    jam_seen: Instant,
    pub news: Option<(News, Step)>,
    /// The library entry being dragged.
    pub lib_drag: Option<String>,
    pub sel: Sel,
    /// Pages that couldn't be loaded.
    pub failed: HashSet<String>,
    /// The song that starts now may blend with the one before.
    blend: bool,
    /// The page drawn last, so a new one can fade in.
    pub seen: u64,
    /// The panel on the right, also while it closes.
    pub right_was: u8,
    /// Where the library ends and the right panel starts.
    pub panels: (f32, f32),
    /// The stage is open.
    pub stage: bool,
    /// Where it grows from: the cover in the player.
    /// The window fills the screen.
    pub zoomed: bool,
    pub stage_from: (f32, f32),
    /// Which part of the settings the new look shows.
    pub part: usize,
    /// When the music pauses by itself.
    pub sleep: Option<Instant>,
    pub account: Option<Account>,
    pub spare: Option<Box<crate::spare::Game>>,
    pub taps: Vec<Instant>,
    pub veil: Option<Veil>,
    /// Update was clicked, so it restarts by itself once the new version is there.
    pub restart_soon: bool,
    /// The new version has taken over: nothing is saved here any more.
    pub handed: bool,
    /// Soloist has ended.
    pub silent: bool,
    /// Closing really closes, even when the window otherwise only hides.
    pub quitting: bool,
    /// Songs that fit a playlist, none while they're on their way.
    pub ideas: HashMap<String, Vec<Arc<Track>>>,
    /// Songs being dragged to a playlist.
    pub song_drag: Vec<Arc<Track>>,
    /// Every song in the account's own playlists, put together when it's asked for.
    own: Option<HashSet<String>>,
    files: Files,
    pub home: Vec<Shelf>,
    pub tiles: Vec<Tile>,
    home_asked: Option<Instant>,
    /// Play this as soon as it has arrived.
    play_soon: Option<String>,
    pub p: Player,
    pub lib_filter: u8,
    pub lib_find: Field,
    /// The search inside a playlist, and which one it belongs to.
    pub list_find: Field,
    list_of: String,
    /// The open playlist's songs as searched and sorted, and what they were made from.
    shown: Option<(String, usize, String, Sort, Arc<Vec<Arc<Track>>>)>,
    pub search_tab: u8,
    /// Artist pages showing ten popular songs instead of five.
    pub expanded: HashSet<String>,
    pub tints: HashMap<String, u32>,
    pics_asked: HashSet<String>,
    pub lyrics: HashMap<String, Arc<Vec<Line>>>,
    lyrics_asked: HashSet<String>,
    pub acts: Vec<Act>,
    pub signed_in: bool,
    pub need_login: bool,
    pub waiting_login: bool,
    pub maximized: bool,
    pub full: bool,
    /// The window is the mini player.
    pub mini: bool,
    pub mute: f32,
    pub demo: bool,
    pub player: Status,
    /// The next song already plays: don't ask for it again.
    running: bool,
    /// Play was pressed before the player was up: starts as soon as it is.
    pub soon: bool,
    pub key: Field,
    typed_at: Option<Instant>,
    pub now: i64,
    tx: Box<dyn Fn(Cmd)>,
    dirty_set: bool,
    /// Things only the window can do.
    pub win: Vec<Act>,
    /// The playing song's cover file, for Windows' media controls.
    pub art: Option<(String, Vec<u8>)>,
}

/// One song giving way to the next everywhere else.
pub struct Swap {
    pub now: Option<Arc<Track>>,
    pub old: Option<Arc<Track>>,
    pub at: Instant,
    /// How far the names have changed over, from 0 to 1.
    pub text: f32,
}

/// What fills the page behind the lyrics: a cover's small picture, or nothing but its colour.
#[derive(Clone, PartialEq)]
pub struct Ground {
    pub pic: String,
    pub flat: Color,
}

/// The loop behind the lyrics: the one that shows, how far it is, and the one that waits for it to be gone.
#[derive(Default)]
pub struct Reel {
    pub now: Option<(String, Film)>,
    pub at: f32,
    pub next: Option<(String, Film)>,
    /// The song it was last asked for.
    pub asked: String,
}

/// One song giving way to the next on the lyrics page.
#[derive(Default)]
pub struct Turn {
    pub old: Option<Arc<Track>>,
    /// Where the old song was when it left.
    pub old_ms: u32,
    pub now: Option<Arc<Track>>,
    pub since: Option<Instant>,
    /// When the page was last drawn, and at which moment of the song.
    pub seen: Option<(Instant, u32)>,
}

pub const LIKED: &str = "spotify:collection:tracks";

impl App {
    pub fn new(tx: Box<dyn Fn(Cmd)>, demo: bool) -> App {
        let set: Settings = if demo { Settings { classic: !std::env::args().any(|a| a == "--new"), ..Default::default() } } else { load("settings.json").unwrap_or_default() };
        let lib: Library = if demo { Library::default() } else { load("library.json").unwrap_or_default() };
        let mut app = App {
            liked: lib.liked.iter().cloned().collect(),
            tints: if demo { HashMap::new() } else { load("tints.json").unwrap_or_default() },
            lib,
            pages: HashMap::new(),
            asked: HashMap::new(),
            found: HashMap::new(),
            history: vec![Route::Home],
            here: 0,
            field: Field::default(),
            drop_open: false,
            pick: 0,
            menu: None,
            toast: None,
            sheet: None,
            sort_menu: None,
            settings_h: 0.0,
            look: (0.0, None),
            turn: Turn::default(),
            ground: (None, None),
            film: Reel::default(),
            ai: vec![],
            ai_page: false,
            quality: Default::default(),
            bands: [0.0; crate::pulse::N],
            swap: Swap { now: None, old: None, at: Instant::now(), text: 1.0 },
            now_h: 0.0,
            stats_h: 0.0,
            sheet_new: false,
            sheet_by: None,
            shut: None,
            menu_was: None,
            sheet_was: None,
            sort_was: None,
            box_a: Field::default(),
            box_b: Field::default(),
            credits: HashMap::new(),
            credits_asked: HashSet::new(),
            stats: if demo { crate::demo::stats() } else { load("stats.json").unwrap_or_default() },
            friends: None,
            friends_asked: None,
            jam: None,
            jam_seen: Instant::now(),
            news: None,
            lib_drag: None,
            sel: Sel::default(),
            failed: HashSet::new(),
            blend: false,
            seen: 0,
            right_was: 1,
            panels: (0.0, 0.0),
            stage: false,
            zoomed: false,
            stage_from: (0.0, 0.0),
            part: 0,
            sleep: None,
            account: None,
            spare: None,
            taps: vec![],
            veil: None,
            restart_soon: false,
            handed: false,
            silent: false,
            quitting: false,
            ideas: HashMap::new(),
            song_drag: vec![],
            own: None,
            files: Files::new(),
            home: if demo { vec![] } else { load("home.json").unwrap_or_default() },
            tiles: if demo { vec![] } else { load("browse.json").unwrap_or_default() },
            home_asked: None,
            play_soon: None,
            p: Player {
                cur: None,
                playing: false,
                anchor: 0,
                at: Instant::now(),
                slew: 0.0,
                list: set.last.clone(),
                order: vec![],
                idx: 0,
                queue: set.queue.iter().cloned().collect(),
                ctx: set.last_ctx.clone(),
                loaded: false,
                misses: 0,
                more_after: 0,
            },
            lib_filter: 0,
            lib_find: Field::default(),
            list_find: Field::default(),
            list_of: String::new(),
            shown: None,
            search_tab: 0,
            expanded: HashSet::new(),
            pics_asked: HashSet::new(),
            lyrics: HashMap::new(),
            lyrics_asked: HashSet::new(),
            acts: vec![],
            signed_in: false,
            need_login: false,
            waiting_login: false,
            maximized: false,
            full: false,
            mini: false,
            mute: 0.0,
            demo,
            player: Status::Working("Starting the player"),
            running: false,
            soon: false,
            key: Field::default(),
            typed_at: None,
            now: unix_now(),
            tx,
            set,
            dirty_set: false,
            win: vec![],
            art: None,
        };
        app.apply_pins();
        // back to the song from last time, paused where it was
        if let Some(t) = app.p.list.get(app.set.last_at).cloned() {
            app.p.arrange(app.set.last_at, app.set.shuffle, seed());
            app.p.cur = Some(t);
            app.p.set_pos(app.set.last_ms);
        }
        app
    }

    /// Whether something by this artist is to be blurred.
    pub fn is_slop(&self, artist: &str) -> bool {
        self.set.slop && (self.ai_page || crate::extras::is_ai(&self.ai, artist))
    }

    pub fn slop_song(&self, t: &Track) -> bool {
        t.artists.iter().any(|a| self.is_slop(&a.uri))
    }

    pub fn send(&self, c: Cmd) {
        (self.tx)(c)
    }

    pub fn route(&self) -> &Route {
        &self.history[self.here]
    }

    // ---------- news from the backend ----------

    pub fn on(&mut self, ev: Ev, ui: &mut Ui) {
        match ev {
            Ev::NeedLogin => (self.need_login, self.waiting_login) = (true, false),
            Ev::Ready(user) => {
                (self.signed_in, self.need_login, self.waiting_login) = (true, false, false);
                self.lib.user = user;
                self.send(Cmd::Volume(self.set.volume));
                self.send(Cmd::Home);
                if self.set.slop {
                    self.send(Cmd::Slop);
                }
                self.home_asked = Some(Instant::now());
                self.send(Cmd::Browse);
                self.send(Cmd::Jam(false));
                if let Some(t) = self.p.cur.clone()
                    && self.lyrics_asked.insert(t.uri.clone())
                {
                    self.send(Cmd::Art(t.uri.clone(), t.cover.clone()));
                    self.send(Cmd::Lyrics(t)); // for the song left over from last time
                }
                // the page on screen may have been opened before the connection was up
                self.asked.clear();
                self.failed.clear();
                self.pics_asked.clear();
                if let Route::Page(u) = self.route().clone() {
                    self.fetch(&u);
                }
            }
            Ev::Library(l) => {
                self.liked = l.liked.iter().cloned().collect();
                // the first few playlists are the likeliest to be opened: have them ready
                for i in l.items.iter().take(12) {
                    self.fetch(&i.uri);
                }
                // and the account's own ones, which say what a song is already in
                // shortcut: the first 100, ask for the rest in one go once somebody has more
                for i in l.items.iter().filter(|i| i.mine && i.kind == Kind::Playlist).take(100) {
                    if !self.pages.contains_key(&i.uri) {
                        self.fetch(&i.uri);
                    }
                }
                if self.set.local_on && !self.pages.contains_key(LOCAL) {
                    self.fetch(LOCAL);
                }
                self.own = None;
                self.lib = l;
                self.apply_pins();
            }
            Ev::Home(h) => self.home = h,
            Ev::Browse(t) => self.tiles = t,
            Ev::Credits(uri, c) => drop(self.credits.insert(uri, c)),
            Ev::Friends(f) => self.friends = Some(f),
            // an older timer may still be running, only the time that counts now decides
            Ev::Sleep if self.sleep.is_some_and(|t| t <= Instant::now()) => {
                self.sleep = None;
                if self.p.playing {
                    self.acts.push(Act::Toggle);
                }
            }
            Ev::Sleep => {}
            Ev::Open(uri) => self.acts.push(Act::Go(Route::Page(uri))),
            Ev::Jam(j) => {
                if self.jam.is_some() && j.is_none() {
                    self.say("The Jam is over, so its link stopped working. Start a new one to get a fresh link.");
                }
                self.jam = j;
            }
            Ev::Update(n, step) => {
                if step == Step::Out && self.news.as_ref().is_some_and(|x| x.0 == n || matches!(x.1, Step::Getting | Step::Ready)) {
                    return; // already on it, or one is waiting for the restart
                }
                if step == Step::Out && self.set.auto_update {
                    self.send(Cmd::Update(n.clone()));
                }
                self.restart_soon &= step != Step::Failed;
                self.news = Some((n, step));
            }
            Ev::Added(uri) => {
                // only in company: alone, whatever turns up there is a leftover of Rustify's own
                let known = self.is_cur(&uri) || self.p.queue.iter().any(|t| t.uri == uri) || self.p.peek(self.set.repeat).is_some_and(|t| t.uri == uri);
                if !known && self.jam.as_ref().is_some_and(|j| j.people.len() > 1) {
                    self.send(Cmd::Added(uri));
                }
            }
            Ev::Queued(t) => {
                self.say(&format!("{} joined the queue", t.title));
                self.p.queue.push_back(t);
            }
            Ev::Imported(p) => {
                if let Some(v) = p.volume {
                    self.acts.push(Act::Volume(v));
                }
                let was = (self.set.leveling, self.set.crossfade);
                if let Some(on) = p.leveled
                    && on != (self.set.leveling > 0)
                {
                    self.set.leveling = if on { 2 } else { 0 };
                }
                self.set.crossfade = p.crossfade.unwrap_or(self.set.crossfade);
                if was != (self.set.leveling, self.set.crossfade) {
                    self.acts.push(Act::Tune);
                }
                let folders = p.folders.len();
                if folders > 0 {
                    for f in p.folders {
                        if !self.set.folders.iter().any(|x| x.trim_end_matches('\\').eq_ignore_ascii_case(f.trim_end_matches('\\'))) {
                            self.set.folders.push(f);
                        }
                    }
                    self.set.local_on = true;
                    self.acts.push(Act::Rescan);
                }
                if let Some(on) = p.startup
                    && on != self.set.startup
                {
                    self.acts.push(Act::Startup(on));
                }
                let n = self.lib.items.iter().filter(|i| i.pinned).count();
                let files = match folders {
                    0 => String::new(),
                    1 => ", a folder of local files".into(),
                    n => format!(", {n} folders of local files"),
                };
                self.say(&format!("Imported your library, {n} pins{files} and your sound settings"));
            }
            Ev::Folder(f) => {
                if !self.set.folders.contains(&f) {
                    self.set.folders.push(f);
                    self.acts.push(Act::Rescan);
                }
            }
            Ev::Page(mut p) => {
                let uri = match &p {
                    Page::List(l) => l.uri.clone(),
                    Page::Artist(a) => a.uri.clone(),
                    Page::Shelves(n, _) => n.uri.clone(),
                };
                self.failed.remove(&uri);
                let play = self.play_soon.as_ref() == Some(&uri) && self.play_soon.take().is_some();
                if let Page::List(l) = &p
                    && let Some(i) = self.lib.items.iter_mut().find(|i| i.uri == uri && i.cover.is_empty())
                {
                    i.cover = l.cover.clone();
                }
                (self.own, self.shown) = (None, None);
                if let Page::List(l) = &mut p {
                    if uri == LOCAL {
                        self.files = by_title(&l.tracks);
                        // playlists that were opened before their files were found
                        for p in self.pages.values_mut() {
                            if let Page::List(l) = p {
                                place(&self.files, l);
                            }
                        }
                    }
                    place(&self.files, l);
                }
                self.pages.insert(uri.clone(), p);
                if play {
                    self.acts.push(Act::PlayList(uri));
                }
            }
            Ev::NoPage(uri) => {
                self.failed.insert(uri);
            }
            Ev::Suggest(uri, t) => drop(self.ideas.insert(uri, t)),
            Ev::Found(q, f) => {
                self.found.insert(q, f);
            }
            Ev::Playing(uri, ms) => {
                if self.is_cur(&uri) {
                    self.p.hear(ms);
                    self.p.playing = true;
                    self.p.misses = 0;
                }
            }
            Ev::Paused(uri, ms) => {
                if self.is_cur(&uri) {
                    self.p.playing = false;
                    self.p.set_pos(ms);
                }
            }
            Ev::Ended(uri) => {
                if self.is_cur(&uri) {
                    self.next(true);
                }
            }
            Ev::Advanced(uri) => {
                // it already plays, so only the screen has to follow; if the queue changed meanwhile, that wins
                if self.set.repeat != 2 && self.p.peek(self.set.repeat).is_some_and(|t| t.uri == uri) {
                    self.running = true;
                }
                self.next(true);
                self.running = false;
            }
            Ev::Outside(uri) => {
                // a friend's song from the shared queue: the list goes on after it
                if let Some(t) = self.p.queue.iter().position(|t| t.uri == uri).and_then(|i| self.p.queue.remove(i)) {
                    self.running = true;
                    self.start(t, 0);
                    self.running = false;
                } else {
                    self.send(Cmd::Outside(uri, true));
                }
            }
            Ev::Here(t, running) => {
                self.running = running;
                self.play_from(vec![t], 0, Named::default());
                self.running = false;
            }
            Ev::Player(s) => {
                if s == Status::Ready {
                    self.send(Cmd::Volume(self.set.volume));
                    if self.player != s && *self.route() == Route::Setup {
                        self.say("All set, music plays through Rustify now");
                        self.acts.push(Act::Go(Route::Home));
                    }
                } else if self.player == Status::Ready && !self.p.cur.as_ref().is_some_and(|t| is_local(&t.uri)) {
                    // it stopped or restarts; the song goes on from here once it's back
                    self.soon = self.p.playing && matches!(s, Status::Working(_));
                    self.p.set_pos(self.p.pos());
                    (self.p.playing, self.p.loaded) = (false, false);
                }
                let go = s == Status::Ready && std::mem::take(&mut self.soon);
                self.player = s;
                if go && let Some(t) = self.p.cur.clone() {
                    self.start(t, self.p.pos());
                }
            }
            Ev::Soon => {
                if let Some(t) = if self.set.repeat == 2 { self.p.cur.clone() } else { self.p.peek(self.set.repeat) } {
                    self.send(Cmd::Preload(t.uri.clone()));
                }
            }
            Ev::Missing(uri) => {
                if self.is_cur(&uri) {
                    self.say("This song isn't available, skipping it");
                    self.p.misses += 1;
                    if self.p.misses < 5 { self.next(true) } else { self.p.playing = false }
                }
            }
            Ev::More(ctx, mut t) => {
                t.retain(|t| self.set.allows(t));
                if self.p.ctx.uri == ctx && !t.is_empty() {
                    let n = self.p.list.len();
                    self.p.order.extend(n..n + t.len());
                    self.p.list.extend(t);
                }
            }
            Ev::Pic(pic, px, pixels) => {
                // one that failed isn't asked for again until the next connection
                if let Some((pixels, tint)) = pixels {
                    self.pics_asked.remove(&pic_key(&pic, px));
                    if let Some(t) = tint {
                        self.tints.insert(pic.clone(), t);
                    }
                    ui.g.add_pic(&pic_key(&pic, px), &pixels);
                }
            }
            Ev::Lyrics(uri, l) => {
                if l.is_empty() {
                    self.lyrics_asked.remove(&uri); // perhaps only the connection was gone: ask again next time
                }
                self.lyrics.insert(uri, Arc::new(l));
            }
            Ev::Slop(l) => self.ai = l,
            Ev::Quality(tier, bits) => self.quality = (tier, bits),
            Ev::Film(uri, f) => {
                if self.p.cur.as_ref().is_some_and(|t| t.uri == uri) {
                    self.film.next = Some((uri, f));
                }
            }
            Ev::Art(uri, bytes) => self.art = Some((uri, bytes)),
            Ev::Say(s) => self.say(&s),
            Ev::History(s) => {
                self.stats.take_over(*s);
                self.send(Cmd::SaveStats(Box::new(self.stats.clone())));
                self.say("These are your real numbers now");
            }
            Ev::Plays(older, new) => {
                self.stats.played(older, new, crate::stats::local_day);
                self.send(Cmd::SaveStats(Box::new(self.stats.clone())));
            }
            Ev::Account(a) => self.account = Some(a),
            Ev::Silent => self.silent = true,
            Ev::Soloist(_) | Ev::Quiet => {} // the backend keeps those
        }
    }

    pub fn is_cur(&self, uri: &str) -> bool {
        self.p.cur.as_ref().is_some_and(|t| t.uri == uri)
    }

    pub fn say(&mut self, s: &str) {
        self.toast = Some((s.to_owned(), Instant::now()));
    }

    /// Gets a page ready. Shows what's in memory at once and quietly refreshes it when it's older than ten minutes.
    pub fn fetch(&mut self, uri: &str) {
        if uri.is_empty() {
            return; // names in some lists come without an address
        }
        // one that failed is asked for again after a moment, not with every frame that shows it
        let keep = if self.failed.contains(uri) { 5 } else { 600 };
        if self.asked.get(uri).is_some_and(|t| t.elapsed().as_secs() < keep) {
            return;
        }
        self.asked.insert(uri.to_owned(), Instant::now());
        if uri == LOCAL {
            return self.send(Cmd::Scan(self.set.folders.clone()));
        }
        self.send(Cmd::Open(uri.to_owned()));
    }

    /// Looks what friends listen to, once a minute while someone's looking.
    pub fn fetch_friends(&mut self) {
        if self.signed_in && self.friends_asked.is_none_or(|t| t.elapsed().as_secs() >= 60) {
            self.friends_asked = Some(Instant::now());
            self.send(Cmd::Friends);
        }
    }

    /// Songs that fit one's own playlist, once someone has scrolled down to them.
    pub fn fetch_ideas(&mut self, l: &List) {
        if self.signed_in && !self.ideas.contains_key(&l.uri) {
            self.ideas.insert(l.uri.clone(), vec![]);
            self.send(Cmd::Suggest(l.uri.clone(), l.tracks.iter().map(|t| t.uri.clone()).collect()));
        }
    }

    /// Who made a song, for the panel beside it. Asked for once, and nobody is bothered when it fails.
    pub fn fetch_credits(&mut self, uri: &str) {
        if self.signed_in && !is_local(uri) && self.credits_asked.insert(uri.to_owned()) {
            self.send(Cmd::Credits(uri.to_owned(), true));
        }
    }

    pub fn want_pics(&mut self, ui: &mut Ui) {
        for (pic, px) in std::mem::take(&mut ui.want) {
            if self.pics_asked.insert(pic_key(&pic, px)) {
                self.send(Cmd::Pic(pic, px));
            }
        }
    }

    // ---------- playing ----------

    fn start(&mut self, t: Arc<Track>, ms: u32) {
        let blend = std::mem::take(&mut self.blend);
        if !self.running {
            if self.player != Status::Ready && !self.demo && !is_local(&t.uri) {
                self.p.cur = Some(t);
                self.p.set_pos(ms);
                (self.p.playing, self.p.loaded) = (false, false);
                if matches!(self.player, Status::Working(_)) {
                    self.soon = true;
                } else {
                    self.acts.push(Act::Go(Route::Setup));
                }
                return;
            }
            self.send(Cmd::Play(t.uri.clone(), ms, blend));
        }
        self.send(Cmd::Art(t.uri.clone(), t.cover.clone()));
        self.p.cur = Some(t.clone());
        self.p.set_pos(ms);
        self.p.playing = true; // the bar reacts at once; the audio engine corrects the time when sound starts
        self.p.loaded = true;
        self.dirty_set = true;
        let next = self.p.peek(self.set.repeat);
        for t in [Some(t), next.clone()].into_iter().flatten() {
            if self.lyrics_asked.insert(t.uri.clone()) {
                self.send(Cmd::Lyrics(t));
            }
        }
        // the list is almost over: similar songs follow, as in Spotify
        if self.set.autoplay && self.set.repeat == 0 && !is_local(&self.p.ctx.uri) && self.p.ctx.uri != LOCAL && self.p.idx + 2 >= self.p.order.len() && self.p.more_after != self.p.list.len() {
            self.p.more_after = self.p.list.len();
            let recent = self.p.list.iter().rev().filter(|t| !is_local(&t.uri)).take(50).map(|t| t.uri.clone()).collect();
            self.send(Cmd::More(self.p.ctx.uri.clone(), recent));
        }
        if let Some(n) = next {
            for px in [64, 160, 640] {
                if self.pics_asked.insert(pic_key(&n.cover, px)) {
                    self.send(Cmd::Pic(n.cover.clone(), px)); // the next cover is ready before the song changes
                }
            }
        }
    }

    fn next(&mut self, auto: bool) {
        self.blend = auto; // only a song that follows by itself blends in
        if auto && self.set.repeat == 2 {
            if let Some(t) = self.p.cur.clone() {
                self.start(t, 0);
            }
            return;
        }
        if let Some(t) = self.p.queue.pop_front() {
            return self.start(t, 0);
        }
        if self.p.idx + 1 < self.p.order.len() {
            self.p.idx += 1;
        } else if self.set.repeat >= 1 && !self.p.order.is_empty() {
            self.p.idx = 0;
        } else {
            self.blend = false;
            self.p.playing = false;
            self.p.set_pos(0);
            self.p.loaded = false;
            self.send(Cmd::Pause);
            return;
        }
        let t = self.p.list[self.p.order[self.p.idx]].clone();
        self.start(t, 0);
    }

    fn play_from(&mut self, mut tracks: Vec<Arc<Track>>, at: usize, ctx: Named) {
        let Some(t) = tracks.get(at).cloned() else { return };
        if is_gone(&t.uri) {
            return self.say("That file isn't in your folders for local files");
        }
        if !self.set.allows(&t) {
            return self.say("Explicit songs are turned off in Settings");
        }
        let fits = |t: &Arc<Track>| !is_gone(&t.uri) && self.set.allows(t);
        let at = tracks[..at].iter().filter(|t| fits(t)).count();
        tracks.retain(fits);
        self.p.list = tracks;
        self.p.more_after = 0;
        self.p.arrange(at, self.set.shuffle, seed());
        self.set.recent.retain(|u| *u != ctx.uri);
        if !ctx.uri.is_empty() {
            self.set.recent.insert(0, ctx.uri.clone());
            self.set.recent.truncate(30);
        }
        self.p.ctx = ctx;
        self.start(t, 0);
    }

    pub fn tracks_of(&self, uri: &str) -> Option<(Vec<Arc<Track>>, Named)> {
        match self.pages.get(uri)? {
            Page::List(l) => Some((sorted(&l.tracks, self.sort_of(uri)).into_iter().filter(|t| !is_gone(&t.uri)).collect(), Named { name: l.title.clone(), uri: uri.into() })),
            Page::Artist(a) => Some((a.top.clone(), Named { name: a.name.clone(), uri: uri.into() })),
            Page::Shelves(..) => None,
        }
    }

    pub fn sort_of(&self, uri: &str) -> Sort {
        self.set.sorts.get(uri).copied().unwrap_or_default()
    }

    /// The songs of the open playlist, searched and sorted as asked for.
    pub fn shown(&mut self, l: &List) -> Arc<Vec<Arc<Track>>> {
        if self.list_of != l.uri {
            (self.list_of, self.list_find) = (l.uri.clone(), Field::default());
        }
        let (find, sort, n) = (self.list_find.text.trim().to_lowercase(), self.sort_of(&l.uri), l.tracks.len());
        if let Some(s) = &self.shown
            && (&s.0, s.1, &s.2, s.3) == (&l.uri, n, &find, sort)
        {
            return s.4.clone();
        }
        let mut v = sorted(&l.tracks, sort);
        if !find.is_empty() {
            v.retain(|t| [&t.title, &t.album.name, &t.artist_line()].iter().any(|s| s.to_lowercase().contains(&find)));
        }
        let v = Arc::new(v);
        self.shown = Some((l.uri.clone(), n, find, sort, v.clone()));
        v
    }

    /// In Liked Songs or in one of the account's own playlists.
    pub fn saved(&mut self, uri: &str) -> bool {
        if self.liked.contains(uri) {
            return true;
        }
        let (lib, pages) = (&self.lib, &self.pages);
        let own = self.own.get_or_insert_with(|| {
            let lists = lib.items.iter().filter(|i| i.mine && i.kind == Kind::Playlist).filter_map(|i| pages.get(&i.uri));
            lists.flat_map(|p| if let Page::List(l) = p { &l.tracks[..] } else { &[] }).map(|t| t.uri.clone()).collect()
        });
        own.contains(uri)
    }

    // ---------- what clicks do ----------

    pub fn run(&mut self, ui: &mut Ui) {
        for a in std::mem::take(&mut self.acts) {
            self.act(a, ui);
        }
        if self.stats.tick(&self.p) && !self.demo {
            self.send(Cmd::SaveStats(Box::new(self.stats.clone())));
        }
        if let Some(t) = self.typed_at {
            // ask while typing, but not for every letter
            if t.elapsed().as_millis() >= 60 {
                self.typed_at = None;
                let q = self.field.text.trim().to_lowercase();
                if !q.is_empty() && !self.found.contains_key(&q) {
                    self.send(Cmd::Search(q));
                }
            } else {
                ui.more = true;
            }
        }
        // people come and go: look more often while the window about it is open
        if self.jam.is_some() {
            let open = matches!(self.sheet, Some(Sheet::Jam));
            if self.jam_seen.elapsed().as_secs() >= if open { 4 } else { 60 } {
                self.jam_seen = Instant::now();
                self.send(Cmd::Jam(false));
            }
            if open {
                ui.wake_in(4.0);
            }
        }
        if self.dirty_set {
            self.dirty_set = false;
            self.store();
        }
        self.want_pics(ui);
    }

    pub fn typed(&mut self) {
        self.typed_at = Some(Instant::now());
        self.pick = 0;
    }

    /// Settings are written by a worker, so saving can't hold up a frame.
    pub fn store(&mut self) {
        if self.demo || self.handed {
            return;
        }
        self.gather();
        self.send(Cmd::Save(Box::new(self.set.clone()), self.tints.clone()));
    }

    /// Puts what's playing into the settings, so it's there again next time.
    pub fn gather(&mut self) {
        self.set.last = self.p.list.clone();
        self.set.last_at = self.p.order.get(self.p.idx).copied().unwrap_or(0);
        self.set.last_ms = self.p.pos();
        self.set.last_ctx = self.p.ctx.clone();
        self.set.queue = self.p.queue.iter().cloned().collect();
    }

    /// Something in the settings changed: keep it.
    pub fn changed(&mut self) {
        self.dirty_set = true;
    }

    fn go(&mut self, r: Route, ui: &mut Ui) {
        (self.sheet, self.drop_open) = (None, false);
        if r == Route::Home && self.home_asked.is_some_and(|t| t.elapsed().as_secs() > 900) {
            self.home_asked = Some(Instant::now());
            self.send(Cmd::Home); // what's on it changes over the day
        }
        self.field.focus = false;
        if let Route::Page(u) = &r {
            self.fetch(u);
        }
        if r == Route::Account && self.signed_in {
            self.send(Cmd::Account);
        }
        if let Route::Search(q) = &r
            && !self.found.contains_key(q)
        {
            self.send(Cmd::Search(q.clone()));
        }
        if *self.route() == r {
            return;
        }
        self.history.truncate(self.here + 1);
        self.history.push(r);
        self.here += 1;
        ui.scroll_to(id(("main", self.here)), 0.0);
    }

    pub fn act(&mut self, a: Act, ui: &mut Ui) {
        self.menu = None;
        match a {
            Act::Go(Route::Lyrics) if !self.set.classic => (self.stage, self.set.stage) = (true, 1),
            Act::Go(r) => {
                self.stage = false;
                self.go(r, ui)
            }
            Act::Back if self.stage => self.stage = false,
            Act::Back => self.here = self.here.saturating_sub(1),
            Act::Forward => self.here = (self.here + 1).min(self.history.len() - 1),
            Act::PlayList(uri) => {
                if self.p.ctx.uri == uri && self.p.cur.is_some() {
                    return self.act(Act::Toggle, ui);
                }
                match self.tracks_of(&uri).map(|(t, c)| (t.into_iter().filter(|t| self.set.allows(t)).collect::<Vec<_>>(), c)) {
                    Some((t, ctx)) if !t.is_empty() => {
                        let at = if self.set.shuffle { (seed() % t.len() as u64) as usize } else { 0 };
                        self.play_from(t, at, ctx)
                    }
                    _ => {
                        self.asked.remove(&uri);
                        self.play_soon = Some(uri.clone()); // it starts the moment it's here
                        self.fetch(&uri);
                    }
                }
            }
            Act::PlayFrom { tracks, at, ctx } => self.play_from(tracks, at, ctx),
            Act::Toggle => {
                let Some(t) = self.p.cur.clone() else { return };
                let pos = self.p.pos();
                if self.p.playing {
                    self.send(Cmd::Pause);
                    self.p.set_pos(pos);
                    self.p.playing = false;
                    self.dirty_set = true;
                } else if self.p.loaded {
                    self.send(Cmd::Resume);
                    self.p.set_pos(pos);
                    self.p.playing = true;
                } else {
                    self.start(t, pos);
                }
            }
            Act::Next => self.next(false),
            Act::Prev => {
                if self.p.pos() > 3000 || self.p.idx == 0 {
                    return self.act(Act::Seek(0), ui);
                }
                self.p.idx -= 1;
                let t = self.p.list[self.p.order[self.p.idx]].clone();
                self.start(t, 0);
            }
            Act::Seek(ms) => {
                self.p.set_pos(ms);
                if self.p.loaded {
                    self.send(Cmd::Seek(ms));
                }
            }
            Act::Font(words, name) => {
                *(if words { &mut self.set.lyrics_font } else { &mut self.set.font }) = name;
                self.changed();
            }
            Act::Volume(v) => {
                let v = v.clamp(0.0, self.set.loudest());
                self.set.volume = v;
                self.dirty_set = !ui.i.down;
                self.send(Cmd::Volume(v));
            }
            Act::Mute => {
                let v = if self.set.volume > 0.0 { std::mem::replace(&mut self.mute, self.set.volume) * 0.0 } else { self.mute.max(0.05) };
                self.act(Act::Volume(v), ui);
            }
            Act::Shuffle => {
                self.set.shuffle = !self.set.shuffle;
                let cur = self.p.order.get(self.p.idx).copied().unwrap_or(0);
                self.p.arrange(cur, self.set.shuffle, seed());
                self.dirty_set = true;
            }
            Act::Repeat => {
                self.set.repeat = (self.set.repeat + 1) % 3;
                self.dirty_set = true;
            }
            Act::Like(t) => {
                let on = !self.liked.contains(&t.uri);
                self.like(&[t], on);
            }
            Act::LikeAll(t, on) => self.like(&t, on),
            Act::SelectAll => {
                if let Route::Page(uri) = self.route().clone()
                    && let Some(Page::List(l)) = self.pages.get(&uri).cloned()
                {
                    self.sel = Sel { ctx: uri, here: self.here, songs: self.shown(&l).to_vec(), from: None };
                }
            }
            Act::Queue(mut t) => {
                let n = t.len();
                t.retain(|t| self.set.allows(t));
                self.say(if t.len() < n { "Explicit songs are turned off in Settings" } else { "Added to queue" });
                self.p.queue.extend(t);
            }
            Act::QueueAll(uri) => match self.tracks_of(&uri) {
                Some((t, _)) if !t.is_empty() => {
                    self.p.queue.extend(t.into_iter().filter(|t| self.set.allows(t)));
                    self.say("Added to queue");
                }
                _ => {
                    self.fetch(&uri);
                    self.say("Still loading, try again in a second");
                }
            },
            Act::Pin(uri, on) => {
                // shortcut: Spotify takes these without keeping them, so they live in Rustify; send them once a way that sticks is known
                self.set.pins.insert(uri, on);
                self.dirty_set = true;
                self.apply_pins();
            }
            Act::Keep(uri, on) if uri.contains(":user:") => {
                if let Some(Page::Artist(a)) = self.pages.get_mut(&uri) {
                    (a.followed, a.followers) = (Some(on), if on { a.followers + 1 } else { a.followers.saturating_sub(1) });
                }
                self.send(Cmd::Keep(uri, on));
            }
            Act::Keep(uri, on) => {
                if !on {
                    self.lib.items.retain(|i| i.uri != uri);
                } else if !self.lib.items.iter().any(|i| i.uri == uri)
                    && let Some(i) = self.as_item(&uri)
                {
                    self.lib.items.insert(0, i);
                }
                self.own = None;
                self.say(if on { "Added to Your Library" } else { "Removed from Your Library" });
                self.send(Cmd::Keep(uri, on));
            }
            Act::AddTo(uri, t) => {
                self.own = None;
                if let Some(Page::List(l)) = self.pages.get_mut(&uri) {
                    l.tracks.extend(t.iter().map(|t| Arc::new(Track { added: unix_now(), ..(**t).clone() })));
                    l.total = l.tracks.len();
                }
                let name = self.lib.items.iter().find(|i| i.uri == uri).map_or("the playlist".to_owned(), |i| i.title.clone());
                self.say(&format!("Added to {name}"));
                self.send(Cmd::AddTo(uri, t.iter().map(|t| t.uri.clone()).collect()));
            }
            Act::TakeFrom(uri, t) => {
                (self.own, self.shown) = (None, None);
                let mut which: Vec<(String, usize)> = t.iter().map(|t| (t.uri.clone(), 0)).collect();
                if let Some(Page::List(l)) = self.pages.get_mut(&uri) {
                    // a song can be in there more than once: the chosen copy goes
                    let at: Vec<usize> = t.iter().filter_map(|t| l.tracks.iter().position(|x| Arc::ptr_eq(x, t)).or_else(|| l.tracks.iter().position(|x| x.uri == t.uri))).collect();
                    if at.len() == t.len() {
                        which = at.iter().map(|&i| (l.tracks[i].uri.clone(), l.tracks[..i].iter().filter(|x| x.uri == l.tracks[i].uri).count())).collect();
                    }
                    let mut i = 0;
                    l.tracks.retain(|_| (!at.contains(&i), i += 1).0);
                    l.total = l.tracks.len();
                }
                self.sel = Sel::default();
                self.say("Removed from the playlist");
                self.send(Cmd::TakeFrom(uri, which));
            }
            Act::Fold(uri) => {
                if self.set.open.contains(&uri) { self.set.open.retain(|u| *u != uri) } else { self.set.open.push(uri) }
                self.dirty_set = true;
            }
            Act::Folder(e) => {
                // shown at once; the account's own list follows
                self.sheet = None;
                let items = &mut self.lib.items;
                match &e {
                    FolderEdit::New(f, name, first) => {
                        items.push(LibItem { uri: f.clone(), title: name.clone(), kind: Kind::Folder, owner: if first.is_some() { "1 playlist" } else { "0 playlists" }.into(), added: unix_now(), ..Default::default() });
                        for i in items.iter_mut().filter(|i| Some(&i.uri) == first.as_ref()) {
                            i.within = f.clone();
                        }
                        self.set.open.push(f.clone());
                        self.dirty_set = true;
                    }
                    FolderEdit::Put(uri, f) => {
                        for i in items.iter_mut().filter(|i| i.uri == *uri) {
                            i.within = f.clone();
                        }
                    }
                    FolderEdit::Rename(f, name) => {
                        for i in items.iter_mut().filter(|i| i.uri == *f) {
                            i.title = name.clone();
                        }
                    }
                    FolderEdit::Drop(f) => {
                        let up = items.iter().find(|i| i.uri == *f).map_or(String::new(), |i| i.within.clone());
                        items.retain(|i| i.uri != *f);
                        for i in items.iter_mut().filter(|i| i.within == *f) {
                            i.within = up.clone();
                        }
                    }
                }
                self.send(Cmd::Folder(e));
            }
            Act::Create(name, t) => {
                self.sheet = None;
                self.send(Cmd::Create(name, t.iter().map(|t| t.uri.clone()).collect()));
            }
            Act::Describe(uri, name, desc) => {
                self.sheet = None;
                for i in self.lib.items.iter_mut().filter(|i| i.uri == uri) {
                    i.title = name.clone();
                }
                if let Some(Page::List(l)) = self.pages.get_mut(&uri) {
                    (l.title, l.desc) = (name.clone(), desc.clone());
                }
                self.send(Cmd::Describe(uri, name, desc));
            }
            Act::Radio(uri) => self.send(Cmd::Radio(uri)),
            Act::PlayUri(uri) => self.send(Cmd::Outside(uri, false)),
            Act::Public(uri, on) => {
                for i in self.lib.items.iter_mut().filter(|i| i.uri == uri) {
                    i.public = on;
                }
                self.say(if on { "Everyone can see this playlist on your profile" } else { "Removed from your profile" });
                self.send(Cmd::Public(uri, on));
            }
            Act::SortList(uri, s) => {
                if s.0 == 0 { self.set.sorts.remove(&uri) } else { self.set.sorts.insert(uri, s) };
                self.dirty_set = true;
            }
            Act::Open(_) if ui.by().is_some() && ui.by() == self.shut => {}
            Act::Open(sheet) => {
                self.sheet_by = ui.by();
                (self.box_a, self.box_b) = Default::default();
                match &sheet {
                    Sheet::Rename(uri) => {
                        if let Some(Page::List(l)) = self.pages.get(uri) {
                            self.box_a.set(&l.title);
                            self.box_b.set(&l.desc);
                        } else if let Some(i) = self.lib.items.iter().find(|i| i.uri == *uri) {
                            self.box_a.set(&i.title);
                        }
                    }
                    Sheet::RenameFolder(f) => {
                        if let Some(i) = self.lib.items.iter().find(|i| i.uri == *f) {
                            self.box_a.set(&i.title);
                        }
                    }
                    Sheet::Credits(t) => self.send(Cmd::Credits(t.uri.clone(), false)),
                    _ => {}
                }
                self.unfocus();
                self.box_a.focus = matches!(sheet, Sheet::Pick(..) | Sheet::New(_) | Sheet::Rename(_) | Sheet::Folder(_) | Sheet::RenameFolder(_));
                (self.sheet, self.sheet_new) = (Some(sheet), true);
            }
            Act::Close => {
                self.shut = self.sheet_by.take();
                self.sheet = None;
            }
            Act::Jam(start) => {
                self.send(Cmd::Jam(start));
                self.act(Act::Open(Sheet::Jam), ui);
            }
            Act::EndJam => {
                if let Some(j) = self.jam.take() {
                    self.send(Cmd::EndJam(j.id, j.mine));
                }
            }
            Act::JoinJam(link) => {
                self.say("Joining");
                self.send(Cmd::JoinJam(link));
            }
            Act::Tune => {
                self.dirty_set = true;
                self.send(Cmd::Tune(self.set.tune()));
            }
            Act::Update => {
                if let Some((n, _)) = &self.news {
                    self.send(Cmd::Update(n.clone()));
                    self.restart_soon = true;
                }
            }
            Act::Restart => self.restart_soon = true,
            Act::Later => {
                if let Some((n, _)) = &self.news {
                    self.set.skip = n.version.clone();
                    self.dirty_set = true;
                }
            }
            Act::Eq => {
                self.dirty_set = !ui.i.down;
                self.send(Cmd::Eq(self.set.eq()));
            }
            Act::AddFolder => self.send(Cmd::PickFolder),
            Act::History => self.send(Cmd::History),
            Act::DropFolder(i) => {
                if i < self.set.folders.len() {
                    self.set.folders.remove(i);
                    self.act(Act::Rescan, ui);
                }
            }
            Act::Rescan => {
                self.dirty_set = true;
                self.asked.remove(LOCAL);
                self.fetch(LOCAL);
            }
            Act::Startup(on) => {
                self.set.startup = on;
                self.dirty_set = true;
                self.send(Cmd::Startup(on));
            }
            Act::ClearCache => {
                self.send(Cmd::ClearCache);
                self.say("Saved covers were deleted");
            }
            Act::Import => {
                self.set.pins.clear(); // Spotify's own pins again
                self.dirty_set = true;
                self.send(Cmd::Import);
                self.say("Importing from Spotify");
            }
            Act::Curve(db) => {
                (self.set.eq, self.set.eq_on) = (db, true);
                self.act(Act::Eq, ui);
            }
            Act::Line => {}
            Act::Unqueue(i) => drop(self.p.queue.remove(i)),
            Act::PlayQueued(i) => {
                self.p.queue.drain(..i.min(self.p.queue.len()));
                self.next(false);
            }
            Act::MoveQueue(from, to) => {
                if let Some(t) = self.p.queue.remove(from) {
                    self.p.queue.insert((if to > from { to - 1 } else { to }).min(self.p.queue.len()), t);
                }
            }
            Act::ClearQueue => {
                self.p.queue.clear();
                self.say("Queue cleared");
            }
            Act::Retry(uri) => {
                self.failed.remove(&uri);
                self.asked.remove(&uri);
                self.fetch(&uri);
            }
            Act::Refresh(uri) => {
                let left = self.ideas.get_mut(&uri).map_or(0, |v| {
                    v.drain(..v.len().min(IDEAS));
                    v.len()
                });
                if left < IDEAS {
                    self.ideas.remove(&uri);
                }
            }
            Act::JumpQueue(i) => {
                self.p.idx = i.min(self.p.order.len().saturating_sub(1));
                let t = self.p.list[self.p.order[self.p.idx]].clone();
                self.start(t, 0);
            }
            Act::Login => {
                self.waiting_login = true;
                self.send(Cmd::Login);
            }
            Act::SetUp => {
                let key = std::mem::take(&mut self.key).text;
                self.send(Cmd::SetUp(key));
            }
            Act::Explicit => {
                self.set.explicit ^= true;
                let set = &self.set;
                self.p.queue.retain(|t| set.allows(t));
                // the rest of what's playing follows the new rule at once
                let (list, order, idx) = (&self.p.list, &mut self.p.order, self.p.idx);
                let mut n = 0;
                order.retain(|i| { n += 1; n <= idx + 1 || set.allows(&list[*i]) });
                self.dirty_set = true;
            }
            Act::ForgetKey => self.send(Cmd::ForgetKey),
            Act::Logout => {
                self.send(Cmd::Logout);
                self.p.playing = false;
                self.p.loaded = false;
                self.signed_in = false;
                self.need_login = true;
                self.lib = Library::default();
                self.liked.clear();
                self.pages.clear();
                self.own = None;
            }
            Act::Menu(..) if ui.by().is_some() && ui.by() == self.shut => {}
            Act::Menu(x, y, items) => {
                self.menu = Some(Menu { x, y, items, fresh: true, by: ui.by() });
                self.menu_was = None;
            }
            Act::Forget(uri) => {
                self.set.searches.retain(|c| c.uri != uri);
                self.dirty_set = true;
            }
            Act::ClearSearches => {
                self.set.searches.clear();
                self.dirty_set = true;
            }
            Act::Right(v) => {
                self.set.right = if self.set.right == v { 0 } else { v };
                self.dirty_set = true;
            }
            Act::Stage => self.stage = !self.stage && self.p.cur.is_some(),
            Act::Part(n) => {
                self.part = n;
                self.act(Act::Go(Route::Settings), ui);
                ui.scroll_to(id(("main", self.here)), 0.0);
            }
            Act::Beside(v) => {
                self.set.stage = v;
                self.dirty_set = true;
            }
            Act::Pulse(v) => {
                self.set.pulse = v;
                self.dirty_set = true;
            }
            Act::Classic(on) => {
                (self.set.classic, self.stage, self.part) = (on, false, 6); // the way back stays in sight
                if *self.route() == Route::Lyrics {
                    self.here = self.here.saturating_sub(1);
                }
                self.dirty_set = true;
            }
            Act::Sleep(min) => {
                self.sleep = (min > 0).then(|| Instant::now() + std::time::Duration::from_secs(min as u64 * 60));
                if min > 0 {
                    self.send(Cmd::Sleep(min as u64 * 60));
                }
                self.say(&if min > 0 { format!("The music pauses in {min} minutes") } else { "Sleep timer off".into() });
            }
            Act::LibOpen => {
                self.set.lib_open = !self.set.lib_open;
                self.dirty_set = true;
            }
            Act::Zoom(z) => {
                self.set.zoom = z.clamp(0.7, 2.0);
                self.dirty_set = true;
                self.win.push(a);
            }
            a @ (Act::Full | Act::Mini | Act::Quit | Act::Shut | Act::HandOver | Act::Minimize | Act::Maximize | Act::Copy(_) | Act::Web(_)) => self.win.push(a),
        }
    }

    fn like(&mut self, songs: &[Arc<Track>], on: bool) {
        let uris: Vec<String> = songs.iter().map(|t| t.uri.clone()).collect();
        if let Some(Page::List(l)) = self.pages.get_mut(LIKED) {
            l.tracks.retain(|x| !uris.contains(&x.uri));
            if on {
                l.tracks.splice(..0, songs.iter().map(|t| Arc::new(Track { added: unix_now(), ..(**t).clone() })));
            }
            l.total = l.tracks.len();
        }
        for u in &uris {
            if on { self.liked.insert(u.clone()) } else { self.liked.remove(u) };
        }
        self.send(Cmd::Like(uris, on));
        self.say(if on { "Added to Liked Songs" } else { "Removed from Liked Songs" });
    }

    /// No box has the keyboard.
    pub fn unfocus(&mut self) {
        for f in [&mut self.field, &mut self.lib_find, &mut self.list_find, &mut self.key, &mut self.box_a, &mut self.box_b] {
            f.focus = false;
        }
        self.drop_open = false;
    }

    /// A page as a row of the library, for adding it before the next refresh brings it.
    fn as_item(&self, uri: &str) -> Option<LibItem> {
        Some(match self.pages.get(uri)? {
            Page::List(l) => LibItem { uri: uri.into(), title: l.title.clone(), kind: l.kind, owner: l.owner.name.clone(), cover: l.cover.clone(), added: unix_now(), ..Default::default() },
            Page::Artist(a) => LibItem { uri: uri.into(), title: a.name.clone(), kind: Kind::Artist, cover: a.cover.clone(), added: unix_now(), ..Default::default() },
            Page::Shelves(..) => return None,
        })
    }

    fn apply_pins(&mut self) {
        for i in &mut self.lib.items {
            i.pinned = self.set.pins.get(&i.uri).copied().unwrap_or(i.pinned);
        }
    }

    pub fn kept(&self, uri: &str) -> bool {
        self.lib.items.iter().any(|i| i.uri == uri)
    }

    /// Keeps something opened from the search box in "Recent searches".
    pub fn remember(&mut self, c: Card) {
        self.set.searches.retain(|x| x.uri != c.uri);
        self.set.searches.insert(0, c);
        self.set.searches.truncate(12);
        self.dirty_set = true;
    }
}

/// Puts the files from this PC where a playlist mentions them.
fn place(files: &Files, l: &mut List) {
    for t in l.tracks.iter_mut().filter(|t| is_gone(&t.uri)) {
        if let Some(f) = found(files, t) {
            *t = f;
        }
    }
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn seed() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(n: usize) -> Player {
        let list = (0..n).map(|i| Arc::new(Track { uri: i.to_string(), ms: 1000, ..Default::default() })).collect();
        Player { cur: None, playing: false, anchor: 0, at: Instant::now(), slew: 0.0, list, order: vec![], idx: 0, queue: VecDeque::new(), ctx: Named::default(), loaded: false, misses: 0, more_after: 0 }
    }

    #[test]
    fn shuffle_plays_every_song_once_starting_with_the_chosen_one() {
        let mut p = player(50);
        p.arrange(7, true, 12345);
        assert_eq!((p.order[0], p.idx), (7, 0));
        let mut all = p.order.clone();
        all.sort();
        assert_eq!(all, (0..50).collect::<Vec<_>>());
        assert_ne!(p.order, (0..50).collect::<Vec<_>>());
        p.arrange(7, false, 1);
        assert_eq!((p.idx, p.upcoming(2)[0].1.uri.as_str()), (7, "8"));
    }

    #[test]
    fn songs_are_chosen_like_files() {
        let t: Vec<_> = (0..6).map(|_| Arc::new(Track::default())).collect();
        let mut s = Sel::default();
        let on = |s: &Sel| (0..6).filter(|i| s.has("l", &t[*i])).collect::<Vec<_>>();
        s.click("l", 0, &t, 1, false, false);
        s.click("l", 0, &t, 4, false, true);
        assert_eq!(on(&s), [1, 2, 3, 4]);
        s.click("l", 0, &t, 2, true, false);
        s.click("l", 0, &t, 5, true, false);
        assert_eq!(on(&s), [1, 3, 4, 5]);
        s.click("l", 0, &t, 0, true, false);
        assert!(s.sorted(&t).iter().zip([0, 1, 3, 4, 5]).all(|(a, b)| Arc::ptr_eq(a, &t[b])));
        s.click("other", 0, &t, 3, true, false);
        assert_eq!((on(&s).len(), s.songs.len()), (0, 1));
    }

    #[test]
    fn next_song_follows_queue_then_list_then_repeat() {
        let mut p = player(2);
        p.arrange(1, false, 1);
        assert!(p.peek(0).is_none());
        assert_eq!(p.peek(1).unwrap().uri, "0");
        p.queue.push_back(Arc::new(Track { uri: "q".into(), ..Default::default() }));
        assert_eq!(p.peek(0).unwrap().uri, "q");
        player(0).arrange(0, true, 1); // an empty list is fine
    }

    #[test]
    fn small_corrections_never_step_back() {
        let t = Arc::new(Track { ms: 100_000, ..Default::default() });
        let mut p = player(0);
        (p.cur, p.playing) = (Some(t), true);
        p.set_pos(10_000);
        let before = p.pos();
        p.hear(before - 200);
        let mut last = before;
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert!(p.pos() >= last);
            last = p.pos();
        }
        p.hear(50_000); // a jump is a jump
        assert!(p.pos() >= 50_000);
    }
}
