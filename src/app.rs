//! The app's state: what's open, what's playing, and what happens when something is clicked.
use crate::backend::{Cmd, Ev, Jam};
use crate::sound::{LOCAL, is_local};
use crate::model::*;
use crate::ui::{Field, Ui, id, pic_key};
use crate::player::Status;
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
    /// Getting Spotify's player running.
    Setup,
}

#[derive(Clone, Debug)]
pub enum Act {
    Go(Route),
    Back,
    Forward,
    PlayList(String),
    PlayFrom { tracks: Vec<Arc<Track>>, at: usize, ctx: Named },
    Toggle,
    Next,
    Prev,
    Seek(u32),
    Volume(f32),
    Mute,
    Shuffle,
    Repeat,
    Like(Arc<Track>),
    Queue(Arc<Track>),
    /// Everything in a playlist or album.
    QueueAll(String),
    Unqueue(usize),
    Pin(String, bool),
    Keep(String, bool),
    AddTo(String, Vec<Arc<Track>>),
    TakeFrom(String, Arc<Track>),
    Create(String, Vec<Arc<Track>>),
    Describe(String, String, String),
    Radio(String),
    Open(Sheet),
    Close,
    Jam(bool),
    EndJam,
    Leveling(u8),
    /// The equalizer was changed; it's in the settings already.
    Eq,
    AddFolder,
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
    Web(&'static str),
    Logout,
    Menu(f32, f32, Vec<(String, &'static str, Act)>),
    Forget(String),
    ClearSearches,
    Right(u8),
    LibOpen,
    Full,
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
    Delete(String, String),
    Credits(Arc<Track>),
    Jam,
}

pub struct Player {
    pub cur: Option<Arc<Track>>,
    pub playing: bool,
    anchor: u32,
    at: Instant,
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
        let run = if self.playing { self.at.elapsed().as_millis() as u32 } else { 0 };
        (self.anchor + run).min(self.cur.as_ref().map_or(0, |t| t.ms))
    }

    fn set_pos(&mut self, ms: u32) {
        self.anchor = ms;
        self.at = Instant::now();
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
    /// It opened in this very frame, so the click that opened it doesn't close it.
    pub sheet_new: bool,
    /// The two boxes such a window can have.
    pub box_a: Field,
    pub box_b: Field,
    pub credits: HashMap<String, Vec<(String, String)>>,
    pub jam: Option<Jam>,
    pub home: Vec<Shelf>,
    pub tiles: Vec<Tile>,
    home_asked: Option<Instant>,
    /// Play this as soon as it has arrived.
    play_soon: Option<String>,
    pub p: Player,
    pub lib_filter: u8,
    pub lib_find: Field,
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
    pub mute: f32,
    pub demo: bool,
    pub player: Status,
    /// The next song already plays: don't ask for it again.
    running: bool,
    /// Play was pressed before the player was up: starts as soon as it is.
    soon: bool,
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

pub const LIKED: &str = "spotify:collection:tracks";

impl App {
    pub fn new(tx: Box<dyn Fn(Cmd)>, demo: bool) -> App {
        let set: Settings = if demo { Settings::default() } else { load("settings.json").unwrap_or_default() };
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
            sheet_new: false,
            box_a: Field::default(),
            box_b: Field::default(),
            credits: HashMap::new(),
            jam: None,
            home: if demo { vec![] } else { load("home.json").unwrap_or_default() },
            tiles: if demo { vec![] } else { load("browse.json").unwrap_or_default() },
            home_asked: None,
            play_soon: None,
            p: Player {
                cur: None,
                playing: false,
                anchor: 0,
                at: Instant::now(),
                list: set.last.clone(),
                order: vec![],
                idx: 0,
                queue: VecDeque::new(),
                ctx: set.last_ctx.clone(),
                loaded: false,
                misses: 0,
                more_after: 0,
            },
            lib_filter: 0,
            lib_find: Field::default(),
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
                self.lib = l;
                self.apply_pins();
            }
            Ev::Home(h) => self.home = h,
            Ev::Browse(t) => self.tiles = t,
            Ev::Credits(uri, c) => drop(self.credits.insert(uri, c)),
            Ev::Open(uri) => self.acts.push(Act::Go(Route::Page(uri))),
            Ev::Jam(j) => self.jam = j,
            Ev::Imported(p) => {
                if let Some(v) = p.volume {
                    self.acts.push(Act::Volume(v));
                }
                if let Some(on) = p.leveled
                    && on != (self.set.leveling > 0)
                {
                    self.acts.push(Act::Leveling(if on { 2 } else { 0 }));
                }
                if let Some(on) = p.startup
                    && on != self.set.startup
                {
                    self.acts.push(Act::Startup(on));
                }
                let n = self.lib.items.iter().filter(|i| i.pinned).count();
                self.say(&format!("Imported your library, {n} pins and your sound settings"));
            }
            Ev::Folder(f) => {
                if !self.set.folders.contains(&f) {
                    self.set.folders.push(f);
                    self.acts.push(Act::Rescan);
                }
            }
            Ev::Page(p) => {
                let uri = match &p {
                    Page::List(l) => l.uri.clone(),
                    Page::Artist(a) => a.uri.clone(),
                };
                let play = self.play_soon.as_ref() == Some(&uri) && self.play_soon.take().is_some();
                if let Page::List(l) = &p
                    && let Some(i) = self.lib.items.iter_mut().find(|i| i.uri == uri && i.cover.is_empty())
                {
                    i.cover = l.cover.clone();
                }
                self.pages.insert(uri.clone(), p);
                if play {
                    self.acts.push(Act::PlayList(uri));
                }
            }
            Ev::Found(q, f) => {
                self.found.insert(q, f);
            }
            Ev::Playing(uri, ms) => {
                if self.is_cur(&uri) {
                    self.p.set_pos(ms);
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
            Ev::Outside(uri) => self.send(Cmd::Outside(uri)),
            Ev::Here(t) => {
                self.running = true;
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
            Ev::More(ctx, t) => {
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
                self.lyrics.insert(uri, Arc::new(l));
            }
            Ev::Art(uri, bytes) => self.art = Some((uri, bytes)),
            Ev::Say(s) => self.say(&s),
            Ev::Soloist(_) => {} // the backend keeps that one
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
        if self.asked.get(uri).is_some_and(|t| t.elapsed().as_secs() < 600) {
            return;
        }
        self.asked.insert(uri.to_owned(), Instant::now());
        if uri == LOCAL {
            return self.send(Cmd::Scan(self.set.folders.clone()));
        }
        self.send(Cmd::Open(uri.to_owned()));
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
            self.send(Cmd::Play(t.uri.clone(), ms));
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
            let recent = self.p.list.iter().rev().take(50).map(|t| t.uri.clone()).collect();
            self.send(Cmd::More(self.p.ctx.uri.clone(), recent));
        }
        if let Some(n) = next {
            for px in [64, 640] {
                if self.pics_asked.insert(pic_key(&n.cover, px)) {
                    self.send(Cmd::Pic(n.cover.clone(), px)); // the next cover is ready before the song changes
                }
            }
        }
    }

    fn next(&mut self, auto: bool) {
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
            self.p.playing = false;
            self.p.set_pos(0);
            self.p.loaded = false;
            self.send(Cmd::Pause);
            return;
        }
        let t = self.p.list[self.p.order[self.p.idx]].clone();
        self.start(t, 0);
    }

    fn play_from(&mut self, tracks: Vec<Arc<Track>>, at: usize, ctx: Named) {
        let Some(t) = tracks.get(at).cloned() else { return };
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
            Page::List(l) => Some((l.tracks.clone(), Named { name: l.title.clone(), uri: uri.into() })),
            Page::Artist(a) => Some((a.top.clone(), Named { name: a.name.clone(), uri: uri.into() })),
        }
    }

    // ---------- what clicks do ----------

    pub fn run(&mut self, ui: &mut Ui) {
        for a in std::mem::take(&mut self.acts) {
            self.act(a, ui);
        }
        if let Some(t) = self.typed_at {
            // ask while typing, but not for every letter
            if t.elapsed().as_millis() >= 120 {
                self.typed_at = None;
                let q = self.field.text.trim().to_lowercase();
                if !q.is_empty() && !self.found.contains_key(&q) {
                    self.send(Cmd::Search(q));
                }
            } else {
                ui.more = true;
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
        if self.demo {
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

    fn act(&mut self, a: Act, ui: &mut Ui) {
        self.menu = None;
        match a {
            Act::Go(r) => self.go(r, ui),
            Act::Back => self.here = self.here.saturating_sub(1),
            Act::Forward => self.here = (self.here + 1).min(self.history.len() - 1),
            Act::PlayList(uri) => {
                if self.p.ctx.uri == uri && self.p.cur.is_some() {
                    return self.act(Act::Toggle, ui);
                }
                match self.tracks_of(&uri) {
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
            Act::Volume(v) => {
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
                if on {
                    self.liked.insert(t.uri.clone());
                } else {
                    self.liked.remove(&t.uri);
                }
                if let Some(Page::List(l)) = self.pages.get_mut(LIKED) {
                    l.tracks.retain(|x| x.uri != t.uri);
                    if on {
                        let mut t = (*t).clone();
                        t.added = unix_now();
                        l.tracks.insert(0, Arc::new(t));
                    }
                    l.total = l.tracks.len();
                }
                self.send(Cmd::Like(t.uri.clone(), on));
                self.say(if on { "Added to Liked Songs" } else { "Removed from Liked Songs" });
            }
            Act::Queue(t) => {
                self.p.queue.push_back(t);
                self.say("Added to queue");
            }
            Act::QueueAll(uri) => match self.tracks_of(&uri) {
                Some((t, _)) if !t.is_empty() => {
                    self.p.queue.extend(t);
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
            Act::Keep(uri, on) => {
                if !on {
                    self.lib.items.retain(|i| i.uri != uri);
                } else if !self.lib.items.iter().any(|i| i.uri == uri)
                    && let Some(i) = self.as_item(&uri)
                {
                    self.lib.items.insert(0, i);
                }
                self.say(if on { "Added to Your Library" } else { "Removed from Your Library" });
                self.send(Cmd::Keep(uri, on));
            }
            Act::AddTo(uri, t) => {
                if let Some(Page::List(l)) = self.pages.get_mut(&uri) {
                    l.tracks.extend(t.iter().map(|t| Arc::new(Track { added: unix_now(), ..(**t).clone() })));
                    l.total = l.tracks.len();
                }
                let name = self.lib.items.iter().find(|i| i.uri == uri).map_or("the playlist".to_owned(), |i| i.title.clone());
                self.say(&format!("Added to {name}"));
                self.send(Cmd::AddTo(uri, t.iter().map(|t| t.uri.clone()).collect()));
            }
            Act::TakeFrom(uri, t) => {
                if let Some(Page::List(l)) = self.pages.get_mut(&uri)
                    && let Some(i) = l.tracks.iter().position(|x| x.uri == t.uri)
                {
                    l.tracks.remove(i);
                    l.total = l.tracks.len();
                }
                self.say("Removed from the playlist");
                self.send(Cmd::TakeFrom(uri, t.uri.clone()));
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
            Act::Open(sheet) => {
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
                    Sheet::Credits(t) => self.send(Cmd::Credits(t.uri.clone())),
                    _ => {}
                }
                self.unfocus();
                self.box_a.focus = matches!(sheet, Sheet::Pick(..) | Sheet::New(_) | Sheet::Rename(_));
                (self.sheet, self.sheet_new) = (Some(sheet), true);
            }
            Act::Close => self.sheet = None,
            Act::Jam(start) => {
                if start {
                    self.send(Cmd::Jam(true));
                }
                self.act(Act::Open(Sheet::Jam), ui);
            }
            Act::EndJam => {
                if let Some(j) = self.jam.take() {
                    self.send(Cmd::EndJam(j.id));
                }
            }
            Act::Leveling(n) => {
                self.set.leveling = n;
                self.dirty_set = true;
                self.send(Cmd::Leveling(n));
            }
            Act::Eq => {
                self.dirty_set = !ui.i.down;
                self.send(Cmd::Eq(self.set.eq_on, self.set.eq));
            }
            Act::AddFolder => self.send(Cmd::PickFolder),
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
            }
            Act::Menu(x, y, items) => self.menu = Some(Menu { x, y, items, fresh: true }),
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
            Act::LibOpen => {
                self.set.lib_open = !self.set.lib_open;
                self.dirty_set = true;
            }
            Act::Zoom(z) => {
                self.set.zoom = z.clamp(0.7, 2.0);
                self.dirty_set = true;
                self.win.push(a);
            }
            a @ (Act::Full | Act::Quit | Act::Minimize | Act::Maximize | Act::Copy(_) | Act::Web(_)) => self.win.push(a),
        }
    }

    /// No box has the keyboard.
    pub fn unfocus(&mut self) {
        for f in [&mut self.field, &mut self.lib_find, &mut self.key, &mut self.box_a, &mut self.box_b] {
            f.focus = false;
        }
        self.drop_open = false;
    }

    /// A page as a row of the library, for adding it before the next refresh brings it.
    fn as_item(&self, uri: &str) -> Option<LibItem> {
        Some(match self.pages.get(uri)? {
            Page::List(l) => LibItem { uri: uri.into(), title: l.title.clone(), kind: l.kind, owner: l.owner.name.clone(), cover: l.cover.clone(), added: unix_now(), ..Default::default() },
            Page::Artist(a) => LibItem { uri: uri.into(), title: a.name.clone(), kind: Kind::Artist, cover: a.cover.clone(), added: unix_now(), ..Default::default() },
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
        Player { cur: None, playing: false, anchor: 0, at: Instant::now(), list, order: vec![], idx: 0, queue: VecDeque::new(), ctx: Named::default(), loaded: false, misses: 0, more_after: 0 }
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
    fn next_song_follows_queue_then_list_then_repeat() {
        let mut p = player(2);
        p.arrange(1, false, 1);
        assert!(p.peek(0).is_none());
        assert_eq!(p.peek(1).unwrap().uri, "0");
        p.queue.push_back(Arc::new(Track { uri: "q".into(), ..Default::default() }));
        assert_eq!(p.peek(0).unwrap().uri, "q");
        player(0).arrange(0, true, 1); // an empty list is fine
    }
}
