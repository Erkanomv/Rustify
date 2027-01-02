//! Everything that waits: Spotify's servers, the audio, the disk. The window only sends wishes here and hears back.
use crate::gfx::{Pixels, decode, tint};
use crate::film::{self, Film};
use crate::model::*;
use crate::player::{Do, Player, Status, Tune};
use crate::sound::{self, LOCAL, S, is_local};
use crate::update::{News, Step};
use crate::watch::{Look, Watch};
use librespot_core::authentication::Credentials;
use librespot_core::{Session, SessionConfig, SpotifyId};
use librespot_protocol::autoplay_context_request::AutoplayContextRequest;
use librespot_protocol::extended_metadata::{BatchedEntityRequest, EntityRequest, ExtensionQuery};
use librespot_protocol::extension_kind::ExtensionKind;
use librespot_protocol::metadata as meta;
use librespot_protocol::playlist4_external::{ListAttributes, SelectedListContent};
use protobuf::{EnumOrUnknown, Message};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::Semaphore;
use tokio::task::{JoinSet, block_in_place};

#[path = "web.rs"]
mod web;

/// Listening together: the link others join with, and who is there.
#[derive(Clone, Default, Debug)]
pub struct Jam {
    pub id: String,
    pub link: String,
    pub people: Vec<String>,
    /// Started by this account, so it ends for everyone; otherwise it's someone else's.
    pub mine: bool,
}

/// What the Spotify app's own settings on this PC say.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Prefs {
    pub volume: Option<f32>,
    pub leveled: Option<bool>,
    pub startup: Option<bool>,
    pub crossfade: Option<u8>,
    /// Where its local files are.
    pub folders: Vec<String>,
}

pub enum Cmd {
    /// Says `Ev::Sleep` after this many seconds.
    Sleep(u64),
    Login,
    Logout,
    Open(String),
    Search(String),
    /// Songs that fit a playlist, leaving these out.
    Suggest(String, Vec<String>),
    Home,
    Browse,
    Pic(String, u32),
    Art(String, String),
    Lyrics(Arc<Track>),
    /// The short loop of a song, if it has one.
    Film(String, f32),
    /// The list of artists known for AI-made music.
    Slop,
    /// A song, from where, and whether it may blend with the one before.
    Play(String, u32, bool),
    Preload(String),
    Pause,
    Resume,
    Seek(u32),
    Volume(f32),
    /// The user's own Soloist key: get the player running with it.
    SetUp(String),
    ForgetKey,
    Outside(String, bool),
    Like(Vec<String>, bool),
    /// Follow, save or remove a playlist, album or artist.
    Keep(String, bool),
    AddTo(String, Vec<String>),
    /// Songs to remove, each with which copy of it is meant.
    TakeFrom(String, Vec<(String, usize)>),
    Folder(FolderEdit),
    Create(String, Vec<String>),
    Describe(String, String, String),
    Public(String, bool),
    Radio(String),
    Friends,
    Account,
    SaveStats(Box<crate::stats::Stats>),
    /// Who made a song; `true` keeps quiet when it doesn't work.
    Credits(String, bool),
    /// Look for a Jam, start one, or end the one with this id.
    Jam(bool),
    EndJam(String, bool),
    JoinJam(String),
    /// A friend added this to the shared queue.
    Added(String),
    /// Download and install this version.
    Update(News),
    /// Ends Soloist for good: an update takes over.
    End,
    Eq(sound::Eq),
    Tune(Tune),
    PickFolder,
    /// Asks for the listening history Spotify sent and reads it.
    History,
    Scan(Vec<String>),
    Startup(bool),
    ClearCache,
    /// Takes over what the Spotify app has on this PC and in the account.
    Import,
    /// The list is running out: what plays after it (the list, songs just played).
    More(String, Vec<String>),
    Save(Box<Settings>, HashMap<String, u32>),
}

pub enum Ev {
    Sleep,
    /// Soloist has ended, so another copy can start it.
    Silent,
    NeedLogin,
    Ready(String),
    Home(Vec<Shelf>),
    Browse(Vec<Tile>),
    Credits(String, Vec<Credit>),
    Friends(Vec<Friend>),
    /// Go to this page: it was just made.
    Open(String),
    Jam(Option<Jam>),
    Imported(Prefs),
    /// A folder chosen for local files.
    Folder(String),
    /// Soloist started as this process.
    Soloist(u32),
    /// It has faded out under a file from this PC.
    Quiet,
    Account(Account),
    Library(Library),
    Page(Page),
    Found(String, Found),
    Suggest(String, Vec<Arc<Track>>),
    /// This page couldn't be loaded.
    NoPage(String),
    Pic(String, u32, Option<(Pixels, Option<u32>)>),
    Art(String, Vec<u8>),
    Lyrics(String, Vec<Line>),
    Film(String, Film),
    Slop(Vec<crate::extras::Id>),
    /// What Spotify is really sending: its name for it, and the bits per sample if it tells.
    Quality(String, u8),
    Playing(String, u32),
    Paused(String, u32),
    Ended(String),
    /// The next song started by itself, right after the last one.
    Advanced(String),
    /// A song picked in Spotify itself plays here now: first its id, then the song.
    Outside(String),
    Here(Arc<Track>, bool),
    /// Somebody else put a song into the shared queue: first its id, then the song.
    Added(String),
    Queued(Arc<Track>),
    /// About a newer version of Rustify.
    Update(News, Step),
    Player(Status),
    /// The song is running: hand over the next one, so it can follow without a gap.
    Soon,
    Missing(String),
    More(String, Vec<Arc<Track>>),
    Say(String),
    History(Box<crate::stats::Stats>),
    /// What was played on any device: older songs with only their ends, in ms, and the ones from Spotify's log.
    Plays(Vec<(i64, Arc<Track>)>, Vec<crate::stats::Play>),
}

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

struct Back {
    tx: Sender<Ev>,
    wake: Box<dyn Fn() + Send + Sync>,
    http: reqwest::Client,
    session: Mutex<Option<Session>>,
    player: Player,
    tracks: Mutex<HashMap<String, Arc<Track>>>,
    /// Play counts and when they were fetched.
    counted: Mutex<HashMap<String, (std::time::Instant, u64)>>,
    from_disk: Mutex<HashSet<String>>,
    watch: Mutex<Watch>,
    pages: Semaphore,
    pics: Semaphore,
    /// The song whose loop is wanted, and the turn to read one: each takes a good deal of memory for a moment.
    film_for: Mutex<String>,
    film_turn: Semaphore,
    login_no: Mutex<u32>,
    /// The Jam's token and the link made for it.
    jam_link: Mutex<Option<(String, String)>>,
}

