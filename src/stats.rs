//! What was listened to, week by week: from the log Spotify hands out on request, from its list of recent plays on every
//! device, and measured here on the PC. The finished page of the phone app is something Spotify only gives to that app.
use crate::app::Player;
use crate::watch::{Watch, measured};
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

/// Anything shorter counts neither as a play nor as minutes, like at Spotify.
const COUNTS: u64 = 30_000;
/// Time up to this long that nothing else explains was songs played again, a longer one was silence. Not a rule of Spotify's: it
/// fits two weeks of the phone app's minutes to 0.6%, and anything from 15 to 20 minutes to 1.5%.
const REPLAYS: i64 = 16 * 60_000;
/// How many songs of a past week are kept, and how many weeks.
const KEEP: usize = 50;
const WEEKS: usize = 104;
/// Days for which every play is remembered, to go on top of a log that ends earlier.
const RECENT: i32 = 60;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Heard {
    pub track: Arc<Track>,
    pub plays: u32,
    pub ms: u64,
    /// Other ids this recording was played under.
    #[serde(default)]
    also: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Week {
    /// Days from 1970 to its Monday.
    pub monday: i32,
    pub days: [u64; 7],
    pub songs: Vec<Heard>,
    /// How many different songs there were, also those no longer kept.
    pub count: usize,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Stats {
    /// The newest one last.
    pub weeks: Vec<Week>,
    /// The day counting began.
    pub since: i32,
    /// Until when the numbers are Spotify's own, in seconds since 1970. 0 when they're all counted here.
    pub real: i64,
    /// What was counted here lately: when it ended, the song, how long, and whether it counts as a play.
    log: Vec<(i64, String, u64, bool)>,
    /// The same for plays on other devices: when, the song, how long. Without a song: something the list no longer names.
    away: Vec<(i64, String, u64)>,
    /// Up to when the plays Spotify knows are counted, in ms. Its name changes when old plays have to be read anew: `counted_to`
    /// (0.3.8) took two ids of one recording for two songs.
    pub known_to: i64,
    #[serde(skip)]
    now: Option<Now>,
}

/// The song being counted.
#[derive(Clone)]
struct Now {
    uri: String,
    at: Instant,
    pos: u32,
    heard: u64,
}

impl Heard {
    fn has(&self, uri: &str) -> bool {
        self.track.uri == uri || self.also.iter().any(|a| a == uri)
    }
}

/// A title without what stands behind it, like "Remastered" or "feat.".
fn plain(t: &Track) -> String {
    t.title.split(" (").next().unwrap_or("").split(" - ").next().unwrap_or("").to_lowercase()
}

/// Spotify often has one recording under several ids, from its single, its album and other countries. The phone counts it as one.
fn same(a: &Track, b: &Track) -> bool {
    a.ms.abs_diff(b.ms) < 2500 && !a.title.is_empty() && a.artists.first().map(|a| &a.name) == b.artists.first().map(|b| &b.name) && plain(a) == plain(b)
}

/// A file from the PC, not from Spotify.
fn is_own(uri: &str) -> bool {
    crate::sound::is_local(uri) || uri.starts_with("spotify:local:")
}

impl Week {
    fn trim(&mut self) {
        self.songs = self.top().into_iter().take(KEEP).cloned().collect();
    }

    pub fn ms(&self) -> u64 {
        self.days.iter().sum()
    }

    /// The most played songs first.
    pub fn top(&self) -> Vec<&Heard> {
        let mut v: Vec<_> = self.songs.iter().filter(|s| s.plays > 0).collect();
        v.sort_by_key(|s| std::cmp::Reverse((s.plays, s.ms)));
        v
    }

    /// The artists listened to the longest, with the time.
    pub fn artists(&self) -> Vec<(&Named, u64)> {
        let mut all: HashMap<&str, (&Named, u64)> = HashMap::new();
        for s in &self.songs {
            if let Some(a) = s.track.artists.first() {
                all.entry(if a.uri.is_empty() { &a.name } else { &a.uri }).or_insert((a, 0)).1 += s.ms;
            }
        }
        let mut v: Vec<_> = all.into_values().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.name.cmp(&b.0.name)));
        v
    }
}

