//! The sound: Spotify's own background player (Soloist), started and steered by Rustify through its local interface.
//! Rustify keeps the queue; Soloist gets one song at a time plus the one after it, so changes are gapless.
use crate::backend::{Ev, note};
use crate::model::dir;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::{Notify, mpsc};
use tokio_tungstenite::tungstenite::Message;

#[derive(Clone, PartialEq, Debug)]
pub enum Status {
    /// Not set up: needs the user's own key from Spotify.
    NeedKey,
    Working(&'static str),
    /// Runs, but hasn't been picked in the Spotify app yet.
    Pair,
    Ready,
}

#[derive(Debug)]
pub enum Do {
    Play(String, u32),
    Queue(String),
    /// A file from this PC follows, which Soloist can't play: the song is over that much early, so both can blend.
    Leave,
    Pause,
    Resume,
    Seek(u32),
    Volume(f32),
    /// Soloist restarts for these.
    Tune(Tune),
    /// Drop the key and the pairing.
    Forget,
    /// End Soloist for good.
    End,
}

/// What Soloist only reads when it starts.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Tune {
    /// Evens out quiet and loud songs: 0 off, 1 quiet, 2 normal, 3 loud.
    pub leveling: u8,
    /// Seconds in which one song blends into the next, 0 to 12.
    pub fade: u8,
    /// How good Spotify's songs sound: see `QUALITY`.
    pub quality: u8,
}

/// What can be chosen, and Spotify's number for it.
pub const QUALITY: [(&str, u8); 3] = [("High", 3), ("Very high", 4), ("Lossless", 5)];

const HOME: &str = "https://soloist-builds.spotifycdn.com/soloist_release_windows_x86_64.zip";
/// How long before the end of a song the next one is handed over, in milliseconds. Enough for it to load.
const HAND_OVER: u32 = 20_000;

fn home() -> PathBuf {
    dir().join("soloist")
}

// ---------- the rules, free of any network so they can be tested ----------

/// Turns wishes into Soloist's commands and its events into ours.
/// Soloist keeps songs handed to it until they're played, even when something else is started, and moves on by itself
/// at the end of a song. So nothing counts as playing until Soloist confirms it, and leftovers are cleared before every start.
#[derive(Default)]
struct Rules {
    /// How good the song sounds, as Soloist calls it, and its bits per sample.
    quality: (String, u8),
    /// The song Rustify wants, and the one Soloist is really on (it may swap in another release of the same song).
    cur: String,
    real: String,
    /// What the last play command asked for: Soloist's context as long as nobody else picks something.
    mine: String,
    ctx: String,
    /// The song handed over to follow this one, and everything waiting in Soloist's own queue.
    queued: Option<String>,
    line: Vec<String>,
    /// Asked for a song that hasn't started yet: since when, and songs that may flash by before it.
    waiting: Option<(Instant, Vec<String>)>,
    /// Soloist went to a song nobody here asked for. Its context tells whether a person picked it.
    odd: Option<Instant>,
    seek: u32,
    want: bool,
    playing: bool,
    /// Loaded and not run out, so the same song can start over by jumping to its beginning.
    live: bool,
    ms: u32,
    len: u32,
    at: Option<Instant>,
    handed: bool,
    active: bool,
    /// The song was picked in Spotify itself, which also decides what follows it.
    outside: bool,
    /// When Soloist's own shuffle and repeat were last switched off.
    plain: Option<Instant>,
    /// How long songs blend, in milliseconds: the next one starts that much early.
    fade: u32,
    /// This song is called over early, see `Do::Leave`.
    leave: bool,
    /// Its queue has been seen once, so whatever is new from now on was added by somebody.
    seen: bool,
}

fn cmd(name: &str) -> Value {
    json!({"type": "command", "command": name})
}

/// Rustify decides the order of songs, so Soloist's own shuffle and repeat stay off.
fn plain() -> Vec<Value> {
    ["set_shuffle", "set_repeat_track", "set_repeat_context"].iter().map(|c| json!({"type": "command", "command": c, "enabled": false})).collect()
}

impl Rules {
    fn pos(&self, now: Instant) -> u32 {
        self.ms + if self.playing { self.at.map_or(0, |t| now.saturating_duration_since(t).as_millis() as u32) } else { 0 }
    }

    fn near_end(&self, now: Instant) -> bool {
        self.len > 0 && self.pos(now) + 3000 + self.fade >= self.len
    }