pub fn run(rx: Receiver<Cmd>, tx: Sender<Ev>, wake: impl Fn() + Send + Clone + Sync + 'static) {
    if log::set_logger(&Warnings).is_ok() {
        log::set_max_level(log::LevelFilter::Warn);
    }
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("runtime");
    let _in = rt.enter();
    let http = reqwest::Client::builder().user_agent("Rustify").timeout(Duration::from_secs(15)).build().expect("web client");
    let set = load::<Settings>("settings.json").unwrap_or_default();
    // a file from this PC plays, not Soloist
    let local = Arc::new(AtomicBool::new(false));
    let hold: Arc<OnceLock<Arc<Back>>> = Arc::default();
    let sound = sound::start({
        let (tx, wake, local, hold) = (tx.clone(), wake.clone(), local.clone(), hold.clone());
        move |e| {
            if matches!(e, Ev::Quiet) {
                // Soloist has faded out under a file
                if let Some(b) = hold.get().filter(|_| local.load(Relaxed)) {
                    b.player.send(Do::Pause);
                }
                return;
            }
            let _ = tx.send(e);
            wake();
        }
    });
    let _ = sound.send(S::Fade(set.crossfade as u32 * 1000));
    let _ = sound.send(S::Volume(set.volume));
    let _ = sound.send(S::Eq(set.eq()));
    let player = Player::start(
        {
            let (tx, wake, sound, local) = (tx.clone(), wake.clone(), Mutex::new(sound.clone()), local.clone());
            move |e| {
                if matches!(e, Ev::Outside(_)) && local.swap(false, Relaxed) {
                    let _ = sound.lock().unwrap().send(S::Stop(false)); // somebody picked a song elsewhere while a file played
                }
                if let Ev::Soloist(pid) = e {
                    let _ = sound.lock().unwrap().send(S::Soloist(pid));
                    return;
                }
                let _ = tx.send(e);
                wake();
            }
        },
        http.clone(),
        set.volume,
        set.tune(),
    );
    let b = Arc::new(Back {
        tx,
        wake: Box::new(wake),
        http,
        session: Mutex::new(None),
        player,
        tracks: Mutex::new(HashMap::new()),
        counted: Mutex::new(HashMap::new()),
        from_disk: Mutex::new(HashSet::new()),
        watch: Mutex::default(),
        pages: Semaphore::new(6),
        pics: Semaphore::new(12),
        film_for: Mutex::default(),
        film_turn: Semaphore::new(1),
        login_no: Mutex::new(0),
        jam_link: Mutex::new(None),
    });
    let _ = hold.set(b.clone());
    rt.spawn(b.clone().stay_connected());
    rt.spawn(b.clone().watch_plays());
    rt.spawn(b.clone().time_plays());
    rt.spawn_blocking(trim_pictures);
    rt.spawn({
        let b = b.clone();
        async move {
            block_in_place(crate::update::tidy);
            loop {
                let mut wait = 600;
                match crate::update::look(&b.http, env!("CARGO_PKG_VERSION")).await {
                    Ok(Some(n)) => b.say(Ev::Update(n, Step::Out)),
                    Ok(None) => {}
                    Err(e) => {
                        note(&format!("looking for updates: {e}"));
                        wait = 300;
                    }
                }
                tokio::time::sleep(Duration::from_secs(wait)).await;
            }
        }
    });
    while let Ok(cmd) = rx.recv() {
        let b = b.clone();
        match cmd {
            // these must keep their order, so they run right here; none of them waits
            Cmd::Play(uri, ms, blend) => {
                local.store(is_local(&uri), Relaxed);
                if is_local(&uri) {
                    let _ = sound.send(S::Play(uri, ms, blend)); // it says when Soloist is quiet and can pause
                } else {
                    let _ = sound.send(S::Stop(blend));
                    b.player.send(Do::Play(uri, ms));
                }
            }
            Cmd::Preload(_) if local.load(Relaxed) => drop(sound.send(S::Follow)),
            Cmd::Preload(uri) if is_local(&uri) => b.player.send(Do::Leave),
            Cmd::Preload(uri) => b.player.send(Do::Queue(uri)),
            Cmd::Resume if local.load(Relaxed) => drop(sound.send(S::Resume)),
            Cmd::Seek(ms) if local.load(Relaxed) => drop(sound.send(S::Seek(ms))),
            Cmd::Pause => {
                let _ = sound.send(S::Pause); // a file may still be fading out
                if !local.load(Relaxed) {
                    b.player.send(Do::Pause);
                }
            }
            Cmd::Resume => b.player.send(Do::Resume),
            Cmd::Seek(ms) => b.player.send(Do::Seek(ms)),
            Cmd::Volume(v) => {
                let _ = sound.send(S::Volume(v));
                b.player.send(Do::Volume(v));
            }
            Cmd::Eq(eq) => drop(sound.send(S::Eq(eq))),
            Cmd::Sleep(secs) => drop(rt.spawn(async move {
                tokio::time::sleep(Duration::from_secs(secs)).await;
                b.say(Ev::Sleep);
            })),
            Cmd::Tune(n) => {
                let _ = sound.send(S::Fade(n.fade as u32 * 1000));
                b.player.send(Do::Tune(n));
            }
            Cmd::PickFolder => drop(std::thread::spawn(move || {
                if let Some(f) = pick(true) {
                    b.say(Ev::Folder(f));
                }
            })),
            Cmd::History => drop(rt.spawn(async move {
                let Ok(Some(path)) = tokio::task::spawn_blocking(|| pick(false)).await else { return };
                b.say(Ev::Say("Reading your listening history...".into()));
                match b.history(path).await {
                    Some(s) => b.say(Ev::History(Box::new(s))),
                    None => b.say(Ev::Say("There's no extended streaming history in that file".into())),
                }
            })),
            Cmd::Scan(folders) => drop(rt.spawn_blocking(move || {
                let tracks: Vec<Arc<Track>> = sound::scan(&folders).into_iter().map(Arc::new).collect();
                b.say(Ev::Page(Page::List(List { uri: LOCAL.into(), label: "On this PC".into(), title: "Local files".into(), total: tracks.len(), tracks, ..Default::default() })));
            })),
            Cmd::Startup(on) => start_with_windows(on),
            Cmd::Import => drop(rt.spawn(async move {
                match b.library().await {
                    Ok(()) => b.say(Ev::Imported(block_in_place(spotify_prefs))),
                    Err(e) => b.trouble("Importing", e),
                }
            })),
            Cmd::ClearCache => drop(rt.spawn_blocking(|| std::fs::remove_dir_all(dir().join("img")).and_then(|_| std::fs::create_dir_all(dir().join("img"))))),
            Cmd::SetUp(key) => drop(rt.spawn(async move {
                b.say(Ev::Player(Status::Working("Getting Soloist from Spotify")));
                if let Err(e) = b.player.set_up(&key, &b.http).await {
                    b.say(Ev::Say(e));
                    b.say(Ev::Player(Status::NeedKey));
                }
            })),
            Cmd::Save(s, tints) => {
                save("settings.json", &s);
                save("tints.json", &tints);
            }
            Cmd::Login => drop(rt.spawn(b.login())),
            Cmd::ForgetKey => b.player.send(Do::Forget),
            Cmd::Outside(uri, running) => drop(rt.spawn(async move {
                if let Some(t) = b.tracks(&[uri]).await.ok().and_then(|mut t| t.pop()) {
                    b.say(Ev::Here(t, running));
                }
            })),
            Cmd::Logout => b.logout(),
            Cmd::Open(uri) => drop(rt.spawn(async move { b.open(uri).await })),
            Cmd::Suggest(uri, skip) => drop(rt.spawn(async move {
                match b.suggest(&uri, &skip).await {
                    Ok(t) => b.say(Ev::Suggest(uri, t)),
                    Err(e) => note(&format!("suggestions: {e}")),
                }
            })),
            Cmd::Search(q) => drop(rt.spawn(async move {
                if let Err(e) = b.find(&q).await {
                    b.trouble("Search", e);
                }
            })),
            Cmd::Home => drop(rt.spawn(async move {
                if let Some(h) = block_in_place(|| load("home.json")) {
                    b.say(Ev::Home(h));
                }
                match b.home().await {
                    Ok(h) => b.say(Ev::Home(h)),
                    Err(e) => note(&format!("home: {e}")),
                }
            })),
            Cmd::Browse => drop(rt.spawn(async move {
                if let Some(t) = block_in_place(|| load("browse.json")) {
                    b.say(Ev::Browse(t));
                }
                match b.browse().await {
                    Ok(t) => b.say(Ev::Browse(t)),
                    Err(e) => note(&format!("browse: {e}")),
                }
            })),
            Cmd::Keep(uri, on) => drop(rt.spawn(async move { b.edit("Changing your library", &uri, b.keep(&uri, on)).await })),
            Cmd::AddTo(uri, songs) => drop(rt.spawn(async move { b.edit("Adding to the playlist", &uri, b.add_to(&uri, &songs)).await })),
            Cmd::TakeFrom(uri, songs) => drop(rt.spawn(async move { b.edit("Removing the songs", &uri, b.take_from(&uri, &songs)).await })),
            Cmd::Folder(e) => drop(rt.spawn(async move { b.edit("Changing the folder", "", b.folder(&e)).await })),
            Cmd::Describe(uri, name, desc) => drop(rt.spawn(async move { b.edit("Renaming the playlist", &uri, b.describe(&uri, &name, &desc)).await })),
            Cmd::Public(uri, on) => drop(rt.spawn(async move { b.edit("Changing who sees the playlist", &uri, b.public(&uri, on)).await })),
            Cmd::Create(name, songs) => drop(rt.spawn(async move {
                match b.create(&name, &songs).await {
                    Ok(uri) => {
                        let _ = b.library().await;
                        b.open(uri.clone()).await;
                        b.say(Ev::Open(uri));
                    }
                    Err(e) => b.trouble("Creating the playlist", e),
                }
            })),
            Cmd::Radio(uri) => drop(rt.spawn(async move {
                match b.radio(&uri).await {
                    Ok(u) => b.say(Ev::Open(u)),
                    Err(e) => b.trouble("Finding similar music", e),
                }
            })),
            Cmd::SaveStats(s) => save("stats.json", &*s),
            Cmd::Account => drop(rt.spawn(async move {
                match b.account().await {
                    Ok(a) => b.say(Ev::Account(a)),
                    Err(e) => b.trouble("Reading your account", e),
                }
            })),
            Cmd::Friends => drop(rt.spawn(async move {
                match b.friends().await {
                    Ok(f) => b.say(Ev::Friends(f)),
                    Err(e) => note(&format!("friends: {e}")),
                }
            })),
            Cmd::Credits(uri, quiet) => drop(rt.spawn(async move {
                match b.credits(&uri).await {
                    Ok(c) => b.say(Ev::Credits(uri, c)),
                    Err(e) if quiet => note(&format!("credits: {e}")),
                    Err(e) => b.trouble("Loading the credits", e),
                }
            })),
            Cmd::Jam(start) => drop(rt.spawn(async move {
                match b.jam(start).await {
                    Ok(j) => b.say(Ev::Jam(Some(j))),
                    Err(e) => {
                        note(&format!("jam: {e}"));
                        // a bad connection doesn't end a Jam
                        if start || e.downcast_ref::<librespot_core::Error>().is_some_and(|e| matches!(e.kind, librespot_core::error::ErrorKind::NotFound)) {
                            b.say(Ev::Jam(None));
                        }
                        if start {
                            b.say(Ev::Say("Spotify didn't start a Jam for this account".into()));
                        }
                    }
                }
            })),
            Cmd::EndJam(id, mine) => drop(rt.spawn(async move {
                match b.end_jam(&id, mine).await {
                    Ok(()) => b.say(Ev::Jam(None)),
                    Err(e) => b.trouble("Ending the Jam", e),
                }
            })),
            Cmd::JoinJam(link) => drop(rt.spawn(async move {
                match b.join_jam(&link).await {
                    Ok(j) => b.say(Ev::Jam(Some(j))),
                    Err(e) => {
                        note(&format!("joining a jam: {e}"));
                        b.say(Ev::Say("Joining didn't work. Ask for a fresh link, Jams end when the host leaves.".into()));
                    }
                }
            })),
            Cmd::Added(uri) => drop(rt.spawn(async move {
                if let Some(t) = b.tracks(&[uri]).await.ok().and_then(|mut t| t.pop()) {
                    b.say(Ev::Queued(t));
                }
            })),
            Cmd::End => {
                let _ = sound.send(S::Stop(false));
                b.player.send(Do::End);
            }
            Cmd::Update(n) => drop(rt.spawn(async move {
                // the banner may have been up for a while
                let n = crate::update::look(&b.http, env!("CARGO_PKG_VERSION")).await.ok().flatten().unwrap_or(n);
                b.say(Ev::Update(n.clone(), Step::Getting));
                let r = crate::update::install(&b.http, &n).await;
                if let Err(e) = &r {
                    note(&format!("updating: {e}"));
                }
                b.say(Ev::Update(n, if r.is_ok() { Step::Ready } else { Step::Failed }));
            })),
            Cmd::Pic(pic, px) => drop(rt.spawn(async move {
                let p = b.picture(&pic, px).await.ok();
                b.say(Ev::Pic(pic, px, p));
            })),
            Cmd::Art(uri, pic) => drop(rt.spawn(async move {
                if let Ok(bytes) = b.picture_file(&pic, 320).await {
                    b.say(Ev::Art(uri, bytes));
                }
            })),
            Cmd::Slop => drop(rt.spawn(async move { b.say(Ev::Slop(crate::extras::ai_artists(&b.http).await)) })),
            Cmd::Film(uri, blur) => drop(rt.spawn(async move {
                uri.clone_into(&mut b.film_for.lock().unwrap());
                match b.film(&uri, blur).await {
                    Ok(Some(f)) => b.say(Ev::Film(uri, f)),
                    Ok(None) => {}
                    Err(e) => note(&format!("loop: {e}")),
                }
            })),
            Cmd::Lyrics(t) => drop(rt.spawn(async move {
                let l = b.lyrics(&t).await;
                b.say(Ev::Lyrics(t.uri.clone(), l));
            })),
            Cmd::Like(uris, on) => drop(rt.spawn(async move {
                if let Err(e) = b.mark("collection", &uris, on).await {
                    b.trouble("Saving that song", e);
                }
            })),
            Cmd::More(ctx, recent) => drop(rt.spawn(async move {
                if let Ok(t) = b.more(&ctx, recent).await {
                    b.say(Ev::More(ctx, t));
                }
            })),
        }
    }
}

impl Back {
    fn say(&self, e: Ev) {
        let _ = self.tx.send(e);
        (self.wake)();
    }

    fn trouble(&self, what: &str, e: Box<dyn std::error::Error + Send + Sync>) {
        note(&format!("{what}: {e}"));
        self.say(Ev::Say(format!("{what} didn't work. Check your connection and try again.")));
    }

    fn session(&self) -> Res<Session> {
        self.session.lock().unwrap().clone().filter(|s| !s.is_invalid()).ok_or_else(|| "not connected".into())
    }

    // ---------- account ----------

