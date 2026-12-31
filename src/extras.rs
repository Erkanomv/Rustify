//! Wide artist pictures from open music pages, for artists who have none at Spotify, and the list of AI artists.
//! Asked for by the artist's public Spotify id; nothing about the account is sent.
use crate::model::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
pub struct Extras {
    at: i64,
    header: String,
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

/// The artist whose wide picture is missing on a page.
pub fn artist_of(p: &Page) -> Option<String> {
    let Page::Artist(a) = p else { return None };
    a.uri.strip_prefix("spotify:artist:").filter(|id| a.header.is_empty() && id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric())).map(str::to_owned)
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
        if let Page::Artist(a) = p
            && a.header.is_empty()
        {
            a.header = self.header.clone();
        }
    }
}

pub async fn fetch(http: &reqwest::Client, id: &str) -> Extras {
    // an artist nobody lists is remembered as well, so it isn't asked for every time
    let x = Extras { at: crate::app::unix_now(), header: header(http, id).await.unwrap_or_default() };
    let (name, copy) = (file(id), x.clone());
    let _ = tokio::task::spawn_blocking(move || save(&name, &copy)).await;
    x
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
    fn a_wide_picture_only_fills_a_gap() {
        let x = Extras { header: "https://x/y.jpg".into(), at: 0 };
        let page = |header: &str| Page::Artist(Artist { uri: "spotify:artist:4PbKVheWA7ToOxOrqqzjol".into(), header: header.into(), ..Default::default() });
        let (mut a, b) = (page(""), page("own"));
        assert!(artist_of(&a).is_some() && artist_of(&b).is_none() && x.old());
        x.apply(&mut a);
        assert!(matches!(a, Page::Artist(a) if a.header == "https://x/y.jpg"));
        assert_eq!(read_header(&serde_json::json!({"artists": null})), "");
    }
}