    fn wish(&mut self, d: Do, now: Instant) -> Vec<Value> {
        self.leave = matches!(d, Do::Leave) || self.leave && !matches!(d, Do::Play(..) | Do::Queue(_));
        match d {
            Do::Play(uri, ms) => {
                let mut out = vec![];
                if !self.active {
                    out.push(cmd("activate"));
                }
                self.outside = false;
                self.odd = None;
                self.want = true;
                if uri == self.real && self.live && self.waiting.is_none() {
                    // the same song again
                    (self.cur, self.ms, self.at, self.handed) = (uri, ms, Some(now), self.queued.is_some());
                    out.push(json!({"type": "command", "command": "seek", "position_ms": ms}));
                    out.push(cmd("play"));
                    return out;
                }
                let mut left = std::mem::take(&mut self.line);
                left.extend(self.queued.take().filter(|q| !left.contains(q)));
                if left.len() == 1 && left[0] == uri && ms == 0 {
                    out.push(cmd("skip_next")); // it's already loaded
                    left.clear();
                } else {
                    out.extend(left.iter().map(|_| cmd("skip_next")));
                    out.push(json!({"type": "command", "command": "play", "uri": uri}));
                    self.mine = uri.clone();
                }
                left.push(self.real.clone());
                self.waiting = Some((now, left));
                (self.cur, self.seek, self.playing, self.handed) = (uri, ms, false, false);
                (self.ms, self.len, self.at) = (ms, 0, None);
                self.ctx.clear(); // unknown until Soloist says so again
                out
            }
            // a friend added it over there, so it's in place already
            Do::Queue(uri) if self.queued.is_none() && self.waiting.is_none() && self.line.first() == Some(&uri) => {
                self.queued = Some(uri);
                vec![]
            }
            Do::Queue(uri) => {
                // with leftovers in the line it would come too late: the end of the song starts it instead
                if self.queued.is_some() || self.waiting.is_some() || !self.line.is_empty() || uri == self.real {
                    return vec![];
                }
                self.queued = Some(uri.clone());
                vec![json!({"type": "command", "command": "add_to_queue", "uri": uri})]
            }
            Do::Pause => {
                self.want = false;
                vec![cmd("pause")]
            }
            Do::Resume => {
                self.want = true;
                vec![cmd("play")]
            }
            Do::Seek(ms) => vec![json!({"type": "command", "command": "seek", "position_ms": ms})],
            Do::Forget | Do::End | Do::Tune(_) | Do::Leave => vec![],
            Do::Volume(v) => vec![json!({"type": "command", "command": "set_volume", "volume": (v.clamp(0.0, 1.0) * 100.0).round() as u32})],
        }
    }

    /// Soloist is on this song now. Returns what that means for Rustify, and what to answer.
    fn song(&mut self, uri: &str, now: Instant, ev: &mut Vec<Ev>, out: &mut Vec<Value>) {
        if uri.is_empty() {
            return;
        }
        if let Some((_, passing)) = &self.waiting {
            // another release of the same song shows up under its own id, but in the context that was asked for
            let swapped = self.ctx == self.cur && !passing.iter().any(|p| p == uri);
            if uri != self.cur && !swapped {
                return;
            }
            self.waiting = None;
            self.real = uri.to_owned();
            self.live = true;
            if self.seek > 0 {
                out.push(json!({"type": "command", "command": "seek", "position_ms": self.seek}));
                self.seek = 0;
            }
            return;
        }
        if uri == self.real {
            return;
        }
        let end = self.near_end(now);
        self.real = uri.to_owned();
        self.live = true;
        if self.queued.as_deref() == Some(uri) {
            self.queued = None;
            self.line.retain(|x| x != uri);
            (self.cur, self.ms, self.len, self.at, self.handed, self.outside) = (uri.to_owned(), 0, 0, Some(now), false, false);
            ev.push(Ev::Advanced(uri.to_owned()));
        } else if self.outside {
            self.follow(now, ev);
        } else if end && !self.cur.is_empty() {
            self.odd = None;
            ev.push(Ev::Ended(self.cur.clone()));
        } else {
            self.odd = Some(now);
        }
    }

    /// Someone picked this in Spotify, on a phone or elsewhere, to play here.
    fn follow(&mut self, now: Instant, ev: &mut Vec<Ev>) {
        self.cur = self.real.clone();
        (self.ms, self.len, self.at, self.handed) = (0, 0, Some(now), false);
        (self.outside, self.want, self.queued) = (true, true, None);
        ev.push(Ev::Outside(self.cur.clone()));
    }

    /// Settles a song nobody here asked for. Only a new context means a person chose it; otherwise Soloist wandered off,
    /// and Rustify's own next song takes over.
    fn settle(&mut self, now: Instant, ev: &mut Vec<Ev>) {
        let foreign = !self.ctx.is_empty() && self.ctx != self.mine && !["station", "radio", "autoplay"].iter().any(|w| self.ctx.contains(w));
        if !self.playing || self.odd.is_none() {
            return;
        }
        if foreign {
            self.odd = None;
            self.follow(now, ev);
        } else if !self.cur.is_empty() && self.odd.is_some_and(|t| now.saturating_duration_since(t).as_millis() >= 600) {
            self.odd = None;
            ev.push(Ev::Ended(self.cur.clone()));
        }
    }