impl Stats {
    /// Called whenever the app does anything. Returns true when a song ended, which is a good moment to save.
    pub fn tick(&mut self, p: &Player) -> bool {
        let Some(t) = &p.cur else { return false };
        let (at, pos) = (Instant::now(), p.pos());
        let fresh = |n: &Now| n.uri != t.uri || (pos < 3000 && n.pos > 30_000); // another song, or this one from the start
        let ended = self.now.as_ref().is_some_and(fresh);
        if ended {
            self.now = None;
        }
        let n = self.now.get_or_insert(Now { uri: t.uri.clone(), at, pos, heard: 0 });
        // while minimised the app only looks every few seconds; a longer gap means the PC slept
        let ms = (at - n.at).as_millis() as u64;
        (n.at, n.pos) = (at, pos);
        if p.playing && ms > 0 && ms < 15_000 {
            let before = n.heard;
            n.heard += ms;
            let counts = before < COUNTS && n.heard >= COUNTS;
            let now = crate::app::unix_now();
            if before == 0 {
                self.log.retain(|l| l.0 > now - RECENT as i64 * 86_400);
                self.log.push((now, t.uri.clone(), 0, false));
            }
            if let Some(l) = self.log.last_mut() {
                *l = (now, std::mem::take(&mut l.1), l.2 + ms, l.3 || counts);
            }
            if n.heard >= COUNTS {
                let ms = if counts { n.heard } else { ms };
                self.hear(&t.clone(), ms, counts, today());
            }
        }
        ended
    }

    /// Adds the time to its day and gives back the week.
    fn week_of(&mut self, ms: u64, day: i32) -> Option<&mut Week> {
        let monday = monday(day);
        if self.weeks.is_empty() || day < self.since {
            self.since = day;
        }
        // plays from other devices can arrive late, so it isn't always the newest week
        if let Err(i) = self.weeks.binary_search_by_key(&monday, |w| w.monday) {
            for w in self.weeks.iter_mut().filter(|w| w.songs.len() > KEEP && w.monday < monday - RECENT - 7) {
                w.trim();
            }
            self.weeks.insert(i, Week { monday, ..Default::default() });
            let extra = self.weeks.len().saturating_sub(WEEKS);
            self.weeks.drain(..extra);
        }
        let w = self.weeks.iter_mut().find(|w| w.monday == monday)?;
        w.days[(day - w.monday).clamp(0, 6) as usize] += ms;
        Some(w)
    }

    fn hear(&mut self, t: &Arc<Track>, ms: u64, counts: bool, day: i32) {
        // the phone leaves files of one's own out as well
        if is_own(&t.uri) {
            return;
        }
        let Some(w) = self.week_of(ms, day) else { return };
        let i = w.songs.iter().position(|s| s.has(&t.uri) || same(&s.track, t)).unwrap_or_else(|| {
            w.songs.push(Heard { track: t.clone(), plays: 0, ms: 0, also: vec![] });
            w.songs.len() - 1
        });
        let s = &mut w.songs[i];
        if !s.has(&t.uri) {
            s.also.push(t.uri.clone());
        }
        s.ms += ms;
        if counts {
            w.count += (s.plays == 0) as usize;
            s.plays += 1;
        }
    }

