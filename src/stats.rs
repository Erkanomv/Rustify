//! What was listened to, week by week: from the log Spotify hands out on request, from its list of recent plays on every
//! device, and measured here on the PC. The finished page of the phone app is something Spotify only gives to that app.
use crate::app::Player;
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

/// Anything shorter counts neither as a play nor as minutes, like at Spotify.
const COUNTS: u64 = 30_000;
/// A gap between two plays up to this long was songs played again on another device, a longer one was silence. Not a rule of
/// Spotify's: it fits two weeks of the phone app's minutes to 0.5%, and anything from 15 to 20 minutes to 1.5%.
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
    /// When the newest play known from Spotify's list ended, in ms. Its name changes when old plays have to be read anew:
    /// `noted` (0.3.3) missed songs played again, `listed_to` (0.3.5) didn't know the PC app's log.
    pub heard_to: i64,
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
        let Some(w) = self.week_of(ms, day) else { return };
        let i = w.songs.iter().position(|s| s.track.uri == t.uri).unwrap_or_else(|| {
            w.songs.push(Heard { track: t.clone(), plays: 0, ms: 0 });
            w.songs.len() - 1
        });
        let s = &mut w.songs[i];
        s.ms += ms;
        if counts {
            w.count += (s.plays == 0) as usize;
            s.plays += 1;
        }
    }

    /// Adds plays from Spotify's list, which has them from every device: when each one ended, in ms, and the song. What Rustify
    /// played itself is in there too, but it was measured here.
    ///
    /// The list keeps only the latest play of a song in each session. Looking every minute sees them all; when nobody `watched`,
    /// a song played again has left a gap where it was before.
    pub fn listed(&mut self, mut plays: Vec<(i64, Arc<Track>)>, watched: bool, day: impl Fn(i64) -> i32) {
        if self.heard_to == 0 {
            self.away.clear();
            if self.real == 0 {
                self.take_over(Stats::default()); // the list knows these days better, only the measured plays stay
            }
        }
        let now = crate::app::unix_now();
        self.away.retain(|a| a.0 > now - RECENT as i64 * 86_400);
        // of two that ended at once, the longer one was most likely the one heard
        plays.sort_by_key(|p| (p.0, std::cmp::Reverse(p.1.ms)));
        for same in plays.chunk_by(|a, b| a.0 == b.0) {
            let (from, end) = (std::mem::replace(&mut self.heard_to, same[0].0), same[0].0);
            let gap = if from == 0 { i64::MAX } else { end - from };
            let at = end / 1000;
            let (mut left, mut elsewhere) = (gap, 0);
            for (_, t) in same {
                // shortcut: a song broken off before a long pause counts in full; watch the devices live if that turns out to matter
                let ms = left.min(t.ms as i64);
                left -= ms;
                let mine = |l: &(i64, String, u64, bool)| (at > l.0 - l.2 as i64 / 1000 + 2 && at <= l.0 + 10) || (l.1 == t.uri && at > l.0 && at < l.0 + 3600);
                if self.log.iter().any(mine) {
                    continue;
                }
                elsewhere += ms as u64;
                // the phone leaves files of one's own out as well
                if ms as u64 >= COUNTS && at > self.real && !t.uri.starts_with("spotify:local:") {
                    self.away.push((at, t.uri.clone(), ms as u64));
                    self.hear(t, ms as u64, true, day(at));
                }
            }
            if !watched && gap < REPLAYS && at > self.real {
                let measured: u64 = self.log.iter().filter(|l| l.0 * 1000 > from && l.0 <= at + 10).map(|l| l.2).sum();
                let ms = (gap as u64).saturating_sub(elsewhere + measured);
                if ms > 0 {
                    self.away.push((at, String::new(), ms));
                    self.week_of(ms, day(at));
                }
            }
        }
    }

    /// Spotify's own log takes the place of everything counted here up to its end. What came after it stays.
    pub fn take_over(&mut self, spotify: Stats) {
        let (now, heard_to, real) = (self.now.take(), self.heard_to, spotify.real);
        let old = std::mem::replace(self, Stats { now, heard_to, ..spotify });
        let songs: HashMap<&str, &Arc<Track>> = old.weeks.iter().flat_map(|w| &w.songs).map(|s| (s.track.uri.as_str(), &s.track)).collect();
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

fn days(y: i32, m: i32, d: i32) -> i32 {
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

/// Puts the plays the list has lost back into it, from the log of Spotify's own app on this PC. That one has every play, but only
/// when it began; `log` has them in order.
pub fn with_replays(list: &mut Vec<(i64, Arc<Track>)>, log: &[(i64, Arc<Track>)]) {
    // a recording can have two ids, and one of them its own ending in the title
    let name = |t: &Track| t.title.split(" (").next().unwrap_or("").split(" - ").next().unwrap_or("").to_lowercase();
    let mut lost = vec![];
    for w in log.windows(2) {
        let ((start, t), next) = (&w[0], w[1].0);
        let listed = |p: &(i64, Arc<Track>)| p.0 >= *start && p.0 <= next + 4000 && (p.1.uri == t.uri || name(&p.1) == name(t));
        if !list.iter().any(listed) {
            // under the id the list has for it, or it would count as two songs
            let same = list.iter().find(|p| name(&p.1) == name(t) && p.1.ms.abs_diff(t.ms) < 5000 && p.1.artists.first().map(|a| &a.name) == t.artists.first().map(|a| &a.name));
            lost.push(((start + t.ms as i64).min(next), same.map_or(t, |p| &p.1).clone()));
        }
    }
    list.extend(lost);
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
        s.listed(vec![(at(3), t("here", 200)), (at(3), t("stray", 250)), (at(-600), t("first", 100)), (at(-560), t("part", 200)), (at(-559), t("skipped", 200)), (at(-9 * 86_400), t("old", 100))], false, day);
        let sum = |s: &Stats| s.weeks.iter().map(Week::ms).sum::<u64>() / 1000;
        // the gap before "here" is 562 s: 150 were measured, the others were songs played again
        assert_eq!((sum(&s), s.away.len(), s.heard_to), (150 + 100 + 40 + 100 + 412, 4, at(3)));
        assert!(s.weeks.len() >= 2 && s.weeks.windows(2).all(|w| w[0].monday < w[1].monday));
        // later, watched: this one went on from Rustify, two ended at once on the phone, and one was played again after a pause
        s.listed(vec![(at(60), t("here", 200)), (at(400), t("short", 100)), (at(400), t("long", 300))], true, day);
        s.listed(vec![(at(900), t("long", 300))], true, day);
        assert_eq!((sum(&s), s.away.len()), (802 + 300 + 40 + 300, 7));
        // a real log takes over up to its end, the later plays stay
        s.take_over(Stats { real: now - 580, ..Default::default() });
        assert_eq!((sum(&s), s.heard_to), (150 + 40 + 412 + 640, at(900)));
    }

    #[test]
    fn lost_replays_come_back() {
        let t = |uri: &str, title: &str| Arc::new(Track { uri: uri.into(), title: title.into(), ms: 200_000, ..Default::default() });
        let (a, b) = (t("a", "Song"), t("b", "Other"));
        // a, b, a again, and a stopped halfway: the list only has the last a, and b under its other id
        let mut list = vec![(397_000, t("b2", "Other - Remaster")), (700_000, a.clone())];
        with_replays(&mut list, &[(0, a.clone()), (197_000, b.clone()), (394_000, a.clone()), (640_000, a.clone()), (9_000_000, b), (9_900_000, a)]);
        list.sort_by_key(|p| p.0);
        assert_eq!(list.iter().map(|p| (p.0, p.1.uri.as_str())).collect::<Vec<_>>(), [(197_000, "a"), (397_000, "b2"), (594_000, "a"), (700_000, "a"), (9_200_000, "b2")]);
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