    fn status(&mut self, s: &str, now: Instant, ev: &mut Vec<Ev>) {
        let was = self.playing;
        let pos = self.pos(now);
        let end = self.near_end(now);
        self.playing = s == "playing";
        self.live &= s != "idle";
        (self.ms, self.at) = (pos, Some(now));
        if self.waiting.is_some() || self.odd.is_some() || self.cur.is_empty() || s == "buffering" {
            return;
        }
        if self.playing {
            ev.push(Ev::Playing(self.cur.clone(), pos));
        } else if self.want && end && was {
            ev.push(Ev::Ended(self.cur.clone()));
        } else {
            ev.push(Ev::Paused(self.cur.clone(), pos));
        }
    }

    fn position(&mut self, p: &Value, wall: i64, now: Instant) {
        let speed = p["speed"].as_f64().unwrap_or(0.0);
        let age = (wall - p["timestamp_ms"].as_i64().unwrap_or(wall)).clamp(0, 60_000);
        self.ms = (p["position_ms"].as_f64().unwrap_or(0.0) + age as f64 * speed).max(0.0) as u32;
        self.at = Some(now);
    }

    fn news(&mut self, v: &Value, wall: i64, now: Instant) -> (Vec<Ev>, Vec<Value>) {
        let (mut ev, mut out) = (vec![], vec![]);
        let uri = |v: &Value| v["uri"].as_str().unwrap_or_default().to_owned();
        match v["type"].as_str().unwrap_or_default() {
            "auth_state" => {
                let on = v["logged_in"] == true;
                self.active = v["is_active"] == true;
                if on {
                    out = plain();
                    out.push(json!({"type": "command", "command": "get_queue", "limit": 20}));
                }
                ev.push(Ev::Player(if on { Status::Ready } else { Status::Pair }));
            }
            "device_changed" => self.active = v["is_active"] == true,
            "context_changed" => self.ctx = uri(&v["context"]),
            "queue_changed" => {
                let line: Vec<String> = v["upcoming"].as_array().into_iter().flatten().filter(|x| x["source"] == "queue").map(|x| uri(&x["item"])).collect();
                if self.seen && self.waiting.is_none() {
                    // in a Jam, or from a phone: it joins Rustify's own queue
                    ev.extend(line.iter().filter(|u| !self.line.contains(u) && self.queued.as_ref() != Some(u)).map(|u| Ev::Added(u.clone())));
                }
                (self.line, self.seen) = (line, true);
            }
            "track_changed" => {
                self.song(&uri(&v["item"]), now, &mut ev, &mut out);
                self.length(&v["item"]);
            }
            "playback_changed" => self.status(v["status"].as_str().unwrap_or_default(), now, &mut ev),
            "position_sync" => {
                self.position(&v["position"], wall, now);
                if self.waiting.is_none() && self.odd.is_none() && !self.cur.is_empty() && self.playing {
                    ev.push(Ev::Playing(self.cur.clone(), self.ms));
                }
            }
            "playback_state" => {
                self.active = v["is_active"] == true;
                self.ctx = uri(&v["context"]);
                self.song(&uri(&v["item"]), now, &mut ev, &mut out);
                self.length(&v["item"]);
                let q = &v["audio_quality"];
                if let Some(tier) = q["tier"].as_str() {
                    let q = (tier.to_owned(), q["source_bit_depth"].as_u64().unwrap_or(0) as u8);
                    if self.quality != q {
                        self.quality = q.clone();
                        ev.push(Ev::Quality(q.0, q.1));
                    }
                }
                let s = v["status"].as_str().unwrap_or_default();
                if self.waiting.is_none() {
                    if (s == "playing") != self.playing {
                        self.status(s, now, &mut ev);
                    }
                    self.position(&v["position"], wall, now);
                    if self.playing && self.odd.is_none() && !self.cur.is_empty() && !ev.iter().any(|e| matches!(e, Ev::Ended(_))) {
                        ev.push(Ev::Playing(self.cur.clone(), self.ms));
                    }
                }
                let o = &v["options"];
                let odd = o["shuffle"] == true || o["repeat"].as_str().is_some_and(|r| r != "off");
                if odd && !self.outside && self.plain.is_none_or(|t| now.saturating_duration_since(t).as_secs() >= 2) {
                    self.plain = Some(now);
                    out.extend(plain());
                }
            }
            "error" => {
                let m = v["message"].as_str().unwrap_or_default();
                note(&format!("player: {m}"));
                if m.contains("authentication") {
                    ev.push(Ev::Player(Status::Pair));
                } else if self.waiting.take().is_some() {
                    ev.push(Ev::Missing(self.cur.clone()));
                }
            }
            _ => {}
        }
        if matches!(v["type"].as_str(), Some("playback_state" | "context_changed")) {
            self.settle(now, &mut ev);
        }
        (ev, out)
    }

    fn length(&mut self, item: &Value) {
        if self.waiting.is_none()
            && let Some(ms) = item["decorations"]["playback"]["duration_ms"].as_f64()
        {
            self.len = ms as u32;
        }
    }

    /// How long until a file has to start blending in.
    fn due(&self, now: Instant) -> Option<Duration> {
        let on = self.leave && self.fade > 0 && self.playing && self.waiting.is_none() && self.odd.is_none() && self.len > 0;
        on.then(|| Duration::from_millis(self.len.saturating_sub(self.pos(now)).saturating_sub(self.fade) as u64))
    }

