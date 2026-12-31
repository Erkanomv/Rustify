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
    /// How often everyone together played it. Spotify says 0 below 1,000.
    #[serde(default, rename = "heard")]
    pub plays: Option<u64>,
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
    /// A folder of playlists.
    Folder,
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
    /// Belongs to this account, so songs can be added and removed.
    #[serde(default)]
    pub mine: bool,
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
    #[serde(default)]
    pub followers: u64,
    /// "Artist", or "Profile" for people.
    #[serde(default)]
    pub label: String,
    /// A wide picture for the top of the page.
    #[serde(default)]
    pub header: String,
    /// How many people listen in a month.
    #[serde(default)]
    pub listeners: u64,
    #[serde(default)]
    pub verified: bool,
    /// For people: whether the account follows them. Artists are found in the library.
    #[serde(default)]
    pub followed: Option<bool>,
}

/// Someone who worked on a song, with everything they did.
#[derive(Clone, Default, Debug)]
pub struct Credit {
    pub name: String,
    pub roles: String,
    /// Empty for people without an artist page.
    pub uri: String,
}

/// Someone the account follows, and what they listen to.
#[derive(Clone, Default, Debug)]
pub struct Friend {
    pub uri: String,
    pub name: String,
    pub pic: String,
    /// The song they share live, with its artist and where it plays from.
    pub song: Option<(Named, String, Named)>,
    pub at: i64,
    /// Without one: the artists their profile shows as recently played.
    pub recent: String,
}

/// What the Browse page offers.
pub const GENRES: [(&str, u32); 16] = [
    ("Pop", 0x30775a), ("Hip-Hop", 0x6f3077), ("Rock", 0x6b7730), ("Dance/Electronic", 0x305677), ("Indie", 0x773041), ("R&B", 0x307734), ("Latin", 0x493077), ("Metal", 0x775d30),
    ("Chill", 0x307772), ("Workout", 0x773068), ("Party", 0x537730), ("Focus", 0x303e77), ("Sleep", 0x773730), ("Jazz", 0x30774c), ("Classical", 0x603077), ("Gaming", 0x777530),
];

/// One coloured tile of the Browse page.
#[derive(Clone, Serialize, Deserialize, Default, Debug)]
pub struct Tile {
    pub title: String,
    pub color: u32,
    pub cover: String,
    /// The genre's page; without one the tile searches for its name.
    #[serde(default)]
    pub uri: String,
}

