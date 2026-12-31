//! What Spotify only gives its own apps, from open music pages instead: how often songs were played, and wide artist pictures.
//! Asked for by the artist's public Spotify id; nothing about the account is sent.
use crate::model::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
pub struct Extras {
    at: i64,
    header: String,
    /// By song id, and by title for songs that exist more than once.
    plays: HashMap<String, u64>,
}

/// An artist's or song's public Spotify id.
pub type Id = [u8; 22];

fn id_of(uri: &str) -> Option<Id> {
    uri.rsplit(':').next()?.as_bytes().try_into().ok().filter(|b: &Id| b.iter().all(u8::is_ascii_alphanumeric))
}

/// Artists known for AI-made music, sorted. From a list people keep together (github.com/CennoxX/spotify-ai-blocker, MIT).
/// Only the list is fetched, once a day; which artists somebody listens to stays here.
pub async fn ai_artists(http: &reqwest::Client) -> Vec<Id> {
    const LIST: &str = "https://raw.githubusercontent.com/CennoxX/spotify-ai-blocker/main/SpotifyAiArtists.csv";
    let path = dir().join("ai.csv");
    let new = path.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() < 86_400));
    if !new {
        let got = async { http.get(LIST).timeout(Duration::from_secs(30)).send().await?.error_for_status()?.text().await }.await;
        match got {
            // yesterday's list is better than a broken one
            Ok(s) if read_ids(&s).len() > 100 => drop(std::fs::write(&path, s)),
            Ok(_) => crate::backend::note("ai list: not a list"),
            Err(e) => crate::backend::note(&format!("ai list: {e}")),
        }
    }
    std::fs::read_to_string(&path).map_or(vec![], |s| read_ids(&s))
}

/// Lines of `name,id`, where a name may have commas of its own.
fn read_ids(s: &str) -> Vec<Id> {
    let mut v: Vec<Id> = s.lines().filter_map(|l| id_of(l.trim_end().rsplit(',').next()?)).collect();
    v.sort_unstable();
    v.dedup();
    v
}

pub fn is_ai(list: &[Id], uri: &str) -> bool {
    uri.starts_with("spotify:artist:") && id_of(uri).is_some_and(|i| list.binary_search(&i).is_ok())
}

/// The artist whose extras a page shows.
pub fn artist_of(p: &Page) -> Option<String> {
    let uri = match p {
        Page::Artist(a) => &a.uri,
        Page::List(l) if l.kind == Kind::Album => &l.owner.uri,
        _ => return None,
    };
    uri.strip_prefix("spotify:artist:").filter(|id| id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric())).map(str::to_owned)
}

fn file(id: &str) -> String {
    format!("pages/extras_{id}.json")
}

pub fn load_for(id: &str) -> Option<Extras> {
    load(&file(id))
}

impl Extras {
    pub fn old(&self) -> bool {
        crate::app::unix_now() - self.at > 3 * 86_400
    }

    pub fn apply(&self, p: &mut Page) {
        let tracks = match p {
            Page::Artist(a) => {
                if a.header.is_empty() {
                    a.header = self.header.clone();
                }
                &mut a.top
            }
            Page::List(l) => &mut l.tracks,
            Page::Shelves(..) => return,
        };
        for t in tracks {
            let id = t.uri.rsplit(':').next().unwrap_or_default();
            if let Some(n) = self.plays.get(id).or_else(|| self.plays.get(&title(&t.title))) {
                Arc::make_mut(t).plays = *n;
            }
        }
    }
}

fn title(s: &str) -> String {
    format!("~{}", crate::words::norm(s))
}

/// `bare` when Spotify has no wide picture itself.
pub async fn fetch(http: &reqwest::Client, id: &str, bare: bool) -> Extras {
    let (plays, header) = tokio::join!(plays(http, id), async { if bare { header(http, id).await } else { Ok(String::new()) } });
    // an artist nobody lists is remembered as well, so it isn't asked for every time
    let x = Extras { at: crate::app::unix_now(), header: header.unwrap_or_default(), plays: plays.unwrap_or_default() };
    let (name, copy) = (file(id), x.clone());
    let _ = tokio::task::spawn_blocking(move || save(&name, &copy)).await;
    x
}

async fn plays(http: &reqwest::Client, id: &str) -> Res<HashMap<String, u64>> {
    Ok(read_plays(&http.get(format!("https://kworb.net/spotify/artist/{id}_songs.html")).send().await?.error_for_status()?.text().await?))
}