    fn busy(&self) -> bool {
        self.playing || self.waiting.is_some()
    }

    /// Looks once a second whether the next song is due, and whether something got stuck.
    fn tick(&mut self, now: Instant) -> Vec<Ev> {
        let mut ev = vec![];
        self.settle(now, &mut ev);
        if self.waiting.as_ref().is_some_and(|w| now.saturating_duration_since(w.0).as_secs() >= 10) {
            self.waiting = None;
            note("player: a song didn't start");
            ev.push(Ev::Missing(self.cur.clone()));
        }
        // late, so that songs queued or shuffled meanwhile still count
        let left = self.len.saturating_sub(self.pos(now));
        if !self.handed && !self.outside && self.playing && self.waiting.is_none() && !self.cur.is_empty() && (2000..=HAND_OVER).contains(&left) {
            self.handed = true;
            ev.push(Ev::Soon);
        }
        ev
    }
}

// ---------- getting it, starting it, talking to it ----------

pub struct Player {
    tx: mpsc::UnboundedSender<Do>,
    /// Set once the key is saved, to start without a restart.
    begin: Arc<Notify>,
}

impl Player {
    pub fn start(say: impl Fn(Ev) + Send + Sync + 'static, http: reqwest::Client, volume: f32, tune: Tune) -> Player {
        let (tx, rx) = mpsc::unbounded_channel();
        let begin = Arc::new(Notify::new());
        tokio::spawn(run(rx, begin.clone(), say, http, volume, tune));
        Player { tx, begin }
    }

    pub fn send(&self, d: Do) {
        let _ = self.tx.send(d);
    }

    /// Downloads Soloist from Spotify if needed and gives it the user's own key. The key goes in through its
    /// input, never on a command line, and only Soloist keeps it.
    pub async fn set_up(&self, key: &str, http: &reqwest::Client) -> Result<(), String> {
        let key = key.trim();
        if key.is_empty() || key.len() > 4096 || !key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("That doesn't look like a Soloist key".into());
        }
        if !exe().exists() {
            install(http).await.map_err(|e| {
                note(&format!("downloading Soloist: {e}"));
                "Downloading Soloist didn't work, please try again".to_string()
            })?;
        }
        let run = async {
            let mut c = hidden(exe()).args(["setup-api-key", "--data-dir"]).arg(home().join("data")).stdin(Stdio::piped()).spawn()?;
            let mut to = c.stdin.take().unwrap();
            to.write_all(format!("{key}\n").as_bytes()).await?;
            drop(to);
            c.wait().await
        };
        match run.await {
            Ok(s) if s.success() => {
                let _ = std::fs::write(home().join("ready"), "");
                self.begin.notify_one();
                Ok(())
            }
            other => {
                note(&format!("saving the key: {other:?}"));
                Err("Soloist didn't accept that key".into())
            }
        }
    }
}

fn exe() -> PathBuf {
    home().join("bin").join("soloist.exe")
}

fn hidden(p: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut c = Command::new(p);
    c.creation_flags(0x08000000).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true); // no console window
    c
}

/// Soloist keeps the key and the pairing in its data folder, so both go together.
fn forget() {
    let _ = std::fs::remove_file(home().join("ready"));
    let _ = std::fs::remove_dir_all(home().join("data"));
}

async fn install(http: &reqwest::Client) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let (zip, new, bin) = (home().join("soloist.zip"), home().join("new"), home().join("bin"));
    let _ = std::fs::remove_dir_all(&new);
    std::fs::create_dir_all(&new)?;
    let b = http.get(HOME).timeout(Duration::from_secs(300)).send().await?.error_for_status()?.bytes().await?;
    std::fs::write(&zip, b)?;
    let tar = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into())).join("System32\\tar.exe"); // Windows' own unzipper
    let ok = hidden(tar).arg("-xf").arg(&zip).arg("-C").arg(&new).status().await?.success();
    let _ = std::fs::remove_file(&zip);
    // the program may sit in a folder inside the archive
    let from = std::iter::once(new.clone()).chain(std::fs::read_dir(&new)?.flatten().map(|e| e.path())).find(|p| p.join("soloist.exe").is_file());
    let (true, Some(from)) = (ok, from) else { return Err("the download was incomplete".into()) };
    let _ = std::fs::remove_dir_all(&bin);
    std::fs::rename(from, bin)?;
    let _ = std::fs::remove_dir_all(&new);
    Ok(())
}

/// Crossfade and quality have no switch on Soloist's command line. It reads the same lines from its settings as the Spotify app does.
fn prefs(data: &std::path::Path, tune: &Tune) {
    for f in std::fs::read_dir(data.join("settings").join("Users")).into_iter().flatten().flatten().map(|d| d.path().join("prefs")) {
        let Ok(old) = std::fs::read_to_string(&f) else { continue };
        let new = tuned(&old, tune.fade, QUALITY[tune.quality.min(2) as usize].1);
        if new == old {
            continue;
        }
        let tmp = f.with_extension("rustify");
        if std::fs::write(&tmp, new).and_then(|_| std::fs::rename(&tmp, &f)).is_err() {
            note("crossfade and quality: the setting couldn't be written");
        }
    }
}