/// A sung line. `words` holds when each word starts and ends, and where it stands in the text (in UTF-16 units).
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Line {
    pub ms: u32,
    pub end: u32,
    pub text: String,
    pub words: Vec<(u32, u32, u32, u32)>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub enum Page {
    List(List),
    Artist(Artist),
    /// A genre or the new releases: a name and rows of cards.
    Shelves(Named, Vec<Shelf>),
}

/// The address of the page with new releases.
pub const NEW: &str = "rustify:new";

#[derive(Clone, Serialize, Deserialize, Default, Debug)]
pub struct Found {
    pub tracks: Vec<Arc<Track>>,
    pub artists: Vec<Card>,
    pub albums: Vec<Card>,
    pub playlists: Vec<Card>,
    pub people: Vec<Card>,
}

#[derive(Clone, Serialize, Deserialize, Default, Debug)]
pub struct LibItem {
    pub uri: String,
    pub title: String,
    pub kind: Kind,
    pub owner: String,
    pub cover: String,
    #[serde(default)]
    pub added: i64,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub mine: bool,
    /// Shown on the account's profile.
    #[serde(default)]
    pub public: bool,
    /// The folder it's in.
    #[serde(default)]
    pub within: String,
    /// How many folders deep it's shown.
    #[serde(skip)]
    pub depth: u8,
}

/// What can be done with folders of playlists. A folder's address is `folder:` and its id.
#[derive(Clone, Debug)]
pub enum FolderEdit {
    /// With its name and maybe a first playlist.
    New(String, String, Option<String>),
    /// Puts a playlist into a folder, or out of all of them if none is given.
    Put(String, String),
    Rename(String, String),
    /// Takes the folder away. What was in it stays.
    Drop(String),
}

/// Puts what is in an open folder behind it and leaves out what is in a closed one. Pinned ones stay on top.
pub fn nested(mut v: Vec<LibItem>, open: &[String]) -> Vec<LibItem> {
    fn put(from: &str, depth: u8, v: &[LibItem], open: &[String], out: &mut Vec<LibItem>) {
        for i in v.iter().filter(|i| i.within == from) {
            out.push(LibItem { depth, ..i.clone() });
            if i.kind == Kind::Folder && depth < 8 && open.contains(&i.uri) {
                put(&i.uri, depth + 1, v, open, out);
            }
        }
    }
    let folders: std::collections::HashSet<String> = v.iter().filter(|i| i.kind == Kind::Folder).map(|i| i.uri.clone()).collect();
    for i in v.iter_mut().filter(|i| i.pinned || !folders.contains(&i.within)) {
        i.within.clear();
    }
    let mut out = vec![];
    put("", 0, &v, open, &mut out);
    out
}

#[derive(Clone, Serialize, Deserialize, Default, Debug)]
pub struct Library {
    pub user: String,
    /// The account's own address and picture.
    #[serde(default)]
    pub me: String,
    #[serde(default)]
    pub face: String,
    #[serde(default)]
    pub liked_pinned: bool,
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
    /// What was queued by hand.
    pub queue: Vec<Arc<Track>>,
    /// 0 recents, 1 recently added, 2 by name, 3 by creator, 4 as arranged by hand.
    pub lib_sort: u8,
    /// The library as arranged by hand.
    pub order: Vec<String>,
    /// Pinned or unpinned here; Spotify's own pins count for everything else.
    pub pins: std::collections::HashMap<String, bool>,
    /// 0 list, 1 compact, 2 grid.
    pub lib_view: u8,
    /// The folders that are unfolded.
    pub open: Vec<String>,
    /// 0 off, 1 quiet, 2 normal, 3 loud.
    pub leveling: u8,
    /// Seconds in which songs blend, 0 for none.
    pub crossfade: u8,
    pub autoplay: bool,
    pub eq_on: bool,
    /// Decibels for each band of the equalizer.
    pub eq: [f32; 6],
    pub local_on: bool,
    pub folders: Vec<String>,
    pub startup: bool,
    pub lyrics_size: f32,
    /// Fonts of this PC for everything and for the lyrics; empty is Rustify's own.
    pub font: String,
    pub lyrics_font: String,
    /// 0 regular, 1 bold, 2 extra bold.
    pub lyrics_weight: u8,
    /// The volume goes up to 200 %.
    pub loud: bool,
    /// See `player::QUALITY`.
    pub quality: u8,
    /// The cover shows behind the lyrics, and how blurred: 0 not at all, 1 the most.
    pub lyrics_blur: bool,
    pub blur: f32,
    /// Songs and artists known to be AI-made are blurred.
    #[serde(rename = "ai_blur")] // under its old name it was saved while it was still off for everyone
    pub slop: bool,
    /// Playlists have a column with play counts.
    pub counts: bool,
    /// Spotify's short loops instead of the cover behind the lyrics, for songs that have one.
    pub loops: bool,
    /// The new look's faint shapes turn slowly.
    pub shapes: bool,
    /// Megabytes of covers kept on the disk.
    pub cache_mb: u32,
    pub mono: bool,
    /// Songs marked as explicit may play.
    pub explicit: bool,
    /// Closing the window keeps the music going, next to the clock.
    pub tray: bool,
    /// No gliding and fading.
    pub still: bool,
    /// The look close to Spotify's instead of the new one.
    pub classic: bool,
    /// What moves with the music on the stage: 0 nothing, 1 bars, 2 a wave, 3 rays around the cover, 4 a cloud around it.
    pub pulse: u8,
    /// Beside the cover on the stage: 0 nothing, 1 the lyrics, 2 the queue.
    pub stage: u8,
    /// New versions install themselves.
    pub auto_update: bool,
    /// The version whose banner was closed.
    pub skip: String,
    /// How the songs of single playlists are sorted, see `sorted`.
    pub sorts: std::collections::HashMap<String, Sort>,
    /// Where the mini player was last.
    pub mini: Option<[i32; 4]>,
    /// An update interrupted the music: the new version goes on with it.
    pub go_on: bool,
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
            go_on: false,
            maximized: false,
            recent: vec![],
            searches: vec![],
            last: vec![],
            last_at: 0,
            last_ms: 0,
            last_ctx: Named::default(),
            queue: vec![],
            lib_sort: 0,
            order: vec![],
            pins: Default::default(),
            lib_view: 0,
            open: vec![],
            leveling: 2,
            crossfade: 0,
            autoplay: true,
            eq_on: false,
            eq: [0.0; 6],
            local_on: false,
            folders: vec![],
            startup: false,
            lyrics_size: 36.0,
            font: String::new(),
            lyrics_font: String::new(),
            lyrics_weight: 1,
            loud: false,
            quality: 1,
            lyrics_blur: true,
            blur: 0.5,
            slop: true,
            counts: true,
            loops: true,
            shapes: true,
            cache_mb: 400,
            mono: false,
            explicit: true,
            tray: false,
            still: false,
            classic: true,
            pulse: 4,
            stage: 1,
            auto_update: false,
            skip: String::new(),
            sorts: Default::default(),
            mini: None,
        }
    }
}

impl Settings {
    /// What the sound goes through. Mono needs the same detour as the equalizer.
    pub fn tune(&self) -> crate::player::Tune {
        crate::player::Tune { leveling: self.leveling, fade: self.crossfade, quality: self.quality }
    }

    /// How far the volume goes: twice as far for those who asked for it.
    pub fn loudest(&self) -> f32 {
        if self.loud { 2.0 } else { 1.0 }
    }