    /// Adds what Spotify knows from every device. What Rustify played itself is in there too, but it was measured here.
    ///
    /// `older` is from before Spotify's log begins: only when each song ended, and only its latest play in each session, so one
    /// played again has left a gap where it was before.
    pub fn played(&mut self, mut older: Vec<(i64, Arc<Track>)>, plays: Vec<Play>, day: impl Fn(i64) -> i32) {
        if self.known_to == 0 {
            self.away.clear();
            if self.real == 0 {
                self.take_over(Stats::default()); // Spotify knows these days better, only the measured plays stay
            }
        }
        let now = crate::app::unix_now();
        self.away.retain(|a| a.0 > now - RECENT as i64 * 86_400);
        // of two that ended at once, the longer one was most likely the one heard
        older.sort_by_key(|p| (p.0, std::cmp::Reverse(p.1.ms)));
        for same in older.chunk_by(|a, b| a.0 == b.0) {
            let (from, end) = (std::mem::replace(&mut self.known_to, same[0].0), same[0].0);
            let gap = if from == 0 { i64::MAX } else { end - from };
            let at = end / 1000;
            let (mut left, mut other) = (gap, 0);
            for (_, t) in same {
                let ms = left.min(t.ms as i64);
                left -= ms;
                let mine = |l: &(i64, String, u64, bool)| (at > l.0 - l.2 as i64 / 1000 + 2 && at <= l.0 + 10) || (l.1 == t.uri && at > l.0 && at < l.0 + 3600);
                if !self.log.iter().any(mine) {
                    other += ms as u64;
                    self.elsewhere(at, t, ms as u64, &day);
                }
            }
            if gap < REPLAYS && at > self.real {
                let measured: u64 = self.log.iter().filter(|l| l.0 * 1000 > from && l.0 <= at + 10).map(|l| l.2).sum();
                let ms = (gap as u64).saturating_sub(other + measured);
                if ms > 0 {
                    self.away.push((at, String::new(), ms));
                    self.week_of(ms, day(at));
                }
            }
        }
        for p in plays {
            let end = p.at + p.ms as i64;
            self.known_to = self.known_to.max(end);
            if let Some(own) = p.own {
                // the stopwatch has Rustify's part already, once that was long enough to count
                let (ms, counts) = if own >= COUNTS { (p.ms.saturating_sub(own), false) } else { (p.ms, true) };
                let at = end / 1000;
                if ms > 0 && at > self.real {
                    self.away.push((at, if counts { p.track.uri.clone() } else { String::new() }, ms));
                    self.hear(&p.track, ms, counts, day(at));
                }
                continue;
            }
            let is_it = |uri: &str| uri == p.track.uri || self.weeks.iter().rev().take(2).flat_map(|w| &w.songs).any(|s| s.has(uri) && same(&s.track, &p.track));
            let mine = |l: &(i64, String, u64, bool)| {
                let (to, from) = (l.0 * 1000, l.0 * 1000 - l.2 as i64);
                (to > p.at && to <= p.next + SLACK && is_it(&l.1)) || (to.min(end) - from.max(p.at)) * 2 > p.ms as i64
            };
            if !self.log.iter().any(mine) {
                self.elsewhere(end / 1000, &p.track, p.ms, &day);
            }
        }
    }

    fn elsewhere(&mut self, at: i64, t: &Arc<Track>, ms: u64, day: &impl Fn(i64) -> i32) {
        if ms >= COUNTS && at > self.real && !is_own(&t.uri) {
            self.away.push((at, t.uri.clone(), ms));
            self.hear(t, ms, true, day(at));
        }
    }

    /// Spotify's own log takes the place of everything counted here up to its end. What came after it stays.
    pub fn take_over(&mut self, spotify: Stats) {
        let (now, known_to, real) = (self.now.take(), self.known_to, spotify.real);
        let old = std::mem::replace(self, Stats { now, known_to, ..spotify });
        let songs: HashMap<&str, &Arc<Track>> = old.weeks.iter().flat_map(|w| &w.songs).flat_map(|s| s.also.iter().chain([&s.track.uri]).map(move |u| (u.as_str(), &s.track))).collect();
        for l in old.log.into_iter().filter(|l| l.0 > real) {
            if let Some(t) = songs.get(l.1.as_str()).filter(|_| l.3) {
                self.hear(t, l.2, true, local_day(l.0));
            }
            self.log.push(l);
        }
        for a in old.away.into_iter().filter(|a| a.0 > real) {
            if a.1.is_empty() {
                self.week_of(a.2, local_day(a.0));
            } else if let Some(t) = songs.get(a.1.as_str()) {
                self.hear(t, a.2, true, local_day(a.0));
            }
            self.away.push(a);
        }
    }

