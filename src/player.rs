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
    Pause,
    Resume,
    Seek(u32),
    Volume(f32),
    /// Drop the key and the pairing.
    Forget,
}

const HOME: &str = "https://soloist-builds.spotifycdn.com/soloist_release_windows_x86_64.zip";
/// How long a song plays before the next one is handed over: early, so that "next" starts at once.
const HAND_OVER: Duration = Duration::from_secs(3);

fn home() -> PathBuf {
    dir().join("soloist")
}

// ---------- the rules, free of any network so they can be tested ----------

/// Turns wishes into Soloist's commands and its events into ours.
#[derive(Default)]
struct Rules {
    /// The song Rustify wants, and the id Soloist shows for it (it may swap in another release of the same song).
    cur: String,
    real: String,
    queued: Option<String>,
    /// Asked for a song that hasn't started yet: what was on before, and a leftover being skipped.
    waiting: Option<(String, Option<String>)>,
    seek: u32,
    want: bool,
    playing: bool,
    ms: u32,
    len: u32,
    at: Option<Instant>,
    handed: bool,
    active: bool,
    /// The song was picked in Spotify itself, which also decides what follows it.
    outside: bool,
}

fn cmd(name: &str) -> Value {
    json!({"type": "command", "command": name})
}

impl Rules {
    fn pos(&self, now: Instant) -> u32 {
        self.ms + if self.playing { self.at.map_or(0, |t| now.saturating_duration_since(t).as_millis() as u32) } else { 0 }
    }

    fn near_end(&self, now: Instant) -> bool {
        self.len > 0 && self.pos(now) + 3000 >= self.len
    }

