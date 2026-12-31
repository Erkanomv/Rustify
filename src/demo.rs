//! A made-up library with drawn covers, for `--demo`: nothing here belongs to a real artist.
use crate::app::LIKED;
use crate::backend::{Cmd, Ev};
use crate::gfx::Pixels;
use crate::model::*;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

const ARTISTS: [&str; 8] = ["Nova Lane", "Paper Harbor", "Kite Season", "Low Tide Club", "Marlow & Finch", "Velvet Static", "Echo Orchard", "Sunday Engines"];
const SONGS: [&str; 24] = [
    "City Lights", "Slow Morning", "Glass Rivers", "Running Colder", "Half the Sky", "Neon Garden", "Long Way Down", "Postcards", "Golden Hour Drive (Extended Night Version)", "Static Hearts", "Afterglow",
    "Paper Planes at Dawn", "Cold Coffee", "Satellites", "The Quiet Part", "Harbor Song", "Loose Change", "Window Seat", "Northbound", "Tangerine", "Ghost Notes", "Even Closer", "Weekend Weather", "Last Train Home",
];
const ALBUMS: [&str; 8] = ["Evening Signals", "Harbor Songs", "Kites Over Water", "Low Tide", "Rooms", "Static Bloom", "The Orchard Tapes", "Engines"];
const LISTS: [&str; 9] = ["Night Drive", "Focus Room", "Everything Loud", "Sunday Slow", "Gym", "Songs for Rain", "Summer 2026", "Deep Cuts", "Road Trip"];

fn track(i: usize) -> Track {
    let a = i * 7 % 8;
    let mut artists = vec![Named { name: ARTISTS[a].into(), uri: format!("spotify:artist:demo{a}") }];
    if i % 4 == 1 {
        let b = (a + 3) % 8;
        artists.push(Named { name: ARTISTS[b].into(), uri: format!("spotify:artist:demo{b}") });
    }
    Track {
        uri: format!("spotify:track:demo{i}"),
        title: SONGS[i % 24].into(),
        artists,
        album: Named { name: ALBUMS[a].into(), uri: format!("spotify:album:demo{a}") },
        ms: 150_000 + (i as u32 * 7919 % 140) * 1000,
        explicit: i % 5 == 0,
        cover: format!("demo:{a}"),
        added: crate::app::unix_now() - (i as i64 + 1) * 90_000,
        plays: Some([48_213_907, 1_204_311, 0, 733_020_118, 9_452][i % 5] / (i as u64 / 5 + 1)),
    }
}

fn list(uri: &str) -> Page {
    let n: usize = uri.trim_start_matches(|c: char| !c.is_ascii_digit()).parse().unwrap_or(0);
    let some = |from: usize, len: usize| (from..from + len).map(|i| Arc::new(track(i))).collect::<Vec<_>>();
    if uri.contains(":artist:") {
        let cards = |k: usize| {
            (0..7).map(|i| { let a = (n + i * k) % 8; Card { uri: format!("spotify:album:demo{a}"), title: ALBUMS[a].into(), sub: format!("{} • Album", 2026 - i), cover: format!("demo:{a}"), round: false } }).collect()
        };
        let others = (1..8).map(|i| { let a = (n + i) % 8; Card { uri: format!("spotify:artist:demo{a}"), title: ARTISTS[a].into(), sub: "Artist".into(), cover: format!("demo:{}", a + 20), round: true } }).collect();
        return Page::Artist(Artist { followed: None,
            uri: uri.into(),
            name: ARTISTS[n % 8].into(),
            cover: format!("demo:{}", n + 20),
            bio: "A made-up band for trying Rustify out. They formed in a harbor town, wrote three albums about the weather and still rehearse above a bakery.".into(),
            top: (0..24).filter(|i| i * 7 % 8 == n).chain(0..8).take(10).map(|i| Arc::new(Track { plays: Some(48_213_907 / (i as u64 + 1)), ..track(i) })).collect(),
            shelves: vec![Shelf { title: "Albums".into(), cards: cards(1) }, Shelf { title: "Singles and EPs".into(), cards: cards(3) }, Shelf { title: "Similar artists".into(), cards: others }],
            followers: 0,
            label: "Artist".into(),
            header: if n % 2 == 1 { format!("demo:{}", n + 60) } else { String::new() },
            listeners: 1_204_331 + n as u64 * 77_003,
            verified: true,
        });
    }
    let album = uri.contains(":album:");
    let tracks = if uri == LIKED { some(0, 60) } else if album { (0..12).map(|i| { let mut t = track(n + i * 8); t.artists.truncate(1); t.artists[0] = Named { name: ARTISTS[n % 8].into(), uri: format!("spotify:artist:demo{n}") }; t.title = SONGS[(n + i * 5) % 24].into(); t.plays = Some(9_120_455 / (i as u64 + 1)); Arc::new(t) }).collect() } else { some(n * 3, 40) };
    Page::List(List {
        uri: uri.into(),
        kind: if uri == LIKED { Kind::Liked } else if album { Kind::Album } else { Kind::Playlist },
        label: if album { "Album" } else { "Public Playlist" }.into(),
        title: if uri == LIKED { "Liked Songs" } else if album { ALBUMS[n % 8] } else { LISTS[n % 9] }.into(),
        desc: String::new(),
        owner: if album { Named { name: ARTISTS[n % 8].into(), uri: format!("spotify:artist:demo{n}") } } else { Named { name: "Robin".into(), uri: String::new() } },
        year: if album { "2026".into() } else { String::new() },
        cover: if album { format!("demo:{n}") } else { format!("demo:{}", n + 40) },
        total: tracks.len(),
        tracks,
        mine: !album && uri != LIKED && n % 3 != 1,
    })
}