    /// Reads the files Spotify sends as "extended streaming history". `day` tells the local day of a moment.
    pub fn read(files: &[Vec<u8>], day: impl Fn(i64) -> i32) -> Option<Stats> {
        /// One play. The files also hold things like addresses and devices, which are none of our business.
        #[derive(Deserialize)]
        struct Line {
            ts: String,
            ms_played: u64,
            spotify_track_uri: Option<String>,
            master_metadata_track_name: Option<String>,
            master_metadata_album_artist_name: Option<String>,
        }
        let mut lines: Vec<(i64, Line)> = files.iter().filter_map(|f| serde_json::from_slice::<Vec<Line>>(f).ok()).flatten().filter_map(|l| Some((moment(&l.ts)?, l))).collect();
        lines.sort_by_key(|l| l.0);
        let real = lines.last()?.0;
        let from = monday(day(real)) - 7 * (WEEKS as i32 - 1);
        let (mut s, mut known) = (Stats { real, ..Default::default() }, HashMap::<String, Arc<Track>>::new());
        for (at, l) in lines {
            let (d, Some(uri)) = (day(at), l.spotify_track_uri) else { continue }; // podcasts have no song
            if d < from || l.ms_played < COUNTS {
                continue;
            }
            let t = known.entry(uri).or_insert_with_key(|uri| {
                let by = Named { name: l.master_metadata_album_artist_name.unwrap_or_default(), uri: String::new() };
                Arc::new(Track { uri: uri.clone(), title: l.master_metadata_track_name.unwrap_or_default(), artists: vec![by], ..Default::default() })
            });
            s.hear(t, l.ms_played, true, d);
        }
        for w in &mut s.weeks {
            w.trim();
        }
        (!s.weeks.is_empty()).then_some(s)
    }

    pub fn week(&self, monday: i32) -> Option<&Week> {
        self.weeks.iter().find(|w| w.monday == monday)
    }

    /// Made-up weeks for trying the page out.
    pub fn demo(songs: &[Arc<Track>]) -> Stats {
        let mut s = Stats::default();
        let first = monday(today()) - 21;
        for d in 0..=today() - first {
            for i in 0..(9 + d * 5 % 11) as usize {
                let t = &songs[(i * i + d as usize * 3) % songs.len()];
                s.hear(t, t.ms as u64, true, first + d);
            }
        }
        s
    }
}

/// Today as days since 1970, by the clock on the wall.
pub fn today() -> i32 {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    days(t.wYear as i32, t.wMonth as i32, t.wDay as i32)
}

pub fn days(y: i32, m: i32, d: i32) -> i32 {
    // counting years from March puts the leap day last
    let (y, m) = (y - (m < 3) as i32, (m + 9) % 12);
    y * 365 + y / 4 - y / 100 + y / 400 + (m * 306 + 5) / 10 + d - 1 - 719_468
}

/// Seconds since 1970 of a time like "2026-12-31T07:15:06Z".
pub fn moment(s: &str) -> Option<i64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i32>().ok();
    let (m, d) = (n(5, 7).filter(|m| (1..=12).contains(m))?, n(8, 10)?);
    let y = n(0, 4).filter(|y| (1970..3000).contains(y))?;
    Some(days(y, m, d) as i64 * 86_400 + (n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?) as i64)
}

/// The day it was here, summer time included.
pub fn local_day(at: i64) -> i32 {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let t = ((at + 11_644_473_600) * 10_000_000) as u64;
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        let ok = FileTimeToSystemTime(&FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 }, &mut utc).and_then(|_| SystemTimeToTzSpecificLocalTime(None, &utc, &mut here));
        if ok.is_err() { at.div_euclid(86_400) as i32 } else { days(here.wYear as i32, here.wMonth as i32, here.wDay as i32) }
    }
}

/// The song files inside the ZIP that Spotify sends.
pub fn unzip(z: &[u8]) -> Vec<Vec<u8>> {
    let u16 = |at: usize| Some(u16::from_le_bytes(z.get(at..at + 2)?.try_into().ok()?) as usize);
    let u32 = |at: usize| Some(u32::from_le_bytes(z.get(at..at + 4)?.try_into().ok()?) as usize);
    let mut out = vec![];
    let mut walk = || -> Option<()> {
        let end = z.windows(4).rposition(|w| w == b"PK\x05\x06")?;
        let mut at = u32(end + 16)?;
        for _ in 0..u16(end + 10)? {
            if z.get(at..at + 4)? != b"PK\x01\x02" {
                break;
            }
            let (how, size, file) = (u16(at + 10)?, u32(at + 20)?, u32(at + 42)?);
            let name = String::from_utf8_lossy(z.get(at + 46..at + 46 + u16(at + 28)?)?).into_owned();
            at += 46 + u16(at + 28)? + u16(at + 30)? + u16(at + 32)?;
            if !is_history(&name) {
                continue;
            }
            let start = file + 30 + u16(file + 26)? + u16(file + 28)?;
            let raw = z.get(start..start + size)?;
            let mut plain = vec![];
            match how {
                0 => plain.extend_from_slice(raw),
                _ => drop(std::io::Read::read_to_end(&mut std::io::Read::take(flate2::read::DeflateDecoder::new(raw), 256 << 20), &mut plain)),
            }
            out.push(plain);
        }
        Some(())
    };
    walk();
    out
}

