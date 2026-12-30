//! What the app knows about music, and where copies are kept so everything opens instantly.
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Serialize, Deserialize, Default, Debug, PartialEq)]
pub struct Named {
    pub name: String,
    pub uri: String,
}

#[derive(Clone, Serialize, Deserialize, Default, Debug)]
pub struct Track {
    pub uri: String,
    pub title: String,
    pub artists: Vec<Named>,
    pub album: Named,
    pub ms: u32,
    pub explicit: bool,
    pub cover: String,
    #[serde(default)]
    pub added: i64,
}

impl Track {
    pub fn artist_line(&self) -> String {
        self.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, Default, Debug, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Playlist,
    Liked,
    Album,
    Artist,
}

/// A playlist, an album or the Liked Songs.
#[derive(Clone, Serialize, Deserialize, Default, Debug)]
pub struct List {
    pub uri: String,
    pub kind: Kind,
    pub label: String,
    pub title: String,
    pub desc: String,
    pub owner: Named,
    pub year: String,
    pub cover: String,
    pub tracks: Vec<Arc<Track>>,
    /// How many songs it has; more than `tracks` while the rest is still arriving.
    pub total: usize,
}

#[derive(Clone, Serialize, Deserialize, Default, Debug)]
pub struct Card {
    pub uri: String,
    pub title: String,
    pub sub: String,
    pub cover: String,
    pub round: bool,
}

#[derive(Clone, Serialize, Deserialize, Default, Debug)]
pub struct Shelf {
    pub title: String,
    pub cards: Vec<Card>,
}

#[derive(Clone, Serialize, Deserialize, Default, Debug)]
pub struct Artist {
    pub uri: String,
    pub name: String,
    pub cover: String,
    pub bio: String,
    pub top: Vec<Arc<Track>>,
    pub shelves: Vec<Shelf>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub enum Page {
    List(List),
    Artist(Artist),
}

#[derive(Clone, Serialize, Deserialize, Default, Debug)]
pub struct Found {
    pub tracks: Vec<Arc<Track>>,
    pub artists: Vec<Card>,
    pub albums: Vec<Card>,
    pub playlists: Vec<Card>,
}

#[derive(Clone, Serialize, Deserialize, Default, Debug)]
pub struct LibItem {
    pub uri: String,
    pub title: String,
    pub kind: Kind,
    pub owner: String,
    pub cover: String,
}

#[derive(Clone, Serialize, Deserialize, Default, Debug)]
pub struct Library {
    pub user: String,
    pub items: Vec<LibItem>,
    pub liked: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Settings {
    pub volume: f32,
    pub zoom: f32,
    pub shuffle: bool,
    pub repeat: u8,
    pub lib_open: bool,
    pub lib_w: f32,
    pub right: u8,
    pub right_w: f32,
    pub window: Option<[i32; 4]>,
    pub maximized: bool,
    pub recent: Vec<String>,
    pub searches: Vec<Card>,
    pub last: Vec<Arc<Track>>,
    pub last_at: usize,
    pub last_ms: u32,
    pub last_ctx: Named,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            volume: 0.6,
            zoom: 1.05, // the size Spotify itself draws at on this kind of screen
            shuffle: false,
            repeat: 0,
            lib_open: true,
            lib_w: 308.0,
            right: 1,
            right_w: 420.0,
            window: None,
            maximized: false,
            recent: vec![],
            searches: vec![],
            last: vec![],
            last_at: 0,
            last_ms: 0,
            last_ctx: Named::default(),
        }
    }
}

// ---------- copies on disk ----------

/// Everything Rustify stores sits next to the program, on the drive the user put it on.
pub fn dir() -> PathBuf {
    let base = std::env::var_os("RUSTIFY_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.join("data"))).unwrap_or_else(|| "data".into()));
    let _ = std::fs::create_dir_all(base.join("pages"));
    let _ = std::fs::create_dir_all(base.join("img"));
    base
}

pub fn load<T: DeserializeOwned>(name: &str) -> Option<T> {
    serde_json::from_slice(&std::fs::read(dir().join(name)).ok()?).ok()
}

/// Writes to a temporary file first, so a crash or power cut never leaves a half-written one.
pub fn save<T: Serialize>(name: &str, v: &T) {
    let path = dir().join(name);
    let tmp = path.with_extension("tmp");
    if let Ok(json) = serde_json::to_vec(v)
        && std::fs::write(&tmp, json).is_ok()
    {
        let _ = std::fs::rename(&tmp, &path);
    }
}

pub fn page_file(uri: &str) -> String {
    format!("pages/{}.json", uri.replace(|c: char| !c.is_ascii_alphanumeric(), "_"))
}

// ---------- wording ----------

pub fn clock(ms: u32) -> String {
    let s = ms / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

pub fn songs(n: usize) -> String {
    if n == 1 { "1 song".into() } else { format!("{n} songs") }
}

pub fn long_time(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 { format!("{} hr {} min", s / 3600, s / 60 % 60) } else { format!("{} min {} sec", s / 60, s % 60) }
}

/// "3 days ago" for recent dates, "Mar 4, 2024" for older ones, as Spotify writes them.
pub fn date_added(secs: i64, now: i64) -> String {
    let ago = now - secs;
    let unit = |n: i64, w: &str| if n == 1 { format!("1 {w} ago") } else { format!("{n} {w}s ago") };
    if secs <= 0 {
        String::new()
    } else if ago < 3600 {
        unit((ago / 60).max(1), "minute")
    } else if ago < 86_400 {
        unit(ago / 3600, "hour")
    } else if ago < 7 * 86_400 {
        unit(ago / 86_400, "day")
    } else if ago < 30 * 86_400 {
        unit(ago / (7 * 86_400), "week")
    } else {
        // days since 1970 to a calendar date (Howard Hinnant's algorithm)
        let z = secs.div_euclid(86_400) + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
        let y = yoe + era * 400 + (m <= 2) as i64;
        const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        format!("{} {d}, {y}", M[m as usize - 1])
    }
}

/// The picture id for the size it will be drawn at: Spotify keeps every cover in three sizes under related ids.
pub fn sized(id: &str, px: u32) -> String {
    for (big, mid, small) in [("ab67616d0000b273", "ab67616d00001e02", "ab67616d00004851"), ("ab6761610000e5eb", "ab67616100005174", "ab6761610000f178")] {
        if let Some(rest) = id.strip_prefix(big) {
            return format!("{}{rest}", if px <= 64 { small } else if px <= 320 { mid } else { big });
        }
    }
    id.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wording() {
        assert_eq!(clock(244_000), "4:04");
        assert_eq!(clock(3_723_000), "1:02:03");
        assert_eq!(long_time(15_960_000), "4 hr 26 min");
        assert_eq!(long_time(3_225_000), "53 min 45 sec");
        let now = 1_798_606_000;
        assert_eq!(date_added(now - 3 * 86_400, now), "3 days ago");
        assert_eq!(date_added(1_709_510_400, now), "Mar 4, 2024");
        assert_eq!(date_added(951_782_400, now), "Feb 29, 2000");
        assert_eq!(date_added(0, now), "");
    }

    #[test]
    fn picture_sizes() {
        assert_eq!(sized("ab67616d0000b273xyz", 60), "ab67616d00004851xyz");
        assert_eq!(sized("ab67616d0000b273xyz", 600), "ab67616d0000b273xyz");
        assert_eq!(sized("other", 60), "other");
    }
}