fn home() -> Vec<Shelf> {
    let lists = |k: usize| (0..9).map(|i| (i * k + 1) % 9).map(|i| Card { uri: format!("spotify:playlist:demo{i}"), title: LISTS[i].into(), sub: "Songs picked for this mood".into(), cover: format!("demo:{}", i + 40), round: false }).collect();
    let albums = (0..8).map(|i| Card { uri: format!("spotify:album:demo{i}"), title: ALBUMS[i].into(), sub: ARTISTS[i].into(), cover: format!("demo:{i}"), round: false }).collect();
    vec![Shelf { title: "Mixes for you".into(), cards: lists(2) }, Shelf { title: "New this week".into(), cards: albums }, Shelf { title: "Because you like Kite Season".into(), cards: lists(4) }]
}

fn library() -> Library {
    let item = |uri: String, title: &str, kind, owner: &str, cover: usize| LibItem { uri, title: title.into(), kind, owner: owner.into(), cover: format!("demo:{cover}"), added: 1_790_000_000 - cover as i64 * 1000, pinned: cover == 42 || cover == 21, mine: owner == "Robin", public: true, ..Default::default() };
    let mut items: Vec<_> = (0..9).map(|i| item(format!("spotify:playlist:demo{i}"), LISTS[i], Kind::Playlist, if i % 3 == 1 { "Spotify" } else { "Robin" }, i + 40)).collect();
    items.push(LibItem { owner: "2 playlists".into(), ..item("folder:1".into(), "Road trips", Kind::Folder, "", 3) });
    for i in [4, 7] {
        items[i].within = "folder:1".into();
    }
    for i in items.iter_mut().filter(|i| i.owner == "Robin") {
        i.mine = true;
    }
    items.extend((0..5).map(|i| item(format!("spotify:artist:demo{i}"), ARTISTS[i], Kind::Artist, "", i + 20)));
    items.extend((0..6).map(|i| item(format!("spotify:album:demo{i}"), ALBUMS[i], Kind::Album, ARTISTS[i], i)));
    Library { user: "Robin".into(), me: "spotify:user:robin".into(), face: "demo:27".into(), liked_pinned: false, items, liked: (0..60).step_by(3).map(|i| format!("spotify:track:demo{i}")).collect() }
}

fn search(q: &str) -> Found {
    let has = |s: &str| s.to_lowercase().contains(q);
    let page_cards = |names: &[&str], kind: &str, base: usize, round| {
        names.iter().enumerate().filter(|(_, n)| has(n)).map(|(i, n)| Card { uri: format!("spotify:{kind}:demo{i}"), title: n.to_string(), sub: if round { "Artist".into() } else { "Robin".into() }, cover: format!("demo:{}", i + base), round }).collect::<Vec<_>>()
    };
    Found {
        tracks: (0..24).map(track).filter(|t| has(&t.title) || has(&t.artist_line())).map(Arc::new).collect(),
        artists: page_cards(&ARTISTS, "artist", 20, true),
        albums: page_cards(&ALBUMS, "album", 0, false),
        playlists: page_cards(&LISTS, "playlist", 40, false),
        people: vec![],
    }
}

