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
        return Page::Artist(Artist {
            uri: uri.into(),
            name: ARTISTS[n].into(),
            cover: format!("demo:{}", n + 20),
            bio: "A made-up band for trying Rustify out. They formed in a harbor town, wrote three albums about the weather and still rehearse above a bakery.".into(),
            top: (0..24).filter(|i| i * 7 % 8 == n).chain(0..8).take(10).map(|i| Arc::new(track(i))).collect(),
            shelves: vec![Shelf { title: "Albums".into(), cards: cards(1) }, Shelf { title: "Singles and EPs".into(), cards: cards(3) }, Shelf { title: "Fans also like".into(), cards: others }],
        });
    }
    let album = uri.contains(":album:");
    let tracks = if uri == LIKED { some(0, 60) } else if album { (0..12).map(|i| { let mut t = track(n + i * 8); t.artists.truncate(1); t.artists[0] = Named { name: ARTISTS[n % 8].into(), uri: format!("spotify:artist:demo{n}") }; t.title = SONGS[(n + i * 5) % 24].into(); Arc::new(t) }).collect() } else { some(n * 3, 40) };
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
    })
}

fn library() -> Library {
    let item = |uri: String, title: &str, kind, owner: &str, cover: usize| LibItem { uri, title: title.into(), kind, owner: owner.into(), cover: format!("demo:{cover}") };
    let mut items: Vec<_> = (0..9).map(|i| item(format!("spotify:playlist:demo{i}"), LISTS[i], Kind::Playlist, if i % 3 == 1 { "Spotify" } else { "Robin" }, i + 40)).collect();
    items.extend((0..5).map(|i| item(format!("spotify:artist:demo{i}"), ARTISTS[i], Kind::Artist, "", i + 20)));
    items.extend((0..6).map(|i| item(format!("spotify:album:demo{i}"), ALBUMS[i], Kind::Album, ARTISTS[i], i)));
    Library { user: "Robin".into(), items, liked: (0..60).step_by(3).map(|i| format!("spotify:track:demo{i}")).collect() }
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
            Ok(Cmd::Play(u, ms)) => { now = Some((u.clone(), Instant::now(), ms, true)); Ev::Playing(u, ms) }
            Ok(Cmd::Pause) => { let Some(n) = &mut now else { continue }; n.2 = at(n); n.3 = false; Ev::Paused(n.0.clone(), n.2) }
            Ok(Cmd::Resume) => { let Some(n) = &mut now else { continue }; n.1 = Instant::now(); n.3 = true; Ev::Playing(n.0.clone(), n.2) }
            Ok(Cmd::Seek(ms)) => { let Some(n) = &mut now else { continue }; (n.1, n.2) = (Instant::now(), ms); if n.3 { Ev::Playing(n.0.clone(), ms) } else { Ev::Paused(n.0.clone(), ms) } }
            Ok(Cmd::Lyrics(t)) => {
                let words = ["Lights come up across the city", "Every word lands right on time", "Hold the note and let it ring", "One more round, we are not done yet", "Turn it up and sing along", "Last line fading into the night"];
                Ev::Lyrics(t.uri.clone(), (0..t.ms / 4000).map(|i| (i * 4000 + 1000, words[i as usize % 6].to_string())).collect())
            }
            Ok(_) => continue,
        };
        let _ = ev.send(out);
        wake();
    }
}