    fn wish(&mut self, d: Do) -> Vec<Value> {
        match d {
            Do::Play(uri, ms) => {
                let mut out = vec![];
                if !self.active {
                    out.push(cmd("activate"));
                }
                let left = self.queued.take();
                let mut skipped = None;
                if left.as_deref() == Some(&uri) && ms == 0 {
                    out.push(cmd("skip_next")); // it's already loaded
                } else {
                    if left.is_some() {
                        out.push(cmd("skip_next")); // clears the song handed over earlier, or it would play after this one
                        skipped = left;
                    }
                    out.push(json!({"type": "command", "command": "play", "uri": uri}));
                }
                self.waiting = Some((std::mem::take(&mut self.real), skipped));
                (self.cur, self.seek, self.want, self.playing, self.handed) = (uri, ms, true, false, false);
                (self.ms, self.len, self.at, self.outside) = (ms, 0, None, false);
                out
            }
            Do::Queue(uri) => {
                if self.queued.is_some() || self.waiting.is_some() {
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
            Do::Forget => vec![],
            Do::Volume(v) => vec![json!({"type": "command", "command": "set_volume", "volume": (v.clamp(0.0, 1.0) * 100.0).round() as u32})],
        }
    }

    /// The song on Soloist changed. Returns what that means for Rustify, and what to answer.
    fn song(&mut self, uri: &str, now: Instant, ev: &mut Vec<Ev>, out: &mut Vec<Value>) {
        if uri.is_empty() || uri == self.real {
            return;
        }
        if let Some((before, skipped)) = &self.waiting {
            if uri != self.cur && (uri == before || Some(uri) == skipped.as_deref()) {
                return; // news about the old song, still on its way
            }
            self.waiting = None;
            self.real = uri.to_owned();
            if self.seek > 0 {
                out.push(json!({"type": "command", "command": "seek", "position_ms": self.seek}));
                self.seek = 0;
            }
            return;
        }
        let end = self.near_end(now) && !self.outside;
        match self.queued.take() {
            Some(q) if q == uri || end => {
                (self.cur, self.real) = (q.clone(), uri.to_owned());
                (self.ms, self.len, self.at, self.handed) = (0, 0, Some(now), false);
                ev.push(Ev::Advanced(q));
            }
            _ if end => {
                self.real = uri.to_owned();
                ev.push(Ev::Ended(self.cur.clone()));
            }
            _ => {
                // picked in Spotify on a phone or elsewhere, to play here: follow it
                (self.cur, self.real) = (uri.to_owned(), uri.to_owned());
                (self.ms, self.len, self.at, self.handed) = (0, 0, Some(now), false);
                (self.outside, self.want) = (true, true);
                ev.push(Ev::Outside(uri.to_owned()));
            }
        }
    }

    fn status(&mut self, s: &str, now: Instant, ev: &mut Vec<Ev>) {
        let was = self.playing;
        let pos = self.pos(now);
        let end = self.near_end(now);
        self.playing = s == "playing";
        (self.ms, self.at) = (pos, Some(now));
        if self.waiting.is_some() || self.cur.is_empty() || s == "buffering" {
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
        match v["type"].as_str().unwrap_or_default() {
            "auth_state" => {
                let on = v["logged_in"] == true;
                self.active = v["is_active"] == true;
                if on {
                    // the order of songs is Rustify's job
                    for c in ["set_shuffle", "set_repeat_track", "set_repeat_context"] {
                        out.push(json!({"type": "command", "command": c, "enabled": false}));
                    }
                }
                ev.push(Ev::Player(if on { Status::Ready } else { Status::Pair }));
            }
            "device_changed" => self.active = v["is_active"] == true,
            "track_changed" => {
                self.song(v["item"]["uri"].as_str().unwrap_or_default(), now, &mut ev, &mut out);
                self.length(&v["item"]);
            }
            "playback_changed" => self.status(v["status"].as_str().unwrap_or_default(), now, &mut ev),
            "position_sync" => {
                self.position(&v["position"], wall, now);
                if self.waiting.is_none() && !self.cur.is_empty() && self.playing {
                    ev.push(Ev::Playing(self.cur.clone(), self.ms));
                }
            }
            "playback_state" => {
                self.active = v["is_active"] == true;
                self.song(v["item"]["uri"].as_str().unwrap_or_default(), now, &mut ev, &mut out);
                self.length(&v["item"]);
                let s = v["status"].as_str().unwrap_or_default();
                let news = (s == "playing") != self.playing;
                if self.waiting.is_none() {
                    if news {
                        self.status(s, now, &mut ev);
                    }
                    self.position(&v["position"], wall, now);
                    if self.playing && !self.cur.is_empty() {
                        ev.push(Ev::Playing(self.cur.clone(), self.ms));
                    }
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
        (ev, out)
    }

    fn length(&mut self, item: &Value) {
        if self.waiting.is_none()
            && let Some(ms) = item["decorations"]["playback"]["duration_ms"].as_f64()
        {
            self.len = ms as u32;
        }
    }

    /// When to look again for handing over the next song.
    fn hand_over(&mut self, now: Instant) -> bool {
        let due = !self.handed && !self.outside && self.playing && self.waiting.is_none() && !self.cur.is_empty() && self.pos(now) as u128 >= HAND_OVER.as_millis();
        self.handed |= due;
        due
    }
}

// ---------- getting it, starting it, talking to it ----------

pub struct Player {
    tx: mpsc::UnboundedSender<Do>,
    /// Set once the key is saved, to start without a restart.
    begin: Arc<Notify>,
}

impl Player {
    pub fn start(say: impl Fn(Ev) + Send + Sync + 'static, http: reqwest::Client, volume: f32) -> Player {
        let (tx, rx) = mpsc::unbounded_channel();
        let begin = Arc::new(Notify::new());
        tokio::spawn(run(rx, begin.clone(), say, http, volume));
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

async fn run(mut rx: mpsc::UnboundedReceiver<Do>, begin: Arc<Notify>, say: impl Fn(Ev), http: reqwest::Client, mut volume: f32) {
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
                        Some(Do::Forget) => forget(),
                        Some(Do::Play(uri, ms)) => say(Ev::Paused(uri, ms)),
                        _ => {}
                    }
                }
            }
        }
        say(Ev::Player(Status::Working("Starting the player")));
        let started = Instant::now();
        match session(&mut rx, &say, &mut volume).await {
            Ok(()) => return,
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
                    Some(Do::Forget) => { forget(); break }
                    Some(Do::Play(uri, ms)) => say(Ev::Paused(uri, ms)),
                    _ => {}
                }
            }
        }
    }
}

/// One run of Soloist, from start until it stops. Ok means Rustify is closing.
async fn session(rx: &mut mpsc::UnboundedReceiver<Do>, say: &impl Fn(Ev), volume: &mut f32) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let (data, port) = (home().join("data"), home().join("data").join("ws.port"));
    let _ = std::fs::remove_file(&port);
    let mut child = hidden(exe())
        .args(["--device-name", "Rustify", "--integrator-name", "Rustify", "--ws", "127.0.0.1:0", "--cache-size", "1024"])
        .args(["--initial-volume", &((*volume * 100.0).round() as u32).to_string()])
        .arg("--data-dir")
        .arg(&data)
        .arg("--cache-dir")
        .arg(home().join("cache"))
        .spawn()?;
    tie(&child);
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
    let mut r = Rules::default();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        let send = tokio::select! {
            d = rx.recv() => {
                let Some(d) = d else { return Ok(()) };
                match d {
                    Do::Volume(v) => *volume = v,
                    Do::Forget => {
                        child.kill().await?;
                        forget();
                        return Err("the key was dropped".into());
                    }
                    _ => {}
                }
                r.wish(d)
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
            _ = tick.tick(), if r.playing && !r.handed => {
                if r.hand_over(Instant::now()) { say(Ev::Soon) }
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

    fn started(r: &mut Rules, uri: &str, now: Instant) {
        r.active = true;
        r.wish(Do::Play(uri.into(), 0));
        r.news(&song(uri), 0, now);
        let (ev, _) = r.news(&status("playing"), 0, now);
        assert!(matches!(&ev[..], [Ev::Playing(u, 0)] if u == uri));
    }

    #[test]
    fn the_next_song_follows_without_a_gap_and_skips_at_once() {
        let (mut r, t) = (Rules::default(), Instant::now());
        started(&mut r, "a", t);
        assert!(!r.hand_over(t) && r.hand_over(t + Duration::from_secs(4)) && !r.hand_over(t + Duration::from_secs(5)));
        assert_eq!(names(&r.wish(Do::Queue("b".into()))), ["add_to_queue b"]);
        let (ev, out) = r.news(&song("b"), 0, t + Duration::from_secs(100));
        assert!(matches!(&ev[..], [Ev::Advanced(u)] if u == "b") && out.is_empty());
        r.wish(Do::Queue("c".into()));
        assert_eq!(names(&r.wish(Do::Play("c".into(), 0))), ["skip_next"]); // next: already there
        let (ev, _) = r.news(&song("c"), 0, t + Duration::from_secs(101));
        assert!(ev.is_empty()); // expected, nothing to report
    }

    #[test]
    fn another_song_clears_the_one_handed_over() {
        let (mut r, t) = (Rules::default(), Instant::now());
        started(&mut r, "a", t);
        r.wish(Do::Queue("b".into()));
        assert_eq!(names(&r.wish(Do::Play("x".into(), 5000))), ["skip_next", "play x"]);
        assert!(r.news(&song("b"), 0, t).0.is_empty()); // passing through
        let (ev, out) = r.news(&song("x"), 0, t);
        assert!(ev.is_empty() && out[0]["command"] == "seek" && out[0]["position_ms"] == 5000);
    }

    #[test]
    fn end_pause_and_other_devices() {
        let (mut r, t) = (Rules::default(), Instant::now());
        started(&mut r, "a", t);
        let end = t + Duration::from_millis(99_500);
        assert!(matches!(&r.news(&status("idle"), 0, end).0[..], [Ev::Ended(u)] if u == "a"));
        started(&mut r, "a2", t);
        assert!(matches!(&r.news(&status("paused"), 0, t + Duration::from_secs(10)).0[..], [Ev::Paused(_, 10_000)]));
        started(&mut r, "a3", t);
        assert!(matches!(&r.news(&song("phone"), 0, t + Duration::from_secs(10)).0[..], [Ev::Outside(u)] if u == "phone"));
        assert!(!r.hand_over(t + Duration::from_secs(50))); // Spotify picks what follows
        assert!(matches!(&r.news(&song("phone2"), 0, t + Duration::from_secs(110)).0[..], [Ev::Outside(_)]));
        // another release of the same song is still that song
        r.wish(Do::Play("b".into(), 0));
        r.news(&song("b-remaster"), 0, t);
        assert!(matches!(&r.news(&status("playing"), 0, t).0[..], [Ev::Playing(u, _)] if u == "b"));
        // refused songs are reported, and a missing login isn't mistaken for one
        r.wish(Do::Play("c".into(), 0));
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
            Player::start(move |e| drop(tx.send(e)), http.clone(), 0.0)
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
        p.send(Do::Play("a".into(), 0));
        until("a plays", 5, &|e| matches!(e, Ev::Playing(u, _) if u == "a"));
        p.send(Do::Pause);
        until("paused", 5, &|e| matches!(e, Ev::Paused(..)));
        p.send(Do::Resume);
        until("resumed", 5, &|e| matches!(e, Ev::Playing(..)));
        until("wants the next one", 8, &|e| matches!(e, Ev::Soon));
        p.send(Do::Queue("b".into()));
        p.send(Do::Seek(10_500));
        until("b follows by itself", 5, &|e| matches!(e, Ev::Advanced(u) if u == "b"));
        until("wants the next one", 8, &|e| matches!(e, Ev::Soon));
        p.send(Do::Queue("c".into()));
        p.send(Do::Play("c".into(), 0));
        until("skipped to c", 5, &|e| matches!(e, Ev::Playing(u, _) if u == "c"));
        p.send(Do::Seek(11_000));
        until("c ends", 5, &|e| matches!(e, Ev::Ended(u) if u == "c"));
        p.send(Do::Forget);
        until("forgot the key", 5, &|e| matches!(e, Ev::Player(Status::NeedKey)));
        assert!(!home().join("data").exists());
    }
}