    /// Logs in with the saved login and comes back by itself after the internet or the PC was away.
    async fn stay_connected(self: Arc<Self>) {
        let mut told = false;
        let mut round = 0u32;
        loop {
            let up = self.session().is_ok();
            if !up {
                match block_in_place(load_login) {
                    None => {
                        if !told {
                            self.say(Ev::NeedLogin);
                            told = true;
                        }
                    }
                    Some(c) => match self.connect(c).await {
                        Ok(()) => (told, round) = (false, 0),
                        Err(e) => {
                            note(&format!("connecting: {e}"));
                            let refused = e.downcast_ref::<librespot_core::Error>().is_some_and(|e| matches!(e.kind, librespot_core::error::ErrorKind::PermissionDenied | librespot_core::error::ErrorKind::Unauthenticated));
                            if refused && !told {
                                self.say(Ev::NeedLogin);
                            } else if !told {
                                self.say(Ev::Say("You're offline. Rustify reconnects by itself.".into()));
                            }
                            told = true;
                        }
                    },
                }
            } else if round % 200 == 199 {
                let _ = self.library().await; // every ten minutes: changes made on other devices
            }
            round += 1;
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }

    async fn connect(self: &Arc<Self>, c: Credentials) -> Res<()> {
        let device_id = block_in_place(|| {
            load("device.json").unwrap_or_else(|| {
                let id = SessionConfig::default().device_id;
                save("device.json", &id);
                id
            })
        });
        let s = Session::new(SessionConfig { device_id, ..Default::default() }, None);
        s.connect(c, false).await?;
        let keep = Credentials { username: Some(s.username()), auth_type: librespot_protocol::authentication::AuthenticationType::AUTHENTICATION_STORED_SPOTIFY_CREDENTIALS, auth_data: s.auth_data() };
        block_in_place(|| save_login(&keep));
        *self.session.lock().unwrap() = Some(s.clone());
        let me = s.username();
        let name = self.names([me.clone()].into()).await.remove(&me).unwrap_or(me);
        self.say(Ev::Ready(name));
        if let Err(e) = self.library().await {
            self.trouble("Loading your library", e);
        }
        Ok(())
    }

    /// Opens Spotify's own login page in the browser; only a token comes back, never the password.
    async fn login(self: Arc<Self>) {
        const BACK: &str = "http://127.0.0.1:8898/login";
        let no = {
            let mut n = self.login_no.lock().unwrap();
            *n += 1;
            *n
        };
        let done = tokio::task::spawn_blocking(move || {
            if no > 1 {
                // an earlier try still waits for its answer: let it go, so this one can listen
                if let Ok(mut s) = std::net::TcpStream::connect("127.0.0.1:8898") {
                    let _ = std::io::Write::write_all(&mut s, b"GET /again HTTP/1.1\r\n\r\n");
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            let page = "<body style=\"background:#121212;color:#fff;font:24px sans-serif;display:grid;place-items:center;height:90vh\">You're logged in. You can close this tab.";
            librespot_oauth::OAuthClientBuilder::new(&SessionConfig::default().client_id, BACK, vec!["streaming", "user-read-private", "user-library-read", "user-library-modify", "playlist-read-private", "playlist-read-collaborative", "user-follow-read"])
                .open_in_browser()
                .with_custom_message(page)
                .build()?
                .get_access_token()
        })
        .await;
        match done {
            Ok(Ok(t)) => {
                if let Err(e) = self.connect(Credentials::with_access_token(t.access_token)).await {
                    self.trouble("Logging in", e);
                    self.say(Ev::NeedLogin);
                }
            }
            other if *self.login_no.lock().unwrap() == no => {
                note(&format!("login: {:?}", other.map(|r| r.err().map(|e| e.to_string()))));
                self.say(Ev::Say("Logging in didn't work, please try again".into()));
                self.say(Ev::NeedLogin);
            }
            _ => {} // replaced by a newer try
        }
    }

    fn logout(&self) {
        self.player.send(Do::Forget);
        if let Some(s) = self.session.lock().unwrap().take() {
            s.shutdown();
        }
        let _ = std::fs::remove_file(dir().join("login.bin"));
        let _ = std::fs::remove_file(dir().join("library.json"));
        let _ = std::fs::remove_dir_all(dir().join("pages"));
        self.from_disk.lock().unwrap().clear();
    }

    // ---------- songs, albums, artists ----------

    /// Asks for many things in one go, which is what makes long playlists quick.
    async fn batch<M: Message>(&self, kind: ExtensionKind, uris: &[String]) -> Res<HashMap<String, M>> {
        let s = self.session()?;
        let mut jobs = JoinSet::new();
        for part in uris.chunks(250) {
            let req = BatchedEntityRequest {
                entity_request: part
                    .iter()
                    .map(|u| EntityRequest { entity_uri: u.clone(), query: vec![ExtensionQuery { extension_kind: EnumOrUnknown::new(kind), ..Default::default() }], ..Default::default() })
                    .collect(),
                ..Default::default()
            };
            let s = s.clone();
            jobs.spawn(async move { s.spclient().get_extended_metadata(req).await });
        }
        let mut out = HashMap::new();
        while let Some(r) = jobs.join_next().await {
            for data in r??.extended_metadata.into_iter().flat_map(|a| a.extension_data) {
                if let Some(any) = data.extension_data.as_ref()
                    && let Ok(m) = M::parse_from_bytes(&any.value)
                {
                    out.insert(data.entity_uri, m);
                }
            }
        }
        Ok(out)
    }

    /// How often each song was played by everyone, straight from Spotify. 0 where it says nothing: that's fewer than 1,000.
    async fn counts(&self, uris: &[String]) -> Res<HashMap<String, u64>> {
        // field 3 of a message librespot has no type for yet
        let got: HashMap<String, protobuf::well_known_types::empty::Empty> = self.batch(ExtensionKind::ON_PLATFORM_REPUTATION_TRAIT, uris).await?;
        Ok(got.into_iter().map(|(u, m)| (u, if let Some(protobuf::UnknownValueRef::Varint(n)) = m.special_fields.unknown_fields().get(3) { n } else { 0 })).collect())
    }

    /// Sees to it that the play counts of these songs are known. Spotify changes them once a day, sometimes downwards.
    async fn count(&self, uris: &[String]) {
        const FRESH: Duration = Duration::from_secs(6 * 3600);
        let old: Vec<String> = {
            let known = self.counted.lock().unwrap();
            let mut seen = HashSet::new();
            uris.iter().filter(|u| u.starts_with("spotify:track:") && known.get(*u).is_none_or(|c| c.0.elapsed() > FRESH) && seen.insert(*u)).cloned().collect()
        };
        if old.is_empty() {
            return;
        }
        match self.counts(&old).await {
            Ok(c) => self.counted.lock().unwrap().extend(c.into_iter().map(|(u, n)| (u, (std::time::Instant::now(), n)))),
            Err(e) => note(&format!("play counts: {e}")), // the songs themselves matter more
        }
    }

    /// Adds the play counts to songs that didn't come from `tracks`.
    async fn with_counts(&self, l: &mut [Arc<Track>]) {
        self.count(&l.iter().map(|t| t.uri.clone()).collect::<Vec<_>>()).await;
        let known = self.counted.lock().unwrap();
        for t in l {
            if let Some(c) = known.get(&t.uri).filter(|c| t.plays != Some(c.1)) {
                Arc::make_mut(t).plays = Some(c.1);
            }
        }
    }

    /// The addresses of the short silent loops some songs have, by song.
    async fn loops(&self, uris: &[String]) -> Res<HashMap<String, String>> {
        use librespot_protocol::canvaz::entity_canvaz_response::Canvaz;
        let got: HashMap<String, Canvaz> = self.batch(ExtensionKind::CANVAZ, uris).await?;
        Ok(got.into_iter().filter(|(_, c)| c.url.starts_with("https://canvaz.scdn.co/") && c.url.ends_with(".mp4")).map(|(u, c)| (u, c.url)).collect())
    }

    /// A song's loop, ready to show. It's kept among the pictures, so it loads once.
    async fn film(&self, uri: &str, blur: f32) -> Res<Option<Film>> {
        let Some(url) = self.loops(&[uri.to_owned()]).await?.remove(uri) else { return Ok(None) };
        let name: String = url.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '.').collect();
        let path = dir().join("img").join(&name[name.len().saturating_sub(120)..]);
        if !path.exists() {
            let b = self.http.get(url).send().await?.error_for_status()?.bytes().await?;
            let (half, path) = (path.with_extension("half"), path.clone());
            tokio::task::spawn_blocking(move || std::fs::write(&half, b).and_then(|_| std::fs::rename(&half, &path))).await??;
        }
        let _turn = self.film_turn.acquire().await?;
        if *self.film_for.lock().unwrap() != uri {
            return Ok(None); // skipped in the meantime
        }
        let f = tokio::task::spawn_blocking(move || film::read(&path, blur)).await??;
        Ok(Some(f).filter(|f| !f.frames.is_empty()))
    }

    async fn tracks(&self, uris: &[String]) -> Res<Vec<Arc<Track>>> {
        let missing: Vec<String> = {
            let known = self.tracks.lock().unwrap();
            let mut seen = HashSet::new();
            uris.iter().filter(|u| u.starts_with("spotify:track:") && !known.contains_key(*u) && seen.insert(*u)).cloned().collect()
        };
        // both at once, so the counts cost no extra time
        let (got, ()) = tokio::join!(async { if missing.is_empty() { Ok(HashMap::new()) } else { self.batch::<meta::Track>(ExtensionKind::TRACK_V4, &missing).await } }, self.count(uris));
        let (mut known, counted) = (self.tracks.lock().unwrap(), self.counted.lock().unwrap());
        for (uri, t) in got? {
            known.insert(uri.clone(), Arc::new(track(uri, &t)));
        }
        let one = |u: &String| {
            let t = known.get_mut(u)?;
            if let Some(c) = counted.get(u).filter(|c| t.plays != Some(c.1)) {
                Arc::make_mut(t).plays = Some(c.1);
            }
            Some(t.clone())
        };
        Ok(uris.iter().filter_map(one).collect())
    }

    /// What is playing on the account right now, on whichever device. Looking registers nothing and changes nothing.
    async fn look(&self) -> Res<Look> {
        let mut c = self.cluster().await?;
        let p = c.player_state.take().unwrap_or_default();
        // shortcut: Rustify's own player is known by its name, so another device called "Rustify" would be taken for it
        let own = c.device.get(&c.active_device_id).is_some_and(|d| d.name == "Rustify");
        Ok(Look { uri: p.track.uri.clone(), id: p.playback_id, own, playing: p.is_playing && !p.is_paused && !p.is_buffering, pos: p.position_as_of_timestamp, ts: p.timestamp, len: p.duration, now: c.server_timestamp_ms, device: c.active_device_id })
    }

    /// The account's devices, and what the active one plays.
    async fn cluster(&self) -> Res<librespot_protocol::connect::Cluster> {
        let s = self.session()?;
        let token = s.login5().auth_token().await?;
        let ask = http::Request::get(format!("{}/connect-state/v1/cluster?device_id={}", s.spclient().base_url().await?, s.device_id()))
            .header(http::header::ACCEPT, "application/x-protobuf")
            .header(http::header::AUTHORIZATION, format!("{} {}", token.token_type, token.access_token))
            .header("client-token", s.spclient().client_token().await?);
        Ok(librespot_protocol::connect::Cluster::parse_from_bytes(&s.http_client().request_body(ask.body(Default::default())?).await?)?)
    }

    /// Times what other devices play: every ten seconds while one does, otherwise twice a minute.
    async fn time_plays(self: Arc<Self>) {
        let mut told = false;
        loop {
            let wait = match self.look().await {
                Ok(l) => {
                    told = false;
                    let wait = if l.playing && !l.own { 10 } else { 30 };
                    self.watch.lock().unwrap().see(l);
                    wait
                }
                Err(e) => {
                    if self.session().is_ok() && !told {
                        note(&format!("live plays: {e}"));
                        told = true;
                    }
                    if self.session().is_ok() { 45 } else { 3 }
                }
            };
            tokio::time::sleep(Duration::from_secs(wait)).await;
        }
    }

    /// Looks once a minute for what was played on any device, in the list behind Spotify's own Recents page.
    async fn watch_plays(self: Arc<Self>) {
        let mut noted = block_in_place(|| load::<crate::stats::Stats>("stats.json")).map_or(0, |s| s.known_to);
        let mut told = false;
        loop {
            // the first look comes right after connecting
            tokio::time::sleep(Duration::from_secs(if self.session().is_ok() { 60 } else { 3 })).await;
            match self.plays(noted).await {
                Ok((older, new)) => {
                    let ends = older.iter().map(|p| p.0).chain(new.iter().map(|p| p.at + p.ms as i64));
                    if let Some(end) = ends.max() {
                        noted = end;
                        self.say(Ev::Plays(older, new));
                    }
                    told = false;
                }
                Err(e) if !told && self.session().is_ok() => {
                    note(&format!("recent plays: {e}"));
                    told = true;
                }
                Err(_) => {}
            }
        }
    }

    /// The plays after `noted`: the ones Spotify's log is too young for, with when they ended, and the ones worked out from it.
    async fn plays(&self, noted: i64) -> Res<(Vec<(i64, Arc<Track>)>, Vec<crate::stats::Play>)> {
        let s = self.session()?;
        let mut starts = self.play_log(noted).await?;
        // the one that began last before `noted` can still be on repeat
        starts.drain(..starts.partition_point(|p| p.0 < noted).saturating_sub(1));
        let mut ends = vec![];
        // the newest hundred nearly always reach back far enough; otherwise the whole list
        for part in ["?from=0&length=100", ""] {
            let b = s.spclient().request(&http::Method::GET, &format!("/playlist/v2/list/recents/page{part}"), None, None).await?;
            let l = SelectedListContent::parse_from_bytes(&b)?;
            ends = read_plays(&l);
            if ends.first().is_some_and(|p| p.0 <= noted) || l.contents.items.len() as i32 >= l.length() {
                break;
            }
        }
        // without the end of a song that is already counted, the silence after it would look like a repeat
        ends.retain(|p| p.0 > starts.first().map_or(noted, |s| s.0.min(noted)));
        let uris: Vec<String> = starts.iter().chain(&ends).map(|p| p.1.clone()).collect();
        let known: HashMap<String, Arc<Track>> = self.tracks(&uris).await?.into_iter().map(|t| (t.uri.clone(), t)).collect();
        // anything else, like a file on the PC, still ends the song before it
        let named = |v: Vec<(i64, String)>| v.into_iter().map(|(at, uri)| (at, known.get(&uri).cloned().unwrap_or_else(|| Arc::new(Track { uri, ..Default::default() })))).collect::<Vec<_>>();
        let (starts, mut ends) = (named(starts), named(ends));
        let mut plays = crate::stats::work_out(&starts, &ends, &self.watch.lock().unwrap());
        plays.retain(|p| p.at >= noted - crate::stats::SLACK);
        ends.retain(|e| e.0 > noted && starts.first().is_none_or(|s| e.0 <= s.0 + 4000));
        Ok((ends, plays))
    }

    /// When each song began, on every device, the oldest first: from some time before `noted` on. Spotify keeps about two weeks.
    async fn play_log(&self, noted: i64) -> Res<Vec<(i64, String)>> {
        let s = self.session()?;
        let mut out = vec![];
        // the newest fifty are nearly always enough; otherwise everything, in parts
        for size in [50, 500] {
            out.clear();
            let mut part = String::new();
            loop {
                let mut body = vec![];
                wire::text(&mut body, 2, "spotify:list:play-history:v1");
                wire::int(&mut body, 3, size);
                wire::text(&mut body, 4, &part);
                // librespot's own way of asking adds things to the address that this service answers with an error
                let token = s.login5().auth_token().await?;
                let ask = http::Request::post(s.spclient().base_url().await? + "/herodotus/spotify.resumption.v1.ResumePointRevisionService/ListResumePointRevisions")
                    .header(http::header::CONTENT_TYPE, "application/x-protobuf")
                    .header(http::header::CONTENT_LENGTH, body.len())
                    .header(http::header::AUTHORIZATION, format!("{} {}", token.token_type, token.access_token))
                    .header("client-token", s.spclient().client_token().await?);
                let (plays, more) = read_play_log(&s.http_client().request_body(ask.body(body.into())?).await?);
                let last = plays.is_empty() || more.is_empty() || more == part || size == 50;
                out.extend(plays);
                if last || out.iter().any(|p| p.0 < noted) {
                    break;
                }
                part = more;
            }
            if out.iter().any(|p| p.0 < noted) {
                break;
            }
        }
        out.sort();
        out.dedup();
        Ok(out)
    }

    /// Spotify's ZIP, or one of the files from it with its neighbours.
    async fn history(&self, path: String) -> Option<crate::stats::Stats> {
        use crate::stats::{Stats, is_history, local_day, unzip};
        let read = move || {
            let path = std::path::Path::new(&path);
            let files = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
                unzip(&std::fs::read(path).ok()?)
            } else {
                std::fs::read_dir(path.parent()?).ok()?.flatten().filter(|f| is_history(&f.file_name().to_string_lossy())).filter_map(|f| std::fs::read(f.path()).ok()).collect()
            };
            Stats::read(&files, local_day)
        };
        let mut s = tokio::task::spawn_blocking(read).await.ok()??;
        // the log only has names; covers and artist pages come from Spotify
        let uris: Vec<String> = s.weeks.iter().flat_map(|w| &w.songs).map(|h| h.track.uri.clone()).collect::<HashSet<_>>().into_iter().collect();
        let full: HashMap<String, Arc<Track>> = self.tracks(&uris).await.unwrap_or_default().into_iter().map(|t| (t.uri.clone(), t)).collect();
        for h in s.weeks.iter_mut().flat_map(|w| &mut w.songs) {
            if let Some(t) = full.get(&h.track.uri) {
                h.track = t.clone();
            }
        }
        Some(s)
    }

    /// First the copy on disk, then the fresh version over it.
    async fn open(&self, uri: String) {
        if self.from_disk.lock().unwrap().insert(uri.clone())
            && let Some(p) = block_in_place(|| load::<Page>(&page_file(&uri)))
        {
            if let Page::List(l) = &p {
                let mut known = self.tracks.lock().unwrap();
                for t in &l.tracks {
                    known.entry(t.uri.clone()).or_insert_with(|| t.clone());
                }
            }
            self.say(Ev::Page(p));
        }
        let Ok(turn) = self.pages.acquire().await else { return };
        let page = match uri.split(':').nth(1) {
            Some("album") => self.album(&uri).await,
            Some("artist") => self.artist(&uri).await,
            Some("user") => self.profile(&uri).await,
            Some("page" | "genre" | "new") => self.shelves(&uri).await,
            Some("collection") => self.liked().await.map(|(l, _)| l),
            _ => self.playlist(&uri).await,
        };
        match page {
            Ok(mut p) => {
                let who = crate::extras::artist_of(&p);
                let known = who.as_ref().and_then(|w| block_in_place(|| crate::extras::load_for(w)));
                if let Some(x) = &known {
                    x.apply(&mut p);
                }
                block_in_place(|| save(&page_file(&uri), &p));
                self.say(Ev::Page(p.clone()));
                // the page is up; a wide picture from elsewhere joins it a moment later
                if let Some(w) = who.filter(|_| known.is_none_or(|x| x.old())) {
                    drop(turn);
                    crate::extras::fetch(&self.http, &w).await.apply(&mut p);
                    block_in_place(|| save(&page_file(&uri), &p));
                    self.say(Ev::Page(p));
                }
            }
            Err(e) => {
                note(&format!("{uri}: {e}"));
                self.say(Ev::NoPage(uri));
            }
        }
    }

    async fn playlist(&self, uri: &str) -> Res<Page> {
        let s = self.session()?;
        let id = SpotifyId::from_base62(uri.rsplit(':').next().unwrap_or_default())?;
        let list = SelectedListContent::parse_from_bytes(&s.spclient().get_playlist(&id).await?)?;
        let mut items = list.contents.items.clone();
        while items.len() < list.length() as usize {
            let more = s.spclient().request(&http::Method::GET, &format!("/playlist/v2/playlist/{}?from={}&length=1000", id.to_base62()?, items.len()), None, None).await?;
            let more = SelectedListContent::parse_from_bytes(&more)?.contents.items.clone();
            if more.is_empty() {
                break;
            }
            items.extend(more);
        }
        let uris: Vec<String> = items.iter().map(|i| i.uri().to_owned()).collect();
        let added: HashMap<&str, i64> = items.iter().map(|i| (i.uri(), i.attributes.timestamp() / 1000)).collect();
        let known: HashMap<String, Arc<Track>> = self.tracks(&uris).await?.into_iter().map(|t| (t.uri.clone(), t)).collect();
        // files from somebody's PC stand among the songs
        let tracks: Vec<Arc<Track>> = items.iter().filter_map(|i| if sound::is_gone(i.uri()) { Some(Arc::new(sound::told(i.uri(), i.attributes.timestamp() / 1000))) } else { Some(dated(known.get(i.uri())?.clone(), &added)) }).collect();
        let owner = list.owner_username().to_owned();
        let mine = owner == s.username() || list.attributes.collaborative();
        let name = self.names([owner.clone()].into()).await.remove(&owner).unwrap_or(owner.clone());
        let a = &list.attributes;
        let mut cover = attr_cover(a);
        if cover.is_empty() {
            cover = mosaic(&tracks);
        }
        Ok(Page::List(List {
            uri: uri.into(),
            kind: Kind::Playlist,
            label: "Playlist".into(),
            title: a.name().into(),
            desc: plain(a.description()),
            owner: Named { name, uri: format!("spotify:user:{owner}") },
            year: String::new(),
            cover,
            total: tracks.len(),
            tracks,
            mine,
        }))
    }

    async fn album(&self, uri: &str) -> Res<Page> {
        let a = self.batch::<meta::Album>(ExtensionKind::ALBUM_V4, &[uri.to_owned()]).await?.remove(uri).ok_or("no such album")?;
        let uris: Vec<String> = a.disc.iter().flat_map(|d| &d.track).map(|t| uri_of("track", t.gid())).collect();
        let tracks = self.tracks(&uris).await?;
        let c = album_card(uri.into(), &a);
        Ok(Page::List(List {
            uri: uri.into(),
            kind: Kind::Album,
            label: album_type(&a).into(),
            title: c.title,
            desc: String::new(),
            owner: a.artist.first().map(|x| Named { name: x.name().into(), uri: uri_of("artist", x.gid()) }).unwrap_or_default(),
            year: a.date.year().to_string(),
            cover: c.cover,
            total: tracks.len(),
            tracks,
            mine: false,
        }))
    }

    async fn artist(&self, uri: &str) -> Res<Page> {
        let a = self.batch::<meta::Artist>(ExtensionKind::ARTIST_V4, &[uri.to_owned()]).await?.remove(uri).ok_or("no such artist")?;
        let country = self.session()?.country();
        let top = a.top_track.iter().find(|t| t.country() == country).or(a.top_track.first());
        let top: Vec<String> = top.iter().flat_map(|t| &t.track).take(10).map(|t| uri_of("track", t.gid())).collect();
        let groups = |g: &[meta::AlbumGroup]| g.iter().filter_map(|g| g.album.first()).take(40).map(|x| uri_of("album", x.gid())).collect::<Vec<_>>();
        let sets = [("Albums", groups(&a.album_group)), ("Singles and EPs", groups(&a.single_group)), ("Compilations", groups(&a.compilation_group))];
        let all: Vec<String> = sets.iter().flat_map(|s| s.1.clone()).collect();
        let related: Vec<String> = a.related.iter().take(12).map(|x| uri_of("artist", x.gid())).collect();
        let (about, top, albums, others) = tokio::join!(self.about(uri), self.tracks(&top), self.batch::<meta::Album>(ExtensionKind::ALBUM_V4, &all), self.batch::<meta::Artist>(ExtensionKind::ARTIST_V4, &related));
        let (albums, others) = (albums?, others.unwrap_or_default());
        let mut shelves: Vec<Shelf> = sets
            .iter()
            .map(|(title, uris)| {
                let mut found: Vec<_> = uris.iter().filter_map(|u| albums.get(u).map(|a| (u, a))).collect();
                found.sort_by_key(|(_, a)| std::cmp::Reverse((a.date.year(), a.date.month(), a.date.day())));
                let cards = found.into_iter().map(|(u, a)| Card { sub: format!("{} • {}", a.date.year(), album_type(a)), ..album_card(u.clone(), a) }).collect();
                Shelf { title: title.to_string(), cards }
            })
            .collect();
        shelves.push(Shelf { title: "Similar artists".into(), cards: related.iter().filter_map(|u| others.get(u).map(|x| artist_card(u.clone(), x))).collect() });
        shelves.retain(|s| !s.cards.is_empty());
        let c = artist_card(uri.into(), &a);
        Ok(Page::Artist(Artist { uri: uri.into(), name: c.title, cover: c.cover, bio: a.biography.first().map(|b| plain(b.text())).unwrap_or_default(), top: top.unwrap_or_default(), shelves, label: "Artist".into(), ..about }))
    }

    // ---------- the library ----------

    /// One of the account's saved sets: (what, when it was added), newest first.
    async fn saved(&self, set: &str) -> Res<Vec<(String, i64)>> {
        let s = self.session()?;
        let (mut out, mut token) = (vec![], String::new());
        loop {
            let mut body = vec![];
            wire::text(&mut body, 1, &s.username());
            wire::text(&mut body, 2, set);
            wire::text(&mut body, 3, &token);
            wire::int(&mut body, 4, 300);
            let r = s.spclient().request(&http::Method::POST, "/collection/v2/paging", Some(collection_type()), Some(&body)).await?;
            token.clear();
            for (field, v) in wire::read(&r) {
                match (field, v) {
                    (1, wire::V::Bytes(item)) => {
                        let (mut uri, mut at, mut gone) = (String::new(), 0, false);
                        for (f, v) in wire::read(item) {
                            match (f, v) {
                                (1, wire::V::Bytes(b)) => uri = String::from_utf8_lossy(b).into_owned(),
                                (2, wire::V::Int(n)) => at = n as i64,
                                (3, wire::V::Int(n)) => gone = n != 0,
                                _ => {}
                            }
                        }
                        if !gone {
                            out.push((uri, at));
                        }
                    }
                    (2, wire::V::Bytes(b)) => token = String::from_utf8_lossy(b).into_owned(),
                    _ => {}
                }
            }
            if token.is_empty() || out.len() > 20_000 {
                break;
            }
        }
        out.sort_by_key(|x| std::cmp::Reverse(x.1));
        Ok(out)
    }

    /// The Liked Songs page, plus the albums saved in the same place.
    async fn liked(&self) -> Res<(Page, Vec<(String, i64)>)> {
        let saved = self.saved("collection").await?;
        let (songs, rest): (Vec<_>, Vec<_>) = saved.into_iter().partition(|x| x.0.starts_with("spotify:track:"));
        let uris: Vec<String> = songs.iter().map(|x| x.0.clone()).collect();
        let added: HashMap<&str, i64> = songs.iter().map(|x| (x.0.as_str(), x.1)).collect();
        let tracks: Vec<Arc<Track>> = self.tracks(&uris).await?.into_iter().map(|t| dated(t, &added)).collect();
        let me = self.session()?.username();
        let name = self.names([me.clone()].into()).await.remove(&me).unwrap_or_default();
        let page = Page::List(List { uri: crate::app::LIKED.into(), kind: Kind::Liked, label: "Playlist".into(), title: "Liked Songs".into(), owner: Named { name, uri: String::new() }, total: tracks.len(), tracks, ..Default::default() });
        Ok((page, rest.into_iter().filter(|x| x.0.starts_with("spotify:album:")).collect()))
    }

    async fn library(&self) -> Res<()> {
        let s = self.session()?;
        let me = s.username();
        let (root, liked, artists, pins, face) = tokio::join!(s.spclient().get_rootlist(0, Some(1000)), self.liked(), self.saved("artist"), self.saved("ylpin"), async { s.spclient().get_user_profile(&me, Some(0), Some(0)).await });
        let face: Value = face.ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let pins: Vec<String> = pins.unwrap_or_default().into_iter().map(|p| p.0).collect();
        let root = SelectedListContent::parse_from_bytes(&root?)?;
        let (page, albums) = liked?;
        let artists: Vec<(String, i64)> = artists.unwrap_or_default().into_iter().filter(|x| x.0.starts_with("spotify:artist:")).collect();
        let added: HashMap<String, i64> = albums.iter().chain(&artists).cloned().chain(root.contents.items.iter().map(|i| (i.uri().to_owned(), i.attributes.timestamp() / 1000))).collect();
        let (albums, artists): (Vec<String>, Vec<String>) = (albums.into_iter().map(|x| x.0).collect(), artists.into_iter().map(|x| x.0).collect());
        let lists: Vec<_> = root.contents.items.iter().zip(&root.contents.meta_items).filter(|(i, m)| i.uri().contains(":playlist:") && !m.attributes.name().is_empty()).collect();
        let owners = lists.iter().map(|(_, m)| m.owner_username().to_owned()).collect();
        let uris: Vec<&str> = root.contents.items.iter().map(|i| i.uri()).collect();
        let (folders, within) = web::folders(&uris);
        let (names, albums_m, artists_m) = tokio::join!(self.names(owners), self.batch::<meta::Album>(ExtensionKind::ALBUM_V4, &albums), self.batch::<meta::Artist>(ExtensionKind::ARTIST_V4, &artists));
        let (albums_m, artists_m) = (albums_m.unwrap_or_default(), artists_m.unwrap_or_default());
        let mut items: Vec<LibItem> = lists
            .iter()
            .map(|(i, m)| {
                let mut cover = attr_cover(&m.attributes);
                if cover.is_empty()
                    && let Some(Page::List(l)) = block_in_place(|| load(&page_file(i.uri())))
                {
                    cover = l.cover;
                }
                LibItem { uri: i.uri().into(), title: m.attributes.name().into(), kind: Kind::Playlist, owner: names.get(m.owner_username()).cloned().unwrap_or_default(), cover, mine: m.owner_username() == me || m.attributes.collaborative(), public: i.attributes.public(), within: within.get(i.uri()).cloned().unwrap_or_default(), ..Default::default() }
            })
            .collect();
        items.extend(folders.into_iter().map(|(uri, title, within, i)| {
            let n = items.iter().filter(|x| x.within == uri).count();
            LibItem { added: root.contents.items[i].attributes.timestamp() / 1000, owner: if n == 1 { "1 playlist".into() } else { format!("{n} playlists") }, uri, title, kind: Kind::Folder, within, ..Default::default() }
        }).collect::<Vec<_>>());
        items.extend(artists.iter().filter_map(|u| artists_m.get(u).map(|a| artist_card(u.clone(), a))).map(|c| LibItem { uri: c.uri, title: c.title, kind: Kind::Artist, cover: c.cover, ..Default::default() }));
        items.extend(albums.iter().filter_map(|u| albums_m.get(u).map(|a| album_card(u.clone(), a))).map(|c| LibItem { uri: c.uri, title: c.title, kind: Kind::Album, owner: c.sub, cover: c.cover, ..Default::default() }));
        for i in &mut items {
            i.pinned = pins.contains(&i.uri);
            i.added = added.get(&i.uri).copied().unwrap_or(i.added);
        }
        let Page::List(l) = &page else { return Ok(()) };
        let lib = Library { me: format!("spotify:user:{me}"), face: face["image_url"].as_str().map(short).unwrap_or_default(), liked_pinned: pins.iter().any(|p| p.contains(":collection")), user: names.get(&me).cloned().unwrap_or(l.owner.name.clone()), items, liked: l.tracks.iter().map(|t| t.uri.clone()).collect() };
        block_in_place(|| {
            save("library.json", &lib);
            save(&page_file(crate::app::LIKED), &page);
        });
        self.say(Ev::Page(page));
        self.say(Ev::Library(lib));
        Ok(())
    }

    /// Runs a change, then loads what it touched again.
    async fn edit(&self, what: &str, uri: &str, job: impl Future<Output = Res<()>>) {
        if let Err(e) = job.await {
            self.trouble(what, e);
        }
        if uri.contains(":playlist:") {
            self.open(uri.to_owned()).await;
        }
        let _ = self.library().await;
    }

    /// Account ids to the names people chose. Remembered, since they hardly ever change.
    async fn names(&self, ids: HashSet<String>) -> HashMap<String, String> {
        static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let _one = LOCK.lock().await;
        let mut known: HashMap<String, String> = block_in_place(|| load("names.json")).unwrap_or_default();
        known.insert("spotify".into(), "Spotify".into());
        let new: Vec<String> = ids.into_iter().filter(|i| !i.is_empty() && !known.contains_key(i)).collect();
        if let Ok(s) = self.session()
            && !new.is_empty()
        {
            let mut jobs = JoinSet::new();
            for id in new {
                let s = s.clone();
                jobs.spawn(async move { (s.spclient().get_user_profile(&id, Some(0), Some(0)).await, id) });
            }
            while let Some(Ok((r, id))) = jobs.join_next().await {
                if let Some(n) = r.ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| v["name"].as_str().map(str::to_owned)) {
                    known.insert(id, n);
                }
            }
            block_in_place(|| save("names.json", &known));
        }
        known
    }