/// The settings with crossfade and quality as wished. Spotify takes them over once, so its notes about having done that go as well.
fn tuned(old: &str, secs: u8, quality: u8) -> String {
    let cross = secs > 0 || old.contains("audio.crossfade_v2=");
    let ours = |l: &str| (cross && l.starts_with("audio.crossfade")) || l.starts_with("audio.play_bitrate_") || l.starts_with("audio.non_metered_quality_migrated");
    let mut s: String = old.lines().filter(|l| !ours(l)).map(|l| format!("{l}\n")).collect();
    if cross {
        s += &format!("audio.crossfade_v2={}\naudio.crossfade.time_v2={}\n", secs > 0, secs as u32 * 1000);
    }
    s + &format!("audio.play_bitrate_enumeration={quality}\naudio.play_bitrate_non_metered_enumeration={quality}\naudio.play_bitrate_non_metered_migrated=true\n")
}

/// Windows ends Soloist together with Rustify, even after a crash.
fn tie(c: &tokio::process::Child) {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::*;
    static JOB: std::sync::OnceLock<isize> = std::sync::OnceLock::new();
    unsafe {
        let job = *JOB.get_or_init(|| {
            let Ok(j) = CreateJobObjectW(None, None) else { return 0 };
            let mut l = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            l.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let _ = SetInformationJobObject(j, JobObjectExtendedLimitInformation, &l as *const _ as _, size_of_val(&l) as u32);
            j.0 as isize
        });
        if let Some(h) = c.raw_handle()
            && job != 0
        {
            let _ = AssignProcessToJobObject(HANDLE(job as _), HANDLE(h));
        }
    }
}

async fn run(mut rx: mpsc::UnboundedReceiver<Do>, begin: Arc<Notify>, say: impl Fn(Ev), http: reqwest::Client, mut volume: f32, mut tune: Tune) {
    let mut wait = 1;
    loop {
        if !home().join("ready").exists() || !exe().exists() {
            say(Ev::Player(Status::NeedKey));
            loop {
                tokio::select! {
                    _ = begin.notified() => break,
                    d = rx.recv() => match d {
                        None => return,
                        Some(Do::Volume(v)) => volume = v,
                        Some(Do::Tune(n)) => tune = n,
                        Some(Do::Forget) => forget(),
                        Some(Do::End) => return say(Ev::Silent),
                        Some(Do::Play(uri, ms)) => say(Ev::Paused(uri, ms)),
                        _ => {}
                    }
                }
            }
        }
        say(Ev::Player(Status::Working("Starting the player")));
        let started = Instant::now();
        let was = tune;
        match session(&mut rx, &say, &mut volume, &mut tune).await {
            Ok(()) => return,
            Err(_) if tune != was => continue, // restarts at once with the new setting
            Err(e) => note(&format!("player stopped: {e}")),
        }
        if std::fs::remove_file(home().join("expired")).is_ok() {
            // Spotify's builds run out after 90 days; the next one is fetched the same way as the first
            say(Ev::Player(Status::Working("Updating Spotify's player")));
            if let Err(e) = install(&http).await {
                note(&format!("updating Soloist: {e}"));
            }
        }
        if !home().join("ready").exists() {
            continue;
        }
        wait = if started.elapsed().as_secs() > 60 { 1 } else { (wait * 2).min(60) };
        // still listening while it waits, so a new key or logging out works even if Soloist never starts
        let again = tokio::time::sleep(Duration::from_secs(wait));
        tokio::pin!(again);
        loop {
            tokio::select! {
                _ = &mut again => break,
                d = rx.recv() => match d {
                    None => return,
                    Some(Do::Volume(v)) => volume = v,
                        Some(Do::Tune(n)) => tune = n,
                    Some(Do::Forget) => { forget(); break }
                    Some(Do::End) => return say(Ev::Silent),
                    Some(Do::Play(uri, ms)) => say(Ev::Paused(uri, ms)),
                    _ => {}
                }
            }
        }
    }
}