/// Draws a cover from its number: a sky, a sun or moon, and hills.
pub fn cover(n: u32, px: u32) -> Pixels {
    let hue = |h: f32, s: f32, v: f32| {
        let f = |k: f32| { let k = (k + h * 6.0) % 6.0; v - v * s * k.min(4.0 - k).clamp(0.0, 1.0) };
        [f(1.0), f(3.0), f(5.0)]
    };
    let h = (n as f32 * 0.137) % 1.0;
    let (top, low, sun, hill) = (hue(h, 0.75, 0.45), hue((h + 0.09) % 1.0, 0.6, 0.85), hue((h + 0.5) % 1.0, 0.25, 0.98), hue(h, 0.8, 0.16));
    let (sx, sy, sr) = (0.3 + 0.4 * ((n * 37 % 10) as f32 / 10.0), 0.38, 0.13 + 0.03 * (n % 4) as f32);
    let mut data = Vec::with_capacity((px * px * 4) as usize);
    for y in 0..px {
        for x in 0..px {
            let (u, v) = (x as f32 / px as f32, y as f32 / px as f32);
            let mut c: [f32; 3] = std::array::from_fn(|i| top[i] + (low[i] - top[i]) * v);
            let edge = |d: f32| (0.5 - d * px as f32).clamp(0.0, 1.0);
            let s = edge(((u - sx).powi(2) + (v - sy).powi(2)).sqrt() - sr);
            let f = n as f32;
            let g = edge(0.72 + 0.08 * (u * 5.0 + f).sin() + 0.03 * (u * 13.0 + f * 2.0).sin() - v);
            for i in 0..3 {
                c[i] += (sun[i] - c[i]) * s;
                c[i] += (hill[i] - c[i]) * g;
            }
            data.extend([c[2], c[1], c[0], 1.0].map(|v| (v * 255.0) as u8));
        }
    }
    Pixels { w: px, h: px, data }
}

/// The simplest picture file there is, for Windows' media controls.
fn bmp(p: &Pixels) -> Vec<u8> {
    let mut b = b"BM".to_vec();
    for v in [54 + p.data.len() as u32, 0, 54, 40, p.w, (-(p.h as i32)) as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
        b.extend(v.to_le_bytes());
    }
    b.extend(&p.data);
    b
}