    /// Songs like the ones just played, for when a list ends.
    async fn more(&self, ctx: &str, recent: Vec<String>) -> Res<Vec<Arc<Track>>> {
        let s = self.session()?;
        let req = AutoplayContextRequest { context_uri: Some(ctx.into()), recent_track_uri: recent.clone(), ..Default::default() };
        let c = s.spclient().get_autoplay_context(&req).await?;
        let uris: Vec<String> = c.pages.iter().flat_map(|p| &p.tracks).map(|t| t.uri().to_owned()).filter(|u| !recent.contains(u)).take(40).collect();
        self.tracks(&uris).await
    }

    // ---------- pictures ----------

    async fn picture_file(&self, pic: &str, px: u32) -> Res<Vec<u8>> {
        let id = sized(pic, px);
        let (name, url) = if id.starts_with("https://") {
            (id.replace(|c: char| !c.is_ascii_alphanumeric(), "_"), id.clone())
        } else {
            (id.clone(), format!("https://i.scdn.co/image/{id}"))
        };
        let path = dir().join("img").join(name.chars().rev().take(180).collect::<String>());
        if let Ok(b) = tokio::task::spawn_blocking({
            let path = path.clone();
            move || std::fs::read(path)
        })
        .await?
        {
            return Ok(b);
        }
        let _turn = self.pics.acquire().await?;
        let b = self.http.get(url).send().await?.error_for_status()?.bytes().await?.to_vec();
        let copy = b.clone();
        tokio::task::spawn_blocking(move || std::fs::write(path, copy)); // the picture doesn't wait for the disk
        Ok(b)
    }