/// "Streaming_History_Audio_2025-2026_3.json", or "endsong_3.json" in older ones.
pub fn is_history(name: &str) -> bool {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    name.ends_with(".json") && (name.starts_with("Streaming_History_Audio") || name.starts_with("endsong"))
}

/// 1 January 1970 was a Thursday.
pub fn monday(day: i32) -> i32 {
    day - (day + 3).rem_euclid(7)
}

fn date(day: i32) -> (i32, usize, i32) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = (mp + 2) % 12;
    (yoe + era * 400 + (m < 2) as i32, m as usize, doy - (153 * mp + 2) / 5 + 1)
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

pub fn day_name(day: i32) -> String {
    let (y, m, d) = date(day);
    format!("{} {d}, {y}", MONTHS[m])
}

/// "Dec 21 – 27", "Nov 30 – Dec 6" or, across a new year, "Dec 28, 2026 – Jan 3, 2027".
pub fn week_name(monday: i32) -> String {
    let ((y1, m1, d1), (y2, m2, d2)) = (date(monday), date(monday + 6));
    if y1 != y2 {
        format!("{} \u{2013} {}", day_name(monday), day_name(monday + 6))
    } else if m1 != m2 {
        format!("{} {d1} \u{2013} {} {d2}", MONTHS[m1], MONTHS[m2])
    } else {
        format!("{} {d1} \u{2013} {d2}", MONTHS[m1])
    }
}

/// A song heard on any device, times in ms.
pub struct Play {
    /// When it began.
    pub at: i64,
    pub ms: u64,
    /// When the next song in the log began.
    pub next: i64,
    pub track: Arc<Track>,
    /// Timed while it ran, and how much of that ran in Rustify, which has its own stopwatch.
    pub own: Option<u64>,
}

/// Anything shorter between two songs is loading, not a pause.
const PAUSE: i64 = 5000;
/// Songs can overlap this much, by crossfade and by the clocks of two devices.
pub const SLACK: i64 = 15_000;