/// One run of Soloist, from start until it stops. Ok means Rustify is closing.
async fn session(rx: &mut mpsc::UnboundedReceiver<Do>, say: &impl Fn(Ev), volume: &mut f32, tune: &mut Tune) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let (data, port) = (home().join("data"), home().join("data").join("ws.port"));
    let _ = std::fs::remove_file(&port);
    prefs(&data, &tune);
    let mut child = hidden(exe())
        .args(["--device-name", "Rustify", "--integrator-name", "Rustify", "--ws", "127.0.0.1:0", "--cache-size", "1024"])
        .args(["--initial-volume", &((*volume * 100.0).round() as u32).to_string()])
        .args(["--volume-normalization", ["off", "quiet", "normal", "loud"][tune.leveling as usize % 4]])
        .arg("--data-dir")
        .arg(&data)
        .arg("--cache-dir")
        .arg(home().join("cache"))
        .spawn()?;
    tie(&child);
    if let Some(pid) = child.id() {
        say(Ev::Soloist(pid));
    }
    let port = loop {
        if let Some(p) = std::fs::read_to_string(&port).ok().and_then(|s| s.trim().parse::<u16>().ok()) {
            break p;
        }
        tokio::select! {
            s = child.wait() => {
                let code = s?.code();
                if code == Some(10) {
                    let _ = std::fs::write(home().join("expired"), "");
                }
                return Err(format!("it ended with code {code:?}").into());
            }
            _ = tokio::time::sleep(Duration::from_millis(50)) => {}
        }
    };
    let (ws, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}")).await?;
    let (mut to, mut from) = ws.split();
    let mut r = Rules { fade: tune.fade as u32 * 1000, ..Default::default() };
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        let send = tokio::select! {
            d = rx.recv() => {
                let Some(d) = d else { return Ok(()) };
                match d {
                    Do::Volume(v) => *volume = v,
                    Do::Tune(n) if n != *tune => {
                        *tune = n;
                        child.kill().await?;
                        return Err("restarting".into());
                    }
                    Do::End => {
                        child.kill().await?;
                        say(Ev::Silent);
                        return Ok(());
                    }
                    Do::Forget => {
                        child.kill().await?;
                        forget();
                        return Err("the key was dropped".into());
                    }
                    _ => {}
                }
                r.wish(d, Instant::now())
            }
            m = from.next() => {
                let Some(m) = m else { return Err("the connection closed".into()) };
                let Message::Text(t) = m? else { continue };
                let Ok(v) = serde_json::from_str::<Value>(&t) else { continue };
                let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as i64;
                let (ev, out) = r.news(&v, wall, Instant::now());
                ev.into_iter().for_each(say);
                out
            }
            _ = tokio::time::sleep(r.due(Instant::now()).unwrap_or_default()), if r.due(Instant::now()).is_some() => {
                r.leave = false;
                say(Ev::Ended(r.cur.clone()));
                continue
            }
            _ = tick.tick(), if r.busy() => {
                r.tick(Instant::now()).into_iter().for_each(say);
                continue
            }
        };
        for v in send {
            to.send(Message::Text(v.to_string().into())).await?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[Value]) -> Vec<String> {
        v.iter().map(|v| format!("{}{}", v["command"].as_str().unwrap(), v["uri"].as_str().map(|u| format!(" {u}")).unwrap_or_default())).collect()
    }

    fn song(uri: &str) -> Value {
        json!({"type": "track_changed", "item": {"uri": uri, "decorations": {"playback": {"duration_ms": 100_000}}}})
    }

    fn status(s: &str) -> Value {
        json!({"type": "playback_changed", "status": s})
    }

    fn state(uri: &str, ctx: &str, s: &str, ms: u32) -> Value {
        json!({"type": "playback_state", "status": s, "is_active": true, "item": {"uri": uri, "decorations": {"playback": {"duration_ms": 100_000}}},
            "context": {"uri": ctx}, "position": {"position_ms": ms, "timestamp_ms": 0, "speed": 1.0}, "options": {"shuffle": false, "repeat": "off"}})
    }

    fn line(uris: &[&str]) -> Value {
        json!({"type": "queue_changed", "upcoming": uris.iter().map(|u| json!({"source": "queue", "item": {"uri": u}})).collect::<Vec<_>>()})
    }

    fn started(r: &mut Rules, uri: &str, now: Instant) {
        r.active = true;
        r.wish(Do::Play(uri.into(), 0), now);
        r.news(&song(uri), 0, now);
        let (ev, _) = r.news(&status("playing"), 0, now);
        assert!(matches!(&ev[..], [Ev::Playing(u, 0)] if u == uri));
    }

    #[test]
    fn crossfade_and_quality_are_the_only_settings_that_change() {
        let q = |n: u8| format!("audio.play_bitrate_enumeration={n}\naudio.play_bitrate_non_metered_enumeration={n}\naudio.play_bitrate_non_metered_migrated=true\n");
        assert_eq!(tuned("a=1\n", 0, 4), "a=1\n".to_owned() + &q(4));
        let on = tuned("a=1\naudio.crossfade_migrated_to_ps=true\naudio.non_metered_quality_migrated_to_playback_settings=true\nb=2\n", 5, 4);
        assert_eq!(on, "a=1\nb=2\naudio.crossfade_v2=true\naudio.crossfade.time_v2=5000\n".to_owned() + &q(4));
        assert_eq!(tuned(&on, 5, 4), on);
        assert_eq!(tuned(&on, 0, 5), "a=1\nb=2\naudio.crossfade_v2=false\naudio.crossfade.time_v2=0\n".to_owned() + &q(5));
    }

    #[test]
    fn a_file_that_follows_starts_early_enough_to_blend() {
        let (mut r, t) = (Rules { fade: 5000, ..Default::default() }, Instant::now());
        started(&mut r, "a", t);
        assert_eq!(r.due(t), None);
        r.wish(Do::Leave, t);
        assert_eq!(r.due(t + after(80)), Some(after(15)));
        assert_eq!(r.due(t + after(97)), Some(after(0)));
        r.wish(Do::Play("b".into(), 0), t);
        assert_eq!(r.due(t + after(80)), None);
    }

    #[test]
    fn songs_friends_add_join_the_queue() {
        let (mut r, t) = (Rules::default(), Instant::now());
        started(&mut r, "a", t);
        assert!(r.news(&line(&["left over"]), 0, t).0.is_empty()); // from before
        r.news(&line(&[]), 0, t);
        assert!(matches!(&r.news(&line(&["x"]), 0, t).0[..], [Ev::Added(u)] if u == "x"));
        assert!(r.wish(Do::Queue("x".into()), t).is_empty()); // it waits there already
        assert!(matches!(&r.news(&song("x"), 0, t + after(100)).0[..], [Ev::Advanced(u)] if u == "x"));
    }

    fn after(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    #[test]
    fn the_next_song_follows_without_a_gap_and_skips_at_once() {
        let (mut r, t) = (Rules::default(), Instant::now());
        started(&mut r, "a", t);
        assert!(r.tick(t + after(50)).is_empty() && matches!(r.tick(t + after(85))[..], [Ev::Soon]) && r.tick(t + after(86)).is_empty());
        assert_eq!(names(&r.wish(Do::Queue("b".into()), t)), ["add_to_queue b"]);
        r.news(&line(&["b"]), 0, t);
        let (ev, out) = r.news(&song("b"), 0, t + after(100));
        assert!(matches!(&ev[..], [Ev::Advanced(u)] if u == "b") && out.is_empty());
        r.news(&line(&[]), 0, t);
        r.wish(Do::Queue("c".into()), t);
        r.news(&line(&["c"]), 0, t);
        assert_eq!(names(&r.wish(Do::Play("c".into(), 0), t)), ["skip_next"]); // next: already there
        assert!(r.news(&song("c"), 0, t + after(101)).0.is_empty()); // expected, nothing to report
    }

    #[test]
    fn leftovers_are_cleared_and_never_mistaken_for_the_chosen_song() {
        let (mut r, t) = (Rules::default(), Instant::now());
        started(&mut r, "a", t);
        r.news(&line(&["old1", "old2"]), 0, t);
        assert!(r.wish(Do::Queue("b".into()), t).is_empty()); // it would come after the leftovers
        assert_eq!(names(&r.wish(Do::Play("x".into(), 5000), t)), ["skip_next", "skip_next", "play x"]);
        for passing in ["old1", "old2"] {
            assert!(r.news(&song(passing), 0, t).0.is_empty());
            assert!(r.news(&status("playing"), 0, t).0.is_empty()); // not shown as x
        }
        let (ev, out) = r.news(&song("x"), 0, t);
        assert!(ev.is_empty() && out[0]["command"] == "seek" && out[0]["position_ms"] == 5000);
        // a song that never starts is reported instead of hanging
        r.wish(Do::Play("y".into(), 0), t);
        assert!(r.tick(t + after(5)).is_empty() && matches!(&r.tick(t + after(11))[..], [Ev::Missing(u)] if u == "y"));
    }

    #[test]
    fn wandering_off_brings_back_the_list_but_a_picked_song_is_followed() {
        let (mut r, t) = (Rules::default(), Instant::now());
        started(&mut r, "a", t);
        // Soloist goes on to something similar in the middle: Rustify's next song takes over
        assert!(r.news(&song("similar"), 0, t + after(30)).0.is_empty());
        assert!(r.news(&state("similar", "a", "playing", 0), 0, t + after(30)).0.is_empty());
        assert!(matches!(&r.tick(t + after(31))[..], [Ev::Ended(u)] if u == "a"));
        // at the end of a song at once
        started(&mut r, "b", t);
        assert!(matches!(&r.news(&song("similar2"), 0, t + after(99)).0[..], [Ev::Ended(u)] if u == "b"));
        // picked on a phone: comes with its own context
        started(&mut r, "c", t);
        r.news(&song("phone"), 0, t + after(10));
        assert!(matches!(&r.news(&state("phone", "spotify:playlist:p", "playing", 0), 0, t + after(10)).0[..], [Ev::Outside(u), ..] if u == "phone"));
        assert!(r.tick(t + after(85)).is_empty()); // Spotify picks what follows
        assert!(matches!(&r.news(&song("phone2"), 0, t + after(110)).0[..], [Ev::Outside(_)]));
        // what was still loaded from last time doesn't replace anything at the start
        let mut r = Rules::default();
        assert!(!r.news(&state("last", "spotify:playlist:p", "paused", 0), 0, t).0.iter().any(|e| matches!(e, Ev::Outside(_))));
    }

    #[test]
    fn end_pause_repeat_and_errors() {
        let (mut r, t) = (Rules::default(), Instant::now());
        started(&mut r, "a", t);
        assert!(matches!(&r.news(&status("idle"), 0, t + Duration::from_millis(99_500)).0[..], [Ev::Ended(u)] if u == "a"));
        started(&mut r, "a2", t);
        assert!(matches!(&r.news(&status("paused"), 0, t + after(10)).0[..], [Ev::Paused(_, 10_000)]));
        assert_eq!(names(&r.wish(Do::Play("a2".into(), 0), t)), ["seek", "play"]); // the same song again
        // another release of the same song is still that song
        r.wish(Do::Play("b".into(), 0), t);
        let (ev, _) = r.news(&state("b-remaster", "b", "playing", 0), 0, t);
        assert!(matches!(&ev[..], [Ev::Playing(u, _), ..] if u == "b"));
        // Soloist's own shuffle and repeat are switched off, but not in a loop
        let mut v = state("b-remaster", "b", "playing", 0);
        v["options"]["repeat"] = "context".into();
        assert!(r.news(&v, 0, t).1.len() == 3 && r.news(&v, 0, t).1.is_empty());
        // refused songs are reported, and a missing login isn't mistaken for one
        r.wish(Do::Play("c".into(), 0), t);
        assert!(matches!(&r.news(&json!({"type": "error", "message": "nope"}), 0, t).0[..], [Ev::Missing(u)] if u == "c"));
        assert!(matches!(&r.news(&json!({"type": "error", "message": "command requires authentication"}), 0, t).0[..], [Ev::Player(Status::Pair)]));
    }

    #[test]
    fn position_counts_the_messages_age() {
        let (mut r, t) = (Rules::default(), Instant::now());
        started(&mut r, "a", t);
        let v = json!({"type": "position_sync", "position": {"position_ms": 45_000, "timestamp_ms": 1000, "speed": 1.0}});
        assert!(matches!(&r.news(&v, 1200, t).0[..], [Ev::Playing(_, 45_200)]));
    }

    /// The whole path against a stand-in program: needs RUSTIFY_DATA with soloist\bin\soloist.exe in it.
    #[test]
    #[ignore]
    fn stand_in() {
        let (tx, rx) = std::sync::mpsc::channel();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        let p = {
            let _in = rt.enter();
            Player::start(move |e| drop(tx.send(e)), http.clone(), 0.0, Tune { leveling: 2, fade: 0, quality: 1 })
        };
        let t = Instant::now();
        let until = |what: &str, secs: u64, f: &dyn Fn(&Ev) -> bool| {
            let from = Instant::now();
            loop {
                let e = rx.recv_timeout(Duration::from_secs(secs)).unwrap_or_else(|_| panic!("{what}: nothing"));
                if f(&e) {
                    println!("{:>6} ms  {what} (took {} ms)", t.elapsed().as_millis(), from.elapsed().as_millis());
                    return e;
                }
            }
        };
        until("asks for a key", 5, &|e| matches!(e, Ev::Player(Status::NeedKey)));
        assert!(rt.block_on(p.set_up("two words", &http)).is_err());
        rt.block_on(p.set_up("made-up-key", &http)).unwrap();
        until("ready", 10, &|e| matches!(e, Ev::Player(Status::Ready)));
        std::thread::sleep(Duration::from_millis(200)); // time to hear about the leftovers
        p.send(Do::Play("a".into(), 0));
        until("a plays, past the leftovers", 5, &|e| matches!(e, Ev::Playing(u, _) if u == "a"));
        p.send(Do::Pause);
        until("paused", 5, &|e| matches!(e, Ev::Paused(..)));
        p.send(Do::Resume);
        until("resumed", 5, &|e| matches!(e, Ev::Playing(..)));
        until("wants the next one", 8, &|e| matches!(e, Ev::Soon));
        p.send(Do::Queue("b".into()));
        p.send(Do::Seek(22_500));
        until("b follows by itself", 5, &|e| matches!(e, Ev::Advanced(u) if u == "b"));
        for (i, u) in ["c", "d", "e", "f"].into_iter().enumerate() {
            p.send(Do::Play(u.into(), 0)); // skipping quickly
            if i == 3 {
                until("skipped to f", 5, &|e| {
                    assert!(!matches!(e, Ev::Outside(_) | Ev::Ended(_) | Ev::Advanced(_)));
                    matches!(e, Ev::Playing(u, _) if u == "f")
                });
            }
        }
        p.send(Do::Seek(23_000));
        until("f ends", 5, &|e| matches!(e, Ev::Ended(u) if u == "f"));
        p.send(Do::Play("g".into(), 0));
        until("g instead of a similar song", 5, &|e| matches!(e, Ev::Playing(u, _) if u == "g"));
        p.send(Do::Forget);
        until("forgot the key", 5, &|e| matches!(e, Ev::Player(Status::NeedKey)));
        assert!(!home().join("data").exists());
        // an update takes over: Soloist ends and the new copy may start it
        p.send(Do::End);
        until("it ends for good", 3, &|e| matches!(e, Ev::Silent));
    }
}