/// Each row links a song and gives its total right after.
fn read_plays(html: &str) -> HashMap<String, u64> {
    let mut out = HashMap::new();
    for row in html.split("open.spotify.com/track/").skip(1) {
        let row = row.split("</tr>").next().unwrap_or_default();
        let id = row.split('"').next().unwrap_or_default();
        let name = row.split_once('>').and_then(|r| r.1.split_once("</a>")).map_or("", |r| r.0);
        let count = row.split_once("<td>").and_then(|r| r.1.split_once("</td>")).map_or("", |r| r.0).replace(',', "");
        if let Ok(n) = count.trim().parse::<u64>() {
            out.insert(id.to_owned(), n);
            let n = n.max(out.get(&title(name)).copied().unwrap_or(0));
            out.insert(title(name), n);
        }
    }
    out
}

/// MusicBrainz knows which artist a Spotify page belongs to, TheAudioDB has their pictures.
async fn header(http: &reqwest::Client, id: &str) -> Res<String> {
    static ONE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let mbid = {
        let _turn = ONE.acquire().await?;
        let r = http.get(format!("https://musicbrainz.org/ws/2/url?resource=https://open.spotify.com/artist/{id}&inc=artist-rels&fmt=json")).send().await;
        tokio::time::sleep(Duration::from_millis(1100)).await; // one question a second is what they allow
        let v: Value = serde_json::from_slice(&r?.error_for_status()?.bytes().await?)?;
        v["relations"][0]["artist"]["id"].as_str().ok_or("unknown artist")?.to_owned()
    };
    let v: Value = serde_json::from_slice(&http.get(format!("https://www.theaudiodb.com/api/v1/json/123/artist-mb.php?i={mbid}")).send().await?.error_for_status()?.bytes().await?)?;
    Ok(read_header(&v))
}

fn read_header(v: &Value) -> String {
    let a = &v["artists"][0];
    ["strArtistFanart", "strArtistWideThumb"].iter().filter_map(|k| a[k].as_str()).find(|u| u.starts_with("https://")).unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fetches the public list. Needs RUSTIFY_DATA in a folder of its own.
    #[test]
    #[ignore]
    fn the_real_ai_list() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let http = reqwest::Client::builder().user_agent("Rustify").build().unwrap();
        let l = rt.block_on(ai_artists(&http));
        println!("{} artists", l.len());
        assert!(l.len() > 5000);
        assert!(!is_ai(&l, "spotify:artist:5pKCCKE2ajJHZ9KAiaK11H"), "Rihanna isn't one");
    }

    #[test]
    fn ai_artists_are_found_by_id_only() {
        let l = read_ids("artist,id\r\nSome, One,4PbKVheWA7ToOxOrqqzjol\r\nTwo,32PcXsAFr3ArYaHSYr8qGh\nbroken,123\n");
        assert_eq!(l.len(), 2);
        assert!(is_ai(&l, "spotify:artist:4PbKVheWA7ToOxOrqqzjol") && is_ai(&l, "spotify:artist:32PcXsAFr3ArYaHSYr8qGh"));
        assert!(!is_ai(&l, "spotify:track:4PbKVheWA7ToOxOrqqzjol") && !is_ai(&l, "spotify:artist:Two") && !is_ai(&l, ""));
    }

    #[test]
    fn listen_counts_are_read_and_matched() {
        let html = r#"<tr><td class="text"><div><a href="https://open.spotify.com/track/aaa" target="_blank">First (Live)</a></div></td><td>3,314,009</td><td>12</td></tr>
            <tr><td><a href="https://open.spotify.com/track/bbb">Second</a></td><td>nothing</td></tr>"#;
        let x = Extras { plays: read_plays(html), header: "https://x/y.jpg".into(), at: 0 };
        let song = |uri: &str, title: &str| Arc::new(Track { uri: uri.into(), title: title.into(), ..Default::default() });
        let mut p = Page::Artist(Artist { top: vec![song("spotify:track:aaa", "?"), song("spotify:track:other", "First"), song("spotify:track:bbb", "Second")], ..Default::default() });
        x.apply(&mut p);
        let Page::Artist(a) = p else { unreachable!() };
        assert_eq!((a.top.iter().map(|t| t.plays).collect::<Vec<_>>(), a.header.as_str()), (vec![3_314_009, 3_314_009, 0], "https://x/y.jpg"));
        assert!(x.old() && read_plays("<html>").is_empty());
        assert_eq!(read_header(&serde_json::json!({"artists": null})), "");
    }
}