/// Works out how long each song was heard. `starts` is Spotify's log, with every play but only its beginning; `ends` is the list of
/// recent plays, which knows when the latest play of a song in each session ended. Both are in order.
///
/// A song on repeat is in the log only once, so the time until the next one tells how often it ran. Neither is a song that was started
/// again with nothing in between, so a little more time than its length counts as a second play.
/// shortcut: a plain pause looks the same, seen on two songs only; ask the live player state if the counts come out too high.
pub fn work_out(starts: &[(i64, Arc<Track>)], ends: &[(i64, Arc<Track>)], watch: &Watch) -> Vec<Play> {
    let mut out = vec![];
    let names: Vec<_> = starts.iter().map(|s| (s.0, s.1.uri.as_str())).collect();
    let timed = measured(watch, &names);
    for (i, (start, t)) in starts.iter().enumerate() {
        let next = starts.get(i + 1).map_or(i64::MAX, |n| n.0);
        if let Some(v) = &timed[i] {
            out.extend(v.iter().filter(|h| h.ms >= COUNTS as i64).map(|h| Play { at: h.at, ms: h.ms as u64, next, track: t.clone(), own: Some(h.own as u64) }));
            continue;
        }
        let later = &ends[ends.partition_point(|e| e.0 <= *start)..];
        let end = later.iter().take_while(|e| e.0 <= next.saturating_add(4000)).find(|e| e.1.uri == t.uri || plain(&e.1) == plain(t)).map(|e| e.0.min(next));
        let len = t.ms as i64;
        let took = end.unwrap_or(next) - start;
        let long = took > len + REPLAYS;
        let mut left = match end {
            _ if !long => took,
            Some(_) => len, // paused for long, then went on
            None => 0,      // still playing, or only opened
        };
        let mut at = *start;
        let mut add = |at, ms| out.push(Play { at, ms: ms as u64, next: end.unwrap_or(next), track: t.clone(), own: None });
        while left >= COUNTS as i64 && len >= COUNTS as i64 {
            let ms = left.min(len);
            left -= ms;
            if ms == len && (long || (PAUSE..COUNTS as i64).contains(&left)) {
                add(at, ms / 2);
                add(at + ms / 2, ms / 2);
            } else {
                add(at, ms);
            }
            at += len;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weeks_have_the_right_names() {
        // 31 December 2026, a Thursday
        let day = 20_818;
        assert_eq!((day_name(day), week_name(monday(day))), ("Dec 31, 2026".into(), "Dec 28, 2026 \u{2013} Jan 3, 2027".into()));
        assert_eq!((week_name(monday(day - 7)), week_name(monday(day - 28))), ("Dec 21 \u{2013} 27".into(), "Nov 30 \u{2013} Dec 6".into()));
        assert_eq!((day_name(59), day_name(11_016)), ("Mar 1, 1970".into(), "Feb 29, 2000".into()));
        assert!((20_600..60_000).contains(&today()));
    }

    #[test]
    fn listening_adds_up() {
        let t = |uri: &str, by: &str| Arc::new(Track { uri: uri.into(), ms: 200_000, artists: vec![Named { name: by.into(), uri: by.into() }], ..Default::default() });
        let (a, b, c) = (t("a", "x"), t("b", "y"), t("c", "y"));
        let mut s = Stats::default();
        let day = monday(20_818);
        s.hear(&a, 90_000, true, day);
        s.hear(&a, 90_000, true, day + 1);
        s.hear(&b, 100_000, true, day + 1);
        s.hear(&c, 100_000, false, day + 6);
        let w = &s.weeks[0];
        assert_eq!((w.ms(), w.days[1], w.count, w.songs.len()), (380_000, 190_000, 2, 3));
        assert_eq!((w.top()[0].track.uri.as_str(), w.top().len(), w.artists()[0].0.name.as_str()), ("a", 2, "y"));
        // the next week starts fresh
        s.hear(&c, 1000, false, day + 7);
        assert_eq!((s.weeks.len(), s.weeks[0].songs.len(), s.weeks[0].count, s.weeks[1].ms(), s.since), (2, 3, 2, 1000, day));
    }

    #[test]
    fn plays_from_every_device_count_once() {
        let t = |uri: &str, sec: u32| Arc::new(Track { uri: uri.into(), ms: sec * 1000, ..Default::default() });
        let day = |at: i64| at.div_euclid(86_400) as i32;
        let now = crate::app::unix_now() - 5000;
        let mut s = Stats::default();
        // counted before the list was known: only what is in the log stays
        s.hear(&t("unlogged", 200), 200_000, true, day(now));
        s.hear(&t("here", 200), 150_000, true, day(now));
        s.log.push((now, "here".into(), 150_000, true));
        let at = |sec: i64| (now + sec) * 1000;
        s.played(vec![(at(3), t("here", 200)), (at(3), t("stray", 250)), (at(-600), t("first", 100)), (at(-560), t("part", 200)), (at(-559), t("skipped", 200)), (at(-9 * 86_400), t("old", 100))], vec![], day);
        let sum = |s: &Stats| s.weeks.iter().map(Week::ms).sum::<u64>() / 1000;
        // the gap before "here" is 562 s: 150 were measured, the others were songs played again
        assert_eq!((sum(&s), s.away.len(), s.known_to), (150 + 100 + 40 + 100 + 412, 4, at(3)));
        assert!(s.weeks.len() >= 2 && s.weeks.windows(2).all(|w| w[0].monday < w[1].monday));
        // then the log: one that Rustify measured with a pause in it, and one from the phone that is on repeat
        s.log.push((now + 400, "here".into(), 200_000, true));
        s.played(vec![], work_out(&[(at(50), t("here", 200)), (at(400), t("long", 300)), (at(1050), t("next", 90))], &[(at(400), t("here", 200))], &Watch::default()), day);
        assert_eq!((sum(&s), s.away.len(), s.known_to), (802 + 650, 7, at(1050)));
        // a real log takes over up to its end, the later plays stay
        s.take_over(Stats { real: now - 580, ..Default::default() });
        assert_eq!((sum(&s), s.known_to), (150 + 200 + 40 + 412 + 650, at(1050)));
    }

    #[test]
    fn timed_plays_count_once_however_often_the_log_is_read() {
        use crate::watch::Look;
        let t = |uri: &str| Arc::new(Track { uri: uri.into(), ms: 200_000, ..Default::default() });
        let zero = crate::app::unix_now() * 1000 - 3_000_000;
        // a phone plays "a" for 100 s, pauses, ends it, plays it again, then "b"; "a" is in the log only once
        let script = [(0, "z", true, 0), (20, "a", true, 0), (120, "a", false, 100), (420, "a", true, 100), (520, "a", true, 0), (720, "b", true, 0), (920, "c", true, 0)];
        let starts = [(zero + 20_000, t("a")), (zero + 720_000, t("b")), (zero + 920_000, t("c"))];
        let (mut w, mut s) = (Watch::default(), Stats { known_to: zero, ..Default::default() });
        for sec in (0..=1000).step_by(10) {
            let e = script.iter().rev().find(|e| e.0 <= sec).unwrap();
            w.see(Look { uri: e.1.into(), device: "phone".into(), playing: e.2, pos: e.3 * 1000, ts: zero + e.0 * 1000, len: 200_000, now: zero + sec * 1000, ..Default::default() });
            // the log is read once a minute, from the last thing known
            if sec % 60 == 0 {
                let seen: Vec<_> = starts.iter().filter(|s| s.0 <= zero + sec * 1000).cloned().collect();
                let mut new = work_out(&seen, &[], &w);
                new.retain(|p| p.at >= s.known_to - SLACK);
                s.played(vec![], new, |at| at.div_euclid(86_400) as i32);
            }
        }
        let plays: u32 = s.weeks.iter().flat_map(|w| &w.songs).map(|s| s.plays).sum();
        let sec = s.weeks.iter().map(Week::ms).sum::<u64>() / 1000;
        assert_eq!((plays, sec), (3, 600));
    }

    #[test]
    fn one_recording_is_one_song() {
        let t = |uri: &str, title: &str, ms: u32| Arc::new(Track { uri: uri.into(), title: title.into(), ms, artists: vec![Named { name: "Band".into(), ..Default::default() }], ..Default::default() });
        let mut s = Stats::default();
        let now = crate::app::unix_now();
        for t in [t("a", "Song", 200_000), t("b", "Song - Remastered", 201_000), t("c", "Song - Live", 260_000), t("local:x", "Song", 200_000)] {
            s.elsewhere(now, &t, 100_000, &|_| 20_818);
        }
        let plays = |s: &Stats| s.weeks[0].top().iter().map(|h| (h.track.uri.clone(), h.plays)).collect::<Vec<_>>();
        assert_eq!((plays(&s), s.weeks[0].count, s.weeks[0].ms()), (vec![("a".into(), 2), ("c".into(), 1)], 2, 300_000));
        // reading a ZIP keeps the plays under the other id
        s.take_over(Stats::default());
        assert_eq!(s.weeks.iter().flat_map(|w| &w.songs).map(|h| h.plays).sum::<u32>(), 3);
    }

    #[test]
    fn plays_are_worked_out_from_their_beginnings() {
        let t = |uri: &str, title: &str, sec: u32| Arc::new(Track { uri: uri.into(), title: title.into(), ms: sec * 1000, ..Default::default() });
        let hour = 3_600_000;
        let starts = [
            (0, t("a", "Song", 182)),                 // three times on repeat
            (544_000, t("b", "Skipped", 200)),        // left after 20 s
            (564_000, t("c", "Paused", 200)),         // went on hours later, and is under another id in the list
            (3 * hour, t("d", "Opened", 200)),        // never played
            (9 * hour, t("e", "Broken off", 200)),    // then silence
            (9 * hour + 400_000, t("f", "Now", 200)), // still playing
        ];
        let ends = [(2 * hour, t("c2", "Paused - Remaster", 201)), (9 * hour + 50_000, t("e", "Broken off", 200))];
        let got: Vec<_> = work_out(&starts, &ends, &Watch::default()).iter().map(|p| (p.at / 1000, p.ms / 1000, p.track.uri.clone())).collect();
        assert_eq!(got, [(0, 182, "a".into()), (182, 182, "a".into()), (364, 180, "a".into()), (564, 100, "c".into()), (664, 100, "c".into()), (9 * 3600, 50, "e".into())]);
        // 203 s for a song of 180 s: a short pause
        let got: Vec<_> = work_out(&[(0, t("n", "Short pause", 180)), (203_000, t("o", "Next", 200))], &[], &Watch::default()).iter().map(|p| p.ms / 1000).collect();
        assert_eq!(got, [90, 90]);
    }

    #[test]
    fn spotifys_own_log_is_read_and_continued() {
        let line = |ts: &str, ms: u32, uri: &str| format!(r#"{{"ts":"{ts}","ip_addr":"x","ms_played":{ms},"spotify_track_uri":{uri},"master_metadata_track_name":"T","master_metadata_album_artist_name":"A"}}"#);
        let file = format!("[{}]", [line("2026-12-28T10:00:00Z", 200_000, "\"one\""), line("2026-12-22T10:00:00Z", 30_000, "\"one\""), line("2026-12-28T11:00:00Z", 29_999, "\"two\""), line("2026-12-28T12:00:00Z", 900_000, "null")].join(","));
        let day = |at: i64| at.div_euclid(86_400) as i32;
        // a ZIP with one packed file and one that isn't about songs
        let mut zip = vec![];
        let mut index = vec![];
        for (name, text) in [("my/Streaming_History_Audio_2026_1.json", file.as_str()), ("my/Identity.json", "{}")] {
            let mut e = flate2::write::DeflateEncoder::new(vec![], Default::default());
            std::io::Write::write_all(&mut e, text.as_bytes()).unwrap();
            let raw = e.finish().unwrap();
            let at = zip.len() as u32;
            let sizes = [(raw.len() as u32).to_le_bytes(), (text.len() as u32).to_le_bytes()].concat();
            zip.extend([&b"PK\x03\x04\x14\0\0\0\x08\0\0\0\0\0\0\0\0\0"[..], &sizes, &(name.len() as u16).to_le_bytes(), &[0, 0], name.as_bytes(), &raw].concat());
            index.extend([&b"PK\x01\x02\x14\0\x14\0\0\0\x08\0\0\0\0\0\0\0\0\0"[..], &sizes, &(name.len() as u16).to_le_bytes(), &[0; 12], &at.to_le_bytes(), name.as_bytes()].concat());
        }
        let start = zip.len() as u32;
        let tail = [&b"PK\x05\x06\0\0\0\0\x02\0\x02\0"[..], &(index.len() as u32).to_le_bytes(), &start.to_le_bytes(), &[0, 0]].concat();
        zip.extend([index, tail].concat());
        let files = unzip(&zip);
        assert_eq!((files.len(), files[0] == file.as_bytes()), (1, true));
        assert!(unzip(&zip[..zip.len() / 2]).is_empty() && unzip(b"PK\x05\x06").is_empty());

        let spotify = Stats::read(&files, day).unwrap();
        let w = &spotify.weeks;
        assert_eq!((w.len(), w[0].ms(), w[1].ms(), w[1].count, w[1].top()[0].plays), (2, 30_000, 200_000, 1, 1));
        assert_eq!(spotify.real, moment("2026-12-28T12:00:00Z").unwrap());
        assert!(Stats::read(&[b"nonsense".to_vec()], day).is_none());

        // counted here before and after that log ends: only what came after is added
        let mut s = Stats::default();
        let t = Arc::new(Track { uri: "one".into(), ..Default::default() });
        for at in [spotify.real - 60, spotify.real + 60] {
            s.hear(&t, 50_000, true, day(at));
            s.log.push((at, t.uri.clone(), 50_000, true));
        }
        s.take_over(spotify);
        assert_eq!((s.weeks[1].ms(), s.weeks[1].top()[0].plays, s.log.len()), (250_000, 2, 1));
        assert_eq!((day(moment("2000-02-29T23:59:59Z").unwrap()), moment("never")), (11_016, None));
        assert!((local_day(1_798_700_000) - day(1_798_700_000)).abs() <= 1);
    }
}