    async fn picture(&self, pic: &str, px: u32) -> Res<(Pixels, Option<u32>)> {
        if let Some(path) = pic.strip_prefix("file:").map(str::to_owned) {
            let p = tokio::task::spawn_blocking(move || sound::cover(&path, px)).await?.ok_or("the file has no cover")?;
            let t = tint(&p);
            return Ok((p, Some(t)));
        }
        let b = self.picture_file(pic, px).await?;
        tokio::task::spawn_blocking(move || {
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            }
            let p = decode(&b, px)?;
            let t = tint(&p);
            Ok((p, Some(t)))
        })
        .await?
    }

    // ---------- lyrics ----------

    async fn lyrics(&self, t: &Track) -> Vec<Line> {
        let own = if is_local(&t.uri) { vec![] } else { self.lyrics_spotify(t).await.unwrap_or_default() };
        crate::words::find(&self.http, t, own).await
    }

    async fn lyrics_spotify(&self, t: &Track) -> Res<Vec<Line>> {
        let id = SpotifyId::from_base62(t.uri.rsplit(':').next().unwrap_or_default())?;
        let v: Value = serde_json::from_slice(&self.session()?.spclient().get_lyrics(&id).await?)?;
        if v["lyrics"]["syncType"] == "UNSYNCED" {
            return Ok(vec![]);
        }
        let lines = v["lyrics"]["lines"].as_array().ok_or("no lines")?;
        Ok(lines.iter().filter_map(|l| Some(crate::words::line(l["startTimeMs"].as_str()?.parse().ok()?, l["words"].as_str()?))).collect())
    }
}

// ---------- turning Spotify's answers into ours ----------

fn uri_of(kind: &str, gid: &[u8]) -> String {
    SpotifyId::from_raw(gid).and_then(|i| i.to_base62()).map(|i| format!("spotify:{kind}:{i}")).unwrap_or_default()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn biggest<'a>(sets: impl Iterator<Item = &'a meta::Image>) -> String {
    sets.max_by_key(|i| (i.width(), i.size.map_or(0, |s| [0, -1, 1, 2][s.value().clamp(0, 3) as usize]))).map(|i| hex(i.file_id())).unwrap_or_default()
}

fn album_cover(a: &meta::Album) -> String {
    biggest(a.cover_group.image.iter().chain(&a.cover))
}

fn album_type(a: &meta::Album) -> &'static str {
    match a.type_() {
        meta::album::Type::SINGLE => "Single",
        meta::album::Type::EP => "EP",
        meta::album::Type::COMPILATION => "Compilation",
        _ => "Album",
    }
}

