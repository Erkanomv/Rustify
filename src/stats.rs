//! What was listened to, week by week, counted here on the PC. Spotify only shows its own numbers in the phone app.
use crate::app::Player;
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

/// A song counts as played after half a minute, like at Spotify.
const COUNTS: u64 = 30_000;
/// How many songs of a past week are kept, and how many weeks.
const KEEP: usize = 50;
const WEEKS: usize = 104;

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
            let counts = before < COUNTS.min(t.ms as u64 / 2) && n.heard >= COUNTS.min(t.ms as u64 / 2);
            self.hear(t, ms, counts, today());
        }
        ended
    }

    fn hear(&mut self, t: &Arc<Track>, ms: u64, counts: bool, day: i32) {
        let monday = monday(day);
        if self.weeks.is_empty() {
            self.since = day;
        }
        if self.weeks.last().is_none_or(|w| w.monday < monday) {
            if let Some(w) = self.weeks.last_mut() {
                let mut top: Vec<Heard> = w.top().into_iter().cloned().collect();
                top.truncate(KEEP);
                w.songs = top;
            }
            self.weeks.push(Week { monday, ..Default::default() });
            let extra = self.weeks.len().saturating_sub(WEEKS);
            self.weeks.drain(..extra);
        }
        let Some(w) = self.weeks.last_mut() else { return };
        w.days[(day - w.monday).clamp(0, 6) as usize] += ms;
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
    // counting years from March puts the leap day last
    let (y, m, d) = (t.wYear as i32 - (t.wMonth < 3) as i32, (t.wMonth as i32 + 9) % 12, t.wDay as i32);
    y * 365 + y / 4 - y / 100 + y / 400 + (m * 306 + 5) / 10 + d - 1 - 719_468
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
        // the next week starts fresh, and what was only skipped through isn't kept
        s.hear(&c, 1000, false, day + 7);
        assert_eq!((s.weeks.len(), s.weeks[0].songs.len(), s.weeks[0].count, s.weeks[1].ms(), s.since), (2, 2, 2, 1000, day));
    }
}