    pub fn eq(&self) -> crate::sound::Eq {
        // more than Spotify's own loudest only works on the way through Rustify, like the equalizer
        (self.eq_on || self.mono || self.loud, if self.eq_on { self.eq } else { [0.0; 6] }, self.mono)
    }

    pub fn allows(&self, t: &Track) -> bool {
        self.explicit || !t.explicit
    }
}

/// What Spotify says about the account itself.
#[derive(Clone, Default, Debug)]
pub struct Account {
    pub user: String,
    pub plan: String,
    pub family: bool,
    pub country: String,
    pub language: String,
    pub mail_ok: Option<bool>,
    pub explicit_ok: bool,
    pub followers: u64,
    pub following: u64,
}

/// 0 as the playlist is, 1 title, 2 artist, 3 album, 4 date added, 5 length; and whether it's turned around.
pub type Sort = (u8, bool);

pub fn sorted(t: &[Arc<Track>], (by, back): Sort) -> Vec<Arc<Track>> {
    let mut v = t.to_vec();
    match by {
        1 => v.sort_by_cached_key(|t| t.title.to_lowercase()),
        2 => v.sort_by_cached_key(|t| t.artist_line().to_lowercase()),
        3 => v.sort_by_cached_key(|t| t.album.name.to_lowercase()),
        4 => v.sort_by_key(|t| -t.added),
        5 => v.sort_by_key(|t| t.ms),
        6 => v.sort_by_key(|t| std::cmp::Reverse(t.plays)),
        _ => {}
    }
    if back {
        v.reverse();
    }
    v
}

/// What a click on a column's name changes the order to. The title's column goes on to the artists before it's back to normal.
pub fn next_sort(now: Sort, column: u8) -> Sort {
    match now {
        (c, false) if c == column || (c, column) == (2, 1) => (c, true),
        (1, true) if column == 1 => (2, false),
        (c, true) if c == column || (c, column) == (2, 1) => (0, false),
        _ => (column, false),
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

/// The list with one entry moved to stand before `next`, or behind `prev` when there's nothing after it.
pub fn moved(mut order: Vec<String>, uri: &str, next: Option<&str>, prev: Option<&str>) -> Vec<String> {
    order.retain(|u| u != uri);
    let find = |u: Option<&str>| u.and_then(|u| order.iter().position(|x| x == u));
    let at = find(next).or(find(prev).map(|i| i + 1)).unwrap_or(order.len());
    order.insert(at, uri.into());
    order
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
    fn songs_are_sorted_and_columns_take_turns() {
        let t = |title: &str, by: &str, added, ms| Arc::new(Track { title: title.into(), artists: vec![Named { name: by.into(), uri: String::new() }], added, ms, ..Default::default() });
        let v = [t("b", "Y", 1, 30), t("A", "z", 3, 10), t("c", "x", 2, 20)];
        let names = |s: Sort| sorted(&v, s).iter().map(|t| t.title.clone()).collect::<String>();
        assert_eq!(((0..6).map(|n| names((n, false))).collect::<Vec<_>>().join(" "), names((1, true))), ("bAc Abc cbA bAc Acb Acb".into(), "cbA".into()));
        let (mut s, mut seen) = ((0, false), vec![]);
        for _ in 0..5 {
            s = next_sort(s, 1);
            seen.push(s);
        }
        assert_eq!(seen, [(1, false), (1, true), (2, false), (2, true), (0, false)]);
        assert_eq!((next_sort((5, true), 5), next_sort((1, true), 3)), ((0, false), (3, false)));
    }

    #[test]
    fn folders_hold_their_playlists() {
        let i = |uri: &str, kind, within: &str, pinned| LibItem { uri: uri.into(), kind, within: within.into(), pinned, ..Default::default() };
        let v = vec![i("pin", Kind::Playlist, "f", true), i("a", Kind::Playlist, "f", false), i("f", Kind::Folder, "", false), i("g", Kind::Folder, "f", false), i("b", Kind::Playlist, "g", false), i("lost", Kind::Playlist, "x", false)];
        let see = |open: &[&str]| nested(v.clone(), &open.iter().map(|s| s.to_string()).collect::<Vec<_>>()).iter().map(|i| format!("{}{}", i.uri, i.depth)).collect::<Vec<_>>().join(" ");
        assert_eq!(see(&[]), "pin0 f0 lost0");
        assert_eq!(see(&["f"]), "pin0 f0 a1 g1 lost0");
        assert_eq!(see(&["f", "g"]), "pin0 f0 a1 g1 b2 lost0");
    }

    #[test]
    fn entries_move() {
        let go = |u: &str, n: Option<&str>, p: Option<&str>| moved(["a", "b", "c", "d"].map(String::from).to_vec(), u, n, p).concat();
        assert_eq!(go("a", Some("c"), Some("b")), "bacd");
        assert_eq!(go("d", Some("a"), None), "dabc");
        assert_eq!(go("a", None, Some("d")), "bcda");
        assert_eq!(go("new", Some("b"), Some("a")), "anewbcd");
    }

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