fn album_card(uri: String, a: &meta::Album) -> Card {
    Card { uri, title: a.name().into(), sub: a.artist.first().map(|x| x.name().to_owned()).unwrap_or_default(), cover: album_cover(a), round: false }
}

fn artist_card(uri: String, a: &meta::Artist) -> Card {
    Card { uri, title: a.name().into(), sub: "Artist".into(), cover: biggest(a.portrait_group.image.iter().chain(&a.portrait)), round: true }
}

fn track(uri: String, t: &meta::Track) -> Track {
    Track {
        uri,
        title: t.name().into(),
        artists: t.artist.iter().map(|a| Named { name: a.name().into(), uri: uri_of("artist", a.gid()) }).collect(),
        album: Named { name: t.album.name().into(), uri: uri_of("album", t.album.gid()) },
        ms: t.duration().max(0) as u32,
        explicit: t.explicit(),
        cover: album_cover(&t.album),
        added: 0,
        plays: None,
    }
}

fn dated(t: Arc<Track>, added: &HashMap<&str, i64>) -> Arc<Track> {
    match added.get(t.uri.as_str()) {
        Some(at) if *at != t.added => Arc::new(Track { added: *at, ..(*t).clone() }),
        _ => t,
    }
}

fn attr_cover(a: &ListAttributes) -> String {
    let sized = a.picture_size.iter().find(|p| p.target_name() == "large").or(a.picture_size.last());
    if a.picture().len() == 20 { hex(a.picture()) } else { sized.map(|p| short(p.url())).unwrap_or_default() }
}

/// Picture addresses on Spotify's usual server are kept as just their id.
fn short(url: &str) -> String {
    // other people's playlists come as an address inside Spotify: one picture, or four that make one
    if let Some(four) = url.strip_prefix("spotify:mosaic:") {
        return format!("https://mosaic.scdn.co/640/{}", four.replace(':', ""));
    }
    ["https://i.scdn.co/image/", "spotify:image:"].iter().find_map(|p| url.strip_prefix(p)).unwrap_or(url).to_owned()
}

/// A playlist without its own picture shows its first four covers.
fn mosaic(t: &[Arc<Track>]) -> String {
    let mut c: Vec<&str> = vec![];
    for t in t {
        if t.cover.len() == 40 && !c.contains(&t.cover.as_str()) {
            c.push(&t.cover);
        }
    }
    if c.len() >= 4 { format!("https://mosaic.scdn.co/640/{}", c[..4].concat()) } else { c.first().map(|c| c.to_string()).unwrap_or_default() }
}

/// Descriptions come as HTML: keeps only their words.
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    for (a, b) in [("&quot;", "\""), ("&#x27;", "'"), ("&#39;", "'"), ("&#x2F;", "/"), ("&#x2f;", "/"), ("&lt;", "<"), ("&gt;", ">"), ("&nbsp;", " "), ("&amp;", "&")] {
        out = out.replace(a, b);
    }
    out
}

// ---------- the one message format librespot doesn't bring along ----------

fn collection_type() -> http::HeaderMap {
    let v = http::HeaderValue::from_static("application/vnd.collection-v2.spotify.proto");
    [(http::header::CONTENT_TYPE, v.clone()), (http::header::ACCEPT, v)].into_iter().collect()
}

mod wire {
    pub enum V<'a> {
        Int(u64),
        Bytes(&'a [u8]),
    }

    fn varint(out: &mut Vec<u8>, mut n: u64) {
        while n >= 128 {
            out.push(n as u8 | 128);
            n >>= 7;
        }
        out.push(n as u8);
    }

    pub fn int(out: &mut Vec<u8>, field: u64, n: u64) {
        if n != 0 {
            varint(out, field << 3);
            varint(out, n);
        }
    }

    pub fn bytes(out: &mut Vec<u8>, field: u64, b: &[u8]) {
        varint(out, field << 3 | 2);
        varint(out, b.len() as u64);
        out.extend(b);
    }

    pub fn text(out: &mut Vec<u8>, field: u64, s: &str) {
        if !s.is_empty() {
            bytes(out, field, s.as_bytes());
        }
    }

    /// Splits a message into its fields; stops quietly at anything cut off.
    pub fn read(mut b: &[u8]) -> Vec<(u64, V<'_>)> {
        fn num(b: &mut &[u8]) -> Option<u64> {
            let mut n = 0;
            for i in 0..10 {
                let (c, rest) = b.split_first()?;
                *b = rest;
                n |= ((c & 127) as u64) << (i * 7);
                if c & 128 == 0 {
                    return Some(n);
                }
            }
            None
        }
        let mut out = vec![];
        while let Some(tag) = num(&mut b) {
            let len = match tag & 7 {
                0 => {
                    let Some(n) = num(&mut b) else { break };
                    out.push((tag >> 3, V::Int(n)));
                    continue;
                }
                1 => 8,
                2 => match num(&mut b) {
                    Some(n) => n as usize,
                    None => break,
                },
                5 => 4,
                _ => break,
            };
            if len > b.len() {
                break;
            }
            let (v, rest) = b.split_at(len);
            b = rest;
            out.push((tag >> 3, V::Bytes(v)));
        }
        out
    }
}

// ---------- the saved login, locked to this Windows account ----------

fn load_login() -> Option<Credentials> {
    let b = std::fs::read(dir().join("login.bin")).ok()?;
    serde_json::from_slice(&seal(&b, false)?).ok()
}

fn save_login(c: &Credentials) {
    if let Some(b) = serde_json::to_vec(c).ok().and_then(|j| seal(&j, true)) {
        let _ = std::fs::write(dir().join("login.bin"), b);
    }
}

/// Songs that were played, the oldest first. The list also has headings, and things that were only saved.
fn read_plays(l: &SelectedListContent) -> Vec<(i64, String)> {
    let played = |i: &&librespot_protocol::playlist4_external::Item| i.uri().starts_with("spotify:track:") && i.attributes.timestamp() > 0 && i.attributes.format_attributes.iter().any(|f| f.key() == "recent_type_played");
    let mut v: Vec<_> = l.contents.items.iter().filter(played).map(|i| (i.attributes.timestamp(), i.uri().to_owned())).collect();
    v.sort();
    v
}

fn seal(b: &[u8], lock: bool) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::*;
    let input = CRYPT_INTEGER_BLOB { cbData: b.len() as u32, pbData: b.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if lock { CryptProtectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out) } else { CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out) }.ok()?;
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(out.pbData as _)));
        Some(v)
    }
}

// ---------- housekeeping ----------

/// Reads the newest settings file of the Spotify app. Its login data in there is never looked at.
fn spotify_prefs() -> Prefs {
    let Some(home) = std::env::var_os("APPDATA").map(|a| std::path::PathBuf::from(a).join("Spotify")) else { return Prefs::default() };
    let users = std::fs::read_dir(home.join("Users")).into_iter().flatten().flatten().map(|d| d.path().join("prefs"));
    let user = users.filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p))).max().and_then(|p| std::fs::read_to_string(p.1).ok());
    let mut p = read_prefs(&(user.unwrap_or_default() + "\n" + &std::fs::read_to_string(home.join("prefs")).unwrap_or_default()));
    let banks = std::fs::read_dir(home.join("Users")).into_iter().flatten().flatten().filter_map(|d| std::fs::read(d.path().join("watch-sources.bnk")).ok());
    p.folders = banks.flat_map(|b| read_folders(&b)).filter(|f| std::path::Path::new(f).is_dir()).collect();
    p.folders.sort();
    p.folders.dedup();
    p
}

/// One part of the log of plays: when each began, in ms, with its uri, and the name of the next part.
fn read_play_log(b: &[u8]) -> (Vec<(i64, String)>, String) {
    use wire::V::{Bytes, Int};
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    let (mut plays, mut more) = (vec![], String::new());
    for f in wire::read(b) {
        match f {
            (1, Bytes(play)) => {
                let (mut uri, mut at) = (String::new(), 0);
                for f in wire::read(play) {
                    match f {
                        (2, Bytes(what)) => uri = wire::read(what).iter().find_map(|f| if let (6, Bytes(u)) = f { Some(text(u)) } else { None }).unwrap_or_default(),
                        (3, Bytes(time)) => at = wire::read(time).iter().map(|f| match f { (1, Int(s)) => *s as i64 * 1000, (2, Int(ns)) => *ns as i64 / 1_000_000, _ => 0 }).sum(),
                        _ => {}
                    }
                }
                if at > 0 && !uri.is_empty() {
                    plays.push((at, uri));
                }
            }
            (2, Bytes(m)) => more = text(m),
            _ => {}
        }
    }
    (plays, more)
}

/// The folders in Spotify's list of places with local files: a packed file with each path behind its length.
fn read_folders(b: &[u8]) -> Vec<String> {
    let mut raw = vec![];
    if let Some(at) = b.windows(2).position(|w| w == [0x1f, 0x8b]) {
        let _ = std::io::Read::read_to_end(&mut std::io::Read::take(flate2::read::GzDecoder::new(&b[at..]), 4 << 20), &mut raw); // whatever could be unpacked counts
    }
    let mut out = vec![];
    for i in 1..raw.len().saturating_sub(2) {
        if raw[i].is_ascii_alphabetic() && raw[i + 1..].starts_with(b":\\") {
            let long = (i > 1 && raw[i - 2] >= 0x80).then(|| (raw[i - 2] & 0x7f) as usize | (raw[i - 1] as usize) << 7);
            let path = |n: usize| raw.get(i..i + n).and_then(|p| std::str::from_utf8(p).ok()).filter(|p| p.len() > 2 && !p.contains(|c: char| c.is_control()));
            out.extend(long.and_then(path).or_else(|| path(raw[i - 1] as usize)).map(str::to_owned));
        }
    }
    out
}

fn read_prefs(s: &str) -> Prefs {
    let get = |k: &str| s.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).map(|v| v.trim().trim_matches('"'));
    Prefs {
        volume: get("app.player.volume").and_then(|v| v.parse::<f32>().ok()).map(|v| (v / 65_535.0).clamp(0.0, 1.0)),
        leveled: get("audio.normalize_v2").and_then(|v| v.parse().ok()),
        startup: get("app.autostart-mode").map(|v| v != "off"),
        crossfade: get("audio.crossfade_v2").map(|on| if on == "true" { get("audio.crossfade.time_v2").and_then(|v| v.parse::<u32>().ok()).map_or(5, |ms| (ms / 1000).clamp(1, 12) as u8) } else { 0 }),
        folders: vec![],
    }
}

/// Windows' own window for choosing a folder, or Spotify's history file.
fn pick(folder: bool) -> Option<String> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_FORCEFILESYSTEM | if folder { FOS_PICKFOLDERS } else { Default::default() }).ok()?;
        if !folder {
            use windows::core::w;
            d.SetFileTypes(&[Common::COMDLG_FILTERSPEC { pszName: w!("Spotify's ZIP or JSON files"), pszSpec: w!("*.zip;*.json") }]).ok()?;
        }
        d.Show(Some(windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow())).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

/// Opens Rustify when Windows starts, or not any more.
fn start_with_windows(on: bool) {
    use windows::Win32::System::Registry::*;
    use windows::core::{HSTRING, w};
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    let Ok(exe) = std::env::current_exe() else { return };
    let v = HSTRING::from(format!("\"{}\"", exe.display()));
    let r = unsafe {
        if on { RegSetKeyValueW(HKEY_CURRENT_USER, key, w!("Rustify"), REG_SZ.0, Some(v.as_ptr() as _), (v.len() as u32 + 1) * 2) } else { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, w!("Rustify")) }
    };
    if on && r.is_err() {
        note(&format!("start with Windows: {r:?}"));
    }
}