/// Stands in for Spotify: answers at once, and plays silence that keeps time.
pub fn run(rx: std::sync::mpsc::Receiver<Cmd>, ev: Sender<Ev>, wake: impl Fn()) {
    let _ = ev.send(Ev::Ready("Robin".into()));
    let _ = ev.send(Ev::Library(library()));
    let _ = ev.send(Ev::Home(home()));
    if std::env::args().any(|a| a == "--update") {
        let _ = ev.send(Ev::Update(crate::update::News::made_up(env!("CARGO_PKG_VERSION")), crate::update::Step::Out)); // this version, as if it were new
    }
    wake();
    let mut now: Option<(String, Instant, u32, bool)> = None; // song, since when, from where, playing
    let len = |u: &str| track(u.trim_start_matches(|c: char| !c.is_ascii_digit()).parse().unwrap_or(0)).ms;
    let at = |n: &(String, Instant, u32, bool)| n.2 + if n.3 { n.1.elapsed().as_millis() as u32 } else { 0 };
    loop {
        let cmd = rx.recv_timeout(Duration::from_millis(100));
        if let Some(n) = &now && n.3 && at(n) >= len(&n.0) {
            let uri = now.take().unwrap().0;
            let _ = ev.send(Ev::Ended(uri));
            wake();
        }
        let out = match cmd {
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => return,
            Ok(Cmd::Open(u)) => Ev::Page(list(&u)),
            Ok(Cmd::Search(q)) => { let f = search(&q); Ev::Found(q, f) }
            Ok(Cmd::Pic(p, px)) => { let c = cover(p[5..].parse().unwrap_or(0), px); let t = crate::gfx::tint(&c); Ev::Pic(p, px, Some((c, Some(t)))) }
            Ok(Cmd::Art(u, p)) => Ev::Art(u, bmp(&cover(p[5..].parse().unwrap_or(0), 300))),
            Ok(Cmd::Play(u, ms, _)) => { now = Some((u.clone(), Instant::now(), ms, true)); Ev::Playing(u, ms) }
            Ok(Cmd::Pause) => { let Some(n) = &mut now else { continue }; n.2 = at(n); n.3 = false; Ev::Paused(n.0.clone(), n.2) }
            Ok(Cmd::Resume) => { let Some(n) = &mut now else { continue }; n.1 = Instant::now(); n.3 = true; Ev::Playing(n.0.clone(), n.2) }
            Ok(Cmd::Seek(ms)) => { let Some(n) = &mut now else { continue }; (n.1, n.2) = (Instant::now(), ms); if n.3 { Ev::Playing(n.0.clone(), ms) } else { Ev::Paused(n.0.clone(), ms) } }
            Ok(Cmd::Lyrics(t)) => {
                let words = ["Lights come up across the city", "Every word lands right on time", "Hold the note and let it ring", "One more round, we are not done yet", "Turn it up and sing along", "Last line fading into the night"];
                let lines = (0..t.ms / 4000).filter(|i| i % 10 < 7).map(|i| {
                    let (text, start) = (words[i as usize % 6], i * 4000 + 1000);
                    let step = 3200 / text.split(' ').count() as u32;
                    let mut at = 0;
                    let timed = text.split(' ').enumerate().map(|(k, w)| { let from = at; at += w.len() as u32 + 1; (start + k as u32 * step, start + (k as u32 + 1) * step, from, (at).min(text.len() as u32)) }).collect();
                    Line { ms: start, end: start + 3600, text: text.into(), words: timed }
                });
                Ev::Lyrics(t.uri.clone(), crate::words::pauses(lines.collect(), t.ms))
            }
            Ok(Cmd::Update(n)) => {
                for i in 0..=20 {
                    crate::update::GOT.store(i * 50, std::sync::atomic::Ordering::Relaxed);
                    let _ = ev.send(Ev::Update(n.clone(), crate::update::Step::Getting));
                    wake();
                    std::thread::sleep(Duration::from_millis(80));
                }
                Ev::Update(n, crate::update::Step::Ready)
            }
            Ok(Cmd::End) => Ev::Silent,
            Ok(Cmd::Film(u, _)) => Ev::Film(u, crate::film::Film::made_up()),
            Ok(Cmd::Home) => Ev::Home(home()),
            Ok(Cmd::Browse) => {
                let tiles = [("Late night", 0x503750), ("Loud guitars", 0x8c1932), ("Morning coffee", 0xa56752), ("Road songs", 0x0d73ec), ("Rainy days", 0x477d95), ("New faces", 0xe8115b), ("Study room", 0x608108), ("Dance floor", 0x7358ff), ("Quiet piano", 0x1e3264), ("Gym", 0x777777), ("Old gold", 0xbc5900), ("Festival", 0xdc148c)];
                Ev::Browse(tiles.iter().enumerate().map(|(i, (t, c))| Tile { title: t.to_string(), color: *c, cover: format!("demo:{}", i + 70), uri: String::new() }).collect())
            }
            Ok(Cmd::Credits(u, _)) => Ev::Credits(u, [("Nova Lane", "Main Artist • Background Vocalist • Composer", "spotify:artist:demo0"), ("R. Made-Up", "Composer • Lyricist", ""), ("Paula Harbor", "Producer", "")].map(|(a, b, c)| Credit { name: a.into(), roles: b.into(), uri: c.into() }).to_vec()),
            Ok(Cmd::Account) => Ev::Account(Account { user: "robin.demo".into(), plan: "Premium".into(), family: true, country: "DE".into(), language: "en".into(), mail_ok: Some(true), explicit_ok: true, followers: 12, following: 8 }),
            Ok(Cmd::Friends) => {
                let now = crate::app::unix_now();
                let f = |i: usize, name: &str, ago: i64| { let t = track(i * 5); Friend { uri: format!("spotify:user:demo{i}"), name: name.into(), pic: format!("demo:{}", i + 90), song: Some((Named { name: t.title.clone(), uri: t.uri.clone() }, t.artist_line(), Named { name: LISTS[i].into(), uri: format!("spotify:playlist:demo{i}") })), at: now - ago, recent: String::new() } };
                Ev::Friends(vec![f(1, "Sam", 40), f(2, "Alex", 2400), Friend { song: None, recent: "Nova Lane, Echo Orchard".into(), ..f(3, "Charlie", 0) }])
            }
            Ok(Cmd::Suggest(u, _)) => Ev::Suggest(u, (24..44).map(|i| Arc::new(track(i))).collect()),
            Ok(Cmd::Jam(true)) => Ev::Jam(Some(crate::backend::Jam { id: "1".into(), link: "https://example.com/jam/demo".into(), people: vec!["Robin".into(), "Sam".into()], mine: true })),
            Ok(Cmd::Scan(_)) => Ev::Page(Page::List(List { uri: crate::sound::LOCAL.into(), label: "On this PC".into(), title: "Local files".into(), total: 9, tracks: (0..9).map(|i| Arc::new(track(i))).collect(), ..Default::default() })),
            Ok(_) => continue,
        };
        let _ = ev.send(out);
        wake();
    }
}

pub fn stats() -> crate::stats::Stats {
    crate::stats::Stats::demo(&(0..40).map(|i| Arc::new(track(i))).collect::<Vec<_>>())
}