/// Keeps the picture folder under the size from the settings by dropping the oldest.
fn trim_pictures() {
    let most = (load::<Settings>("settings.json").unwrap_or_default().cache_mb as u64) << 20;
    let Ok(d) = std::fs::read_dir(dir().join("img")) else { return };
    let mut all: Vec<_> = d.flatten().filter_map(|e| e.metadata().ok().and_then(|m| Some((m.modified().ok()?, m.len(), e.path())))).collect();
    let mut total: u64 = all.iter().map(|x| x.1).sum();
    all.sort();
    for (_, len, path) in all {
        if total < most {
            return;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= len;
        }
    }
}

/// Passes librespot's own warnings on to the log file.
struct Warnings;

impl log::Log for Warnings {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Warn && m.target().starts_with("librespot")
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            note(&format!("{}: {}", r.target(), r.args()));
        }
    }
    fn flush(&self) {}
}

/// What went wrong, for finding problems later. Starts over past 200 KB.
pub fn note(s: &str) {
    let path = dir().join("log.txt");
    let old = std::fs::metadata(&path).is_ok_and(|m| m.len() > 200_000);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).write(true).append(!old).truncate(old).open(path) {
        let _ = std::io::Write::write_all(&mut f, format!("{} {s}\n", crate::app::unix_now()).as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_play_log_is_read() {
        let mut b = vec![];
        for (uri, sec) in [("spotify:track:b", 1_798_000_200u64), ("spotify:track:a", 1_798_000_000)] {
            let (mut time, mut what, mut play) = (vec![], vec![], vec![]);
            wire::int(&mut time, 1, sec);
            wire::int(&mut time, 2, 5_000_000);
            wire::text(&mut what, 1, "spotify:list:play-history:v1");
            wire::text(&mut what, 6, uri);
            wire::text(&mut play, 1, "id");
            wire::bytes(&mut play, 2, &what);
            wire::bytes(&mut play, 3, &time);
            wire::bytes(&mut b, 1, &play);
        }
        wire::text(&mut b, 2, "500");
        let both = vec![(1_798_000_200_005, "spotify:track:b".to_owned()), (1_798_000_000_005, "spotify:track:a".to_owned())];
        assert_eq!(read_play_log(&b), (both.clone(), "500".into()));
        assert_eq!(read_play_log(&b[..b.len() - 9]), (both[..1].to_vec(), String::new()));
    }

    #[test]
    fn plays_are_read_from_the_recents() {
        use librespot_protocol::playlist4_external::{FormatListAttribute, Item};
        let item = |uri: &str, at: i64, kind: &str| {
            let mut i = Item::new();
            i.set_uri(uri.into());
            let a = i.attributes.mut_or_insert_default();
            a.set_timestamp(at);
            let mut f = FormatListAttribute::new();
            f.set_key(kind.into());
            a.format_attributes.push(f);
            i
        };
        let mut l = SelectedListContent::new();
        l.contents.mut_or_insert_default().items = vec![item("spotify:track:b", 20, "recent_type_played"), item("spotify:playlist:x", 20, "recent_type_played"), item("spotify:track:c", 15, "recent_type_saved"), item("spotify:track:a", 10, "recent_type_played")];
        assert_eq!(read_plays(&l), [(10, "spotify:track:a".to_owned()), (20, "spotify:track:b".to_owned())]);
    }

    #[test]
    fn messages_survive_a_round_trip_and_bad_input() {
        let mut b = vec![];
        wire::text(&mut b, 1, "me");
        wire::int(&mut b, 4, 300);
        assert_eq!(b, [10, 2, b'm', b'e', 32, 0xAC, 2]);
        let got = wire::read(&b);
        assert!(matches!(got[0], (1, wire::V::Bytes(b"me"))) && matches!(got[1], (4, wire::V::Int(300))));
        for i in 0..b.len() {
            wire::read(&b[..i]);
        }
        wire::read(&[255; 40]);
    }

    #[test]
    fn login_file_is_unreadable_without_the_account() {
        let locked = seal(b"secret", true).unwrap();
        assert!(!locked.windows(6).any(|w| w == b"secret"));
        assert_eq!(seal(&locked, false).unwrap(), b"secret");
        assert!(seal(b"junk", false).is_none());
    }

    #[test]
    fn spotifys_settings_are_read() {
        let p = read_prefs("audio.normalize_v2=false\r\napp.player.volume=32767\nautologin.username=\"x\"\napp.autostart-mode=\"off\"\n");
        assert_eq!((p.volume.map(|v| (v * 100.0).round()), p.leveled, p.startup), (Some(50.0), Some(false), Some(false)));
        assert_eq!(read_prefs("app.player.volume=loud"), Prefs::default());
        assert_eq!(read_prefs("audio.crossfade_v2=true\naudio.crossfade.time_v2=3000").crossfade, Some(3));
        assert_eq!(read_prefs("audio.crossfade_v2=false\naudio.crossfade.time_v2=3000").crossfade, Some(0));
    }

    #[test]
    fn spotifys_folders_are_read() {
        let long = format!("D:\\{}", "m".repeat(200));
        let mut raw = b"\x0a\x0cC:\\Mein M\xc3\xa4\x12\x01x".to_vec();
        raw[1] = 11; // the path's length in bytes
        raw.extend([0x0a, (long.len() & 0x7f) as u8 | 0x80, (long.len() >> 7) as u8]);
        raw.extend(long.as_bytes());
        let mut z = flate2::write::GzEncoder::new(b"SPCO\x01\x00".to_vec(), Default::default());
        std::io::Write::write_all(&mut z, &raw).unwrap();
        assert_eq!(read_folders(&z.finish().unwrap()), ["C:\\Mein M\u{e4}".to_owned(), long]);
        assert!(read_folders(b"").is_empty() && read_folders(b"SPCO\x1f\x8bnonsense").is_empty());
    }

    #[test]
    fn covers_are_read_in_every_form() {
        assert_eq!(short("https://i.scdn.co/image/ab67"), "ab67");
        assert_eq!(short("spotify:image:ab67"), "ab67");
        assert_eq!(short("spotify:mosaic:a1:b2:c3:d4"), "https://mosaic.scdn.co/640/a1b2c3d4");
        assert_eq!(short(""), "");
    }

    #[test]
    fn descriptions_lose_their_markup() {
        assert_eq!(plain("a <a href=\"x\">b</a> &amp; c"), "a b & c");
    }

    /// Talks to the real account, silently and without changing anything in it. Prints only counts and times.
    /// Needs RUSTIFY_DATA to hold a copy of a logged-in data folder: `cargo test --release account -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn account() {
        use std::time::Instant;
        let p = spotify_prefs();
        println!("Spotify app: {} folders of local files, crossfade {:?}", p.folders.len(), p.crossfade);
        println!("{} files in them", sound::scan(&p.folders).len());
        let (tx, rx) = std::sync::mpsc::channel();
        let (etx, erx) = std::sync::mpsc::channel();
        std::thread::spawn(move || run(rx, etx, || {}));
        let send = |c: Cmd| tx.send(c).unwrap();
        let start = Instant::now();
        let wait = |what: &str, secs: u64, f: &mut dyn FnMut(Ev) -> Option<String>| {
            let t = Instant::now();
            while let Ok(e) = erx.recv_timeout(Duration::from_secs(secs).saturating_sub(t.elapsed())) {
                if let Some(s) = f(e) {
                    println!("{what}: {:.0} ms, {s}", t.elapsed().as_secs_f32() * 1000.0);
                    return true;
                }
            }
            println!("{what}: NOTHING after {secs} s");
            false
        };
        assert!(wait("login", 20, &mut |e| matches!(e, Ev::Ready(_)).then(String::new)));
        let mut lib = Library::default();
        wait("library", 20, &mut |e| if let Ev::Library(l) = e { lib = l; Some(format!("{} items, {} pinned, {} mine, face {}", lib.items.len(), lib.items.iter().filter(|i| i.pinned).count(), lib.items.iter().filter(|i| i.mine).count(), !lib.face.is_empty())) } else { None });
        println!("ready after {:.1} s", start.elapsed().as_secs_f32());
        send(Cmd::Home);
        wait("home", 12, &mut |e| if let Ev::Home(h) = e { Some(format!("{:?}", h.iter().map(|s| s.cards.len()).collect::<Vec<_>>())) } else { None });
        send(Cmd::Browse);
        let mut genre = NEW.to_owned();
        wait("browse", 25, &mut |e| if let Ev::Browse(t) = e { genre = t.get(8).map_or(genre.clone(), |t| t.uri.clone()); Some(format!("{} tiles, {} with pictures", t.len(), t.iter().filter(|t| !t.cover.is_empty()).count())) } else { None });
        let mut album = String::new();
        for q in ["hello", "daft punk", "zzqqxxyy"] {
            send(Cmd::Search(q.into()));
            let (t, mut steps) = (std::time::Instant::now(), 0); // songs, then their artists' pictures, then the rest
            wait("search", 12, &mut |e| match e {
                Ev::Found(_, f) => {
                    steps += 1;
                    if f.people.is_empty() && !f.tracks.is_empty() && steps < 3 {
                        println!("  {} ms: {} songs, {} artists", t.elapsed().as_millis(), f.tracks.len(), f.artists.len());
                        return None;
                    }
                    album = f.albums.first().map_or(album.clone(), |a| a.uri.clone());
                    let pics = f.tracks.iter().filter(|t| !t.cover.is_empty()).count();
                    Some(format!("{} songs ({pics} covers, {} play counts), {} artists, {} albums, {} playlists, {} people", f.tracks.len(), f.tracks.iter().filter(|t| t.plays.is_some()).count(), f.artists.len(), f.albums.len(), f.playlists.len(), f.people.len()))
                }
                Ev::Say(s) => Some(s),
                _ => None,
            });
        }
        for uri in [album, "spotify:artist:4tZwfgrHOc3mvqYlEYSvVi".into(), lib.me.clone()] {
            for _ in 0..2 {
                send(Cmd::Open(uri.clone()));
                wait("page", 12, &mut |e| match e {
                    Ev::Page(Page::List(l)) => Some(format!("album, {} songs, cover {}", l.tracks.len(), !l.cover.is_empty())),
                    Ev::Page(Page::Artist(a)) => Some(format!("artist, {} top, {:?}", a.top.len(), a.shelves.iter().map(|s| s.cards.len()).collect::<Vec<_>>())),
                    _ => None,
                });
            }
        }
        for uri in [genre, NEW.into(), "spotify:page:nothing".into()] {
            send(Cmd::Open(uri));
            wait("shelves", 12, &mut |e| match e {
                Ev::Page(Page::Shelves(n, s)) => Some(format!("{}, cards {:?}, covers {}", !n.name.is_empty(), s.iter().map(|s| s.cards.len()).collect::<Vec<_>>(), s.iter().flat_map(|s| &s.cards).filter(|c| !c.cover.is_empty()).count())),
                Ev::NoPage(_) => Some("no such page".into()),
                _ => None,
            });
        }
        if let Some(i) = lib.items.iter().find(|i| i.mine && i.kind == Kind::Playlist) {
            send(Cmd::Suggest(i.uri.clone(), vec![]));
            wait("suggestions", 12, &mut |e| if let Ev::Suggest(_, t) = e { Some(t.len().to_string()) } else { None });
        }
        let mut songs = vec![];
        send(Cmd::Open(crate::app::LIKED.into()));
        wait("liked", 12, &mut |e| if let Ev::Page(Page::List(l)) = e { songs = l.tracks; Some(format!("{}, {} with play counts", songs.len(), songs.iter().filter(|t| t.plays.is_some()).count())) } else { None });
        for t in songs.iter().take(6) {
            send(Cmd::Lyrics(t.clone()));
            wait("lyrics", 12, &mut |e| if let Ev::Lyrics(_, l) = e { Some(format!("{} lines, {} timed word by word", l.len(), l.iter().filter(|x| !x.words.is_empty()).count())) } else { None });
        }
        send(Cmd::Credits(songs[0].uri.clone(), true));
        wait("credits", 12, &mut |e| if let Ev::Credits(_, c) = e { Some(format!("{} people, {} with a page, most jobs {}", c.len(), c.iter().filter(|c| !c.uri.is_empty()).count(), c.iter().map(|c| c.roles.matches('•').count() + 1).max().unwrap_or(0))) } else { None });
        send(Cmd::Open(songs[0].artists[0].uri.clone()));
        wait("artist", 12, &mut |e| if let Ev::Page(Page::Artist(a)) = e { Some(format!("{} listeners, verified {}, header {}, bio {}", a.listeners, a.verified, !a.header.is_empty(), a.bio.len())) } else { None });
        send(Cmd::Account);
        wait("account", 12, &mut |e| if let Ev::Account(a) = e { Some(format!("plan {}, country {}, mail {:?}, language {}, following {}", !a.plan.is_empty(), !a.country.is_empty(), a.mail_ok, !a.language.is_empty(), a.following > 0)) } else { None });
        let friend = std::cell::RefCell::new(String::new());
        send(Cmd::Friends);
        wait("who", 15, &mut |e| if let Ev::Friends(f) = e { *friend.borrow_mut() = f.first().map_or(String::new(), |f| f.uri.clone()); Some(f.len().to_string()) } else { None });
        send(Cmd::Open(friend.borrow().clone()));
        wait("someone's profile", 12, &mut |e| if let Ev::Page(Page::Artist(a)) = e { let c: Vec<_> = a.shelves.iter().flat_map(|s| &s.cards).collect(); Some(format!("followed {:?}, {} cards, {} with a cover, odd {}", a.followed, c.len(), c.iter().filter(|c| !c.cover.is_empty()).count(), c.iter().filter(|c| c.cover.starts_with("spotify:")).count())) } else { None });
        send(Cmd::Friends);
        wait("friends", 15, &mut |e| if let Ev::Friends(f) = e { Some(format!("{}, {} live, {} with recent artists", f.len(), f.iter().filter(|f| f.song.is_some()).count(), f.iter().filter(|f| !f.recent.is_empty()).count())) } else { None });
        send(Cmd::More(songs[0].uri.clone(), songs.iter().take(5).map(|t| t.uri.clone()).collect()));
        wait("similar songs", 12, &mut |e| if let Ev::More(_, t) = e { Some(t.len().to_string()) } else { None });
    }

    /// The short loops of the liked songs, from the real account. Only reads.
    #[test]
    #[ignore]
    fn loops() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (etx, erx) = std::sync::mpsc::channel();
        std::thread::spawn(move || run(rx, etx, || {}));
        let l: Library = load("library.json").unwrap();
        let t = std::time::Instant::now();
        while !matches!(erx.recv_timeout(Duration::from_secs(25)).expect("no library"), Ev::Library(_)) {}
        // a quick run through ten songs, of which only the last counts, then one every five seconds
        let songs: Vec<_> = l.liked.iter().take(13).cloned().collect();
        std::thread::spawn(move || {
            for (i, u) in songs.into_iter().enumerate() {
                tx.send(Cmd::Film(u, 0.5)).unwrap();
                std::thread::sleep(Duration::from_secs(if i < 9 { 0 } else { 5 }));
            }
            std::thread::sleep(Duration::from_secs(20));
        });
        let mut n = 0;
        while let Ok(e) = erx.recv_timeout(Duration::from_secs(20).saturating_sub(t.elapsed())) {
            if let Ev::Film(_, f) = e {
                println!("{} x {}, {} frames after {:.1} s", f.w, f.h, f.frames.len(), t.elapsed().as_secs_f32());
                let p = &f.frames[f.frames.len() / 2];
                let mut out = format!("P6 {} {} 255\n", f.w, f.h).into_bytes();
                p.chunks(4).for_each(|c| out.extend([c[2], c[1], c[0]]));
                std::fs::write(dir().join(format!("loop{n}.ppm")), out).unwrap();
                n += 1;
            }
        }
        println!("{n} loops");
        assert!((1..=4).contains(&n));
    }

    /// The plays on every device, from the real account. Only reads.
    #[test]
    #[ignore]
    fn listening() {
        let mut s: crate::stats::Stats = load("stats.json").unwrap_or_default();
        let (_tx, rx) = std::sync::mpsc::channel();
        let (etx, erx) = std::sync::mpsc::channel();
        std::thread::spawn(move || run(rx, etx, || {}));
        let t = std::time::Instant::now();
        let (older, new) = loop {
            if let Ev::Plays(n, w) = erx.recv_timeout(Duration::from_secs(25).saturating_sub(t.elapsed())).expect("no plays") {
                break (n, w);
            }
        };
        println!("{} older and {} plays after {:.1} s", older.len(), new.len(), t.elapsed().as_secs_f32());
        s.played(older, new, crate::stats::local_day);
        for w in &s.weeks {
            println!("{}: {} min, {} songs, {} plays, days {:?}", crate::stats::week_name(w.monday), w.ms() / 60_000, w.count, w.songs.iter().map(|s| s.plays).sum::<u32>(), w.days.map(|d| d / 60_000));
        }
        save("stats.json", &s);
    }

    /// Makes a playlist called "Rustify test" in the real account, changes it, and takes it away again. Saves and forgets one album. Touches nothing else.
    #[test]
    #[ignore]
    fn editing() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (etx, erx) = std::sync::mpsc::channel();
        std::thread::spawn(move || run(rx, etx, || {}));
        let send = |c: Cmd| tx.send(c).unwrap();
        let wait = |what: &str, f: &mut dyn FnMut(Ev) -> bool| {
            let t = std::time::Instant::now();
            while let Ok(e) = erx.recv_timeout(Duration::from_secs(12).saturating_sub(t.elapsed())) {
                if let Ev::Say(s) = &e {
                    println!("  says: {s}");
                }
                if f(e) {
                    println!("{what}: ok after {:.1} s", t.elapsed().as_secs_f32());
                    return true;
                }
            }
            println!("{what}: FAILED");
            false
        };
        let song = |n: usize| ["spotify:track:4uLU6hMCjMI75M1A2tKUQC", "spotify:track:11dFghVXANMlKmJXsNCbNl"][n].to_owned();
        assert!(wait("library", &mut |e| matches!(e, Ev::Library(_))));
        let clean = |erx: &std::sync::mpsc::Receiver<Ev>| {
            send(Cmd::Import);
            let mut left = vec![];
            for _ in 0..8 {
                let Some(l) = erx.iter().find_map(|e| if let Ev::Library(l) = e { Some(l) } else { None }) else { return };
                left = l.items.into_iter().filter(|i| (i.mine || i.kind == Kind::Folder) && ["Rustify test", "Rustify test 2"].contains(&i.title.as_str())).map(|i| i.uri).collect::<Vec<_>>();
                match left.first() {
                    Some(u) if u.starts_with("folder:") => send(Cmd::Folder(FolderEdit::Drop(u.clone()))),
                    Some(u) => send(Cmd::Keep(u.clone(), false)), // answers with a new library
                    None => break,
                }
            }
            println!("test playlists and folders left in the account: {}", left.len());
        };
        clean(&erx);
        let mut uri = String::new();
        send(Cmd::Create("Rustify test".into(), vec![song(0)]));
        if !wait("create", &mut |e| if let Ev::Open(u) = e { uri = u; true } else { false }) {
            return;
        }
        let mine = |e: &Ev, f: &dyn Fn(&List) -> bool| matches!(e, Ev::Page(Page::List(l)) if l.uri == uri && f(l));
        send(Cmd::AddTo(uri.clone(), vec![song(1)]));
        wait("add", &mut |e| mine(&e, &|l| l.tracks.len() == 2 && l.mine));
        send(Cmd::TakeFrom(uri.clone(), vec![(song(0), 0)]));
        wait("take out", &mut |e| mine(&e, &|l| l.tracks.len() == 1 && l.tracks[0].uri == song(1)));
        send(Cmd::Describe(uri.clone(), "Rustify test 2".into(), "x & y".into()));
        wait("rename", &mut |e| mine(&e, &|l| l.title == "Rustify test 2" && l.desc.starts_with('x')));
        for on in [true, false] {
            send(Cmd::Public(uri.clone(), on));
            wait(if on { "public" } else { "private" }, &mut |e| matches!(e, Ev::Library(l) if l.items.iter().any(|i| i.uri == uri && i.public == on)));
        }
        let f = "folder:52757374696679aa".to_owned();
        let steps = [
            ("new folder", FolderEdit::New(f.clone(), "Rustify test".into(), Some(uri.clone())), f.as_str(), "Rustify test"),
            ("out of it", FolderEdit::Put(uri.clone(), String::new()), "", "Rustify test"),
            ("into it", FolderEdit::Put(uri.clone(), f.clone()), &f, "Rustify test"),
            ("rename folder", FolderEdit::Rename(f.clone(), "Rustify test 2".into()), &f, "Rustify test 2"),
            ("drop folder", FolderEdit::Drop(f.clone()), "", ""),
        ];
        for (what, e, within, name) in steps {
            send(Cmd::Folder(e));
            wait(what, &mut |e| {
                let Ev::Library(l) = e else { return false };
                let (list, folder) = (l.items.iter().find(|i| i.uri == uri), l.items.iter().find(|i| i.uri == f));
                list.is_some_and(|i| i.within == within) && folder.map_or("", |f| &f.title) == name
            });
        }
        // an album nobody has saved here, in and out again
        let album = "spotify:album:4LH4d3cOWNNsVw41Gqt2kv";
        for on in [true, false] {
            send(Cmd::Keep(album.into(), on));
            let mut tries = 0;
            wait(if on { "save album" } else { "forget album" }, &mut |e| {
                let Ev::Library(l) = e else { return false };
                tries += 1;
                let ok = l.items.iter().any(|i| i.uri == album) == on;
                if !ok && tries < 5 {
                    std::thread::sleep(Duration::from_secs(1));
                    send(Cmd::Import);
                }
                ok
            });
        }
        clean(&erx);
    }

    /// Starts a Jam in the real account, looks at its link and ends it at once. Leaves a running Jam alone.
    #[test]
    #[ignore]
    fn jam_for_a_moment() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (etx, erx) = std::sync::mpsc::channel();
        std::thread::spawn(move || run(rx, etx, || {}));
        let send = |c: Cmd| tx.send(c).unwrap();
        let jam = || {
            let t = std::time::Instant::now();
            while let Ok(e) = erx.recv_timeout(Duration::from_secs(12).saturating_sub(t.elapsed())) {
                match e {
                    Ev::Jam(j) => return j,
                    Ev::Say(s) => println!("says: {s}"),
                    _ => {}
                }
            }
            None
        };
        while !matches!(erx.recv_timeout(Duration::from_secs(12)).unwrap(), Ev::Ready(_)) {}
        send(Cmd::Jam(false));
        let old = jam();
        let j = match &old {
            Some(j) => j.clone(),
            None => {
                send(Cmd::Jam(true));
                let Some(j) = jam() else { return println!("start: FAILED") };
                j
            }
        };
        println!("link on {}, {} characters, {} people, mine {}", j.link.split('/').nth(2).unwrap_or_default(), j.link.len(), j.people.len(), j.mine);
        let to = tokio::runtime::Runtime::new().unwrap().block_on(async {
            let r = reqwest::Client::builder().user_agent("Rustify").build().unwrap().get(&j.link).send().await.unwrap();
            let u = r.url().clone();
            let first = u.path().split('/').nth(1).unwrap_or_default().to_owned();
            format!("{} {}/{first}/...", r.status(), u.host_str().unwrap_or_default())
        });
        println!("the link leads to: {to}");
        if old.is_some() {
            return println!("that Jam was there before, left alone");
        }
        send(Cmd::EndJam(j.id, j.mine));
        println!("ended: {}", jam().is_none());
        send(Cmd::Jam(false));
        println!("still there: {}", jam().is_some());
    }
}
