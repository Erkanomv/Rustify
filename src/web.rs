//! The newer half of Spotify's services: Home, search, Browse, profiles, and everything that changes the library.
use super::*;
use librespot_protocol::playlist4_external as pl;
use protobuf::MessageField;

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

/// The kinds of things Rustify can open.
fn opens(uri: &str) -> bool {
    [":playlist:", ":album:", ":artist:"].iter().any(|k| uri.contains(k))
}

/// Home arrives as one long run of headings and cards.
fn home(v: &Value) -> Vec<Shelf> {
    let mut out: Vec<Shelf> = vec![];
    for b in list(&v["body"]) {
        let title = text(&b["text"]["title"]);
        if b["component"]["id"] == "glue:sectionHeader" {
            out.push(Shelf { title, cards: vec![] });
        } else if let Some(s) = out.last_mut() {
            let uri = b["metadata"]["uri"].as_str().or(b["target"]["uri"].as_str()).unwrap_or_default().to_owned();
            if opens(&uri) {
                s.cards.push(Card { round: uri.contains(":artist:"), uri, title, sub: plain(b["text"]["subtitle"].as_str().unwrap_or_default()), cover: short(b["images"]["main"]["uri"].as_str().unwrap_or_default()) });
            }
        }
    }
    out.retain(|s| !s.cards.is_empty());
    out
}

/// The newer services answer with things of many kinds in the same wrapping. None for what Rustify can't open.
fn thing(v: &Value) -> Option<Card> {
    let d = &v["data"];
    let uri = d["uri"].as_str()?.to_owned();
    if !opens(&uri) && !uri.starts_with("spotify:user:") {
        return None;
    }
    let pic = [&d["coverArt"], &d["images"]["items"][0], &d["visuals"]["avatarImage"], &d["avatar"]].into_iter().find_map(|p| {
        // the biggest that isn't bigger than needed; playlists don't say how big theirs is
        let all = || list(&p["sources"]);
        all().filter(|s| s["width"].as_u64().is_some_and(|w| w <= 320)).max_by_key(|s| s["width"].as_u64()).or(all().next())?["url"].as_str()
    });
    let names = list(&d["artists"]["items"]).map(|a| text(&a["profile"]["name"])).collect::<Vec<_>>().join(", ");
    let (round, sub) = match uri.split(':').nth(1)? {
        "artist" => (true, "Artist".into()),
        "user" => (true, "Profile".into()),
        "album" => (false, d["date"]["year"].as_u64().map_or(names.clone(), |y| format!("{y} • {names}"))),
        _ => (false, Some(text(&d["ownerV2"]["data"]["name"])).filter(|n| !n.is_empty()).map(|n| format!("By {n}")).unwrap_or_default()),
    };
    let title = [&d["name"], &d["profile"]["name"], &d["displayName"]].into_iter().find_map(|n| n.as_str())?.to_owned();
    Some(Card { uri, title, sub, cover: short(pic.unwrap_or_default()), round })
}

fn genre(v: &Value) -> Vec<Shelf> {
    let shelf = |s: &Value| Shelf { title: text(&s["data"]["title"]["transformedLabel"]), cards: list(&s["sectionItems"]["items"]).filter_map(|i| thing(&i["content"])).collect() };
    list(&v["browse"]["sections"]["items"]).map(shelf).filter(|s| !s.cards.is_empty()).collect()
}

/// New releases of followed artists, by how long they've been out. `now` in seconds.
fn releases(v: &Value, now: i64) -> Vec<Shelf> {
    let mut out: Vec<Shelf> = ["This week", "This month", "Earlier"].map(|t| Shelf { title: t.into(), cards: vec![] }).into();
    for i in list(&v["whatsNewFeedItems"]["items"]) {
        let day = i["content"]["data"]["date"]["isoString"].as_str().and_then(|d| Some(crate::stats::days(d.get(..4)?.parse().ok()?, d.get(5..7)?.parse().ok()?, d.get(8..10)?.parse().ok()?)));
        if let Some(c) = thing(&i["content"]) {
            let age = now / 86_400 - day.unwrap_or(0) as i64;
            out[if age < 7 { 0 } else if age < 31 { 1 } else { 2 }].cards.push(c);
        }
    }
    out.retain(|s| !s.cards.is_empty());
    out
}

/// The full results, with the songs that are on the screen already left where they are.
fn fill_in(quick: Found, mut all: Found) -> Found {
    let more = std::mem::replace(&mut all.tracks, quick.tracks);
    let new: Vec<_> = more.into_iter().filter(|t| !all.tracks.iter().any(|x| x.uri == t.uri)).collect();
    all.tracks.extend(new);
    all
}

fn item(uri: &str) -> pl::Item {
    let attributes = pl::ItemAttributes { timestamp: Some(crate::app::unix_now() * 1000), ..Default::default() };
    pl::Item { uri: Some(uri.into()), attributes: MessageField::some(attributes), ..Default::default() }
}

fn add(uris: &[String], first: bool) -> pl::Op {
    let a = pl::Add { items: uris.iter().map(|u| item(u)).collect(), add_first: first.then_some(true), add_last: (!first).then_some(true), ..Default::default() };
    pl::Op { kind: Some(EnumOrUnknown::new(pl::op::Kind::ADD)), add: MessageField::some(a), ..Default::default() }
}

fn rem(at: usize, uri: &str) -> pl::Op {
    let bare = pl::Item { uri: Some(uri.into()), ..Default::default() };
    let r = pl::Rem { from_index: Some(at as i32), length: Some(1), items: vec![bare], ..Default::default() };
    pl::Op { kind: Some(EnumOrUnknown::new(pl::op::Kind::REM)), rem: MessageField::some(r), ..Default::default() }
}

fn mov(from: usize, to: usize) -> pl::Op {
    let m = pl::Mov { from_index: Some(from as i32), length: Some(1), to_index: Some(to as i32), ..Default::default() };
    pl::Op { kind: Some(EnumOrUnknown::new(pl::op::Kind::MOV)), mov: MessageField::some(m), ..Default::default() }
}

/// The account's list of playlists marks where a folder begins, with its name, and where it ends.
fn folder_start(uri: &str) -> Option<(String, String)> {
    let (id, name) = uri.strip_prefix("spotify:start-group:")?.split_once(':')?;
    let (mut raw, mut b) = (vec![], name.bytes());
    while let Some(c) = b.next() {
        let hex = |c: Option<u8>| c.and_then(|c| (c as char).to_digit(16)).unwrap_or(0) as u8;
        raw.push(match c {
            b'+' => b' ',
            b'%' => hex(b.next()) * 16 + hex(b.next()),
            c => c,
        });
    }
    Some((format!("folder:{id}"), String::from_utf8_lossy(&raw).into_owned()))
}

fn folder_uri(id: &str, name: &str) -> String {
    let name: String = name.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else if b == b' ' { "+".into() } else { format!("%{b:02X}") }).collect();
    format!("spotify:start-group:{id}:{name}")
}

/// The folders in the list as (address, name, the folder it's in, place), and the folder of every playlist that has one.
pub(super) fn folders<'a>(uris: &[&'a str]) -> (Vec<(String, String, String, usize)>, HashMap<&'a str, String>) {
    let (mut all, mut of, mut path) = (vec![], HashMap::new(), Vec::<String>::new());
    for (i, u) in uris.iter().enumerate() {
        let here = path.last().cloned().unwrap_or_default();
        if let Some((id, name)) = folder_start(u) {
            path.push(id.clone());
            all.push((id, name, here, i));
        } else if u.starts_with("spotify:end-group:") {
            path.pop();
        } else if !here.is_empty() {
            of.insert(*u, here);
        }
    }
    (all, of)
}

/// The steps that make a change to the folders.
fn arrange(uris: &[&str], e: &FolderEdit) -> Option<Vec<pl::Op>> {
    let raw = |f: &str| f.trim_start_matches("folder:").to_owned();
    let start = |f: &str| uris.iter().position(|u| u.starts_with(&format!("spotify:start-group:{}:", raw(f))));
    let at = |uri: &str| uris.iter().position(|u| *u == uri);
    Some(match e {
        FolderEdit::New(f, name, first) => {
            let mut ops = vec![add(&[folder_uri(&raw(f), name), format!("spotify:end-group:{}", raw(f))], true)];
            if let Some(i) = first.as_ref().and_then(|u| at(u)) {
                ops.push(mov(i + 2, 1));
            }
            ops
        }
        FolderEdit::Put(uri, f) => {
            let from = at(uri)?;
            let to = if f.is_empty() {
                // in front of the outermost folder it's in
                let (mut depth, mut outer) = (0, None);
                for (i, u) in uris[..from].iter().enumerate() {
                    if u.starts_with("spotify:start-group:") {
                        if depth == 0 {
                            outer = Some(i);
                        }
                        depth += 1;
                    } else if u.starts_with("spotify:end-group:") {
                        depth -= 1;
                    }
                }
                outer.filter(|_| depth > 0)?
            } else {
                start(f)? + 1
            };
            if from == to { vec![] } else { vec![mov(from, to)] }
        }
        FolderEdit::Rename(f, name) => {
            let i = start(f)?;
            let mut new = add(&[folder_uri(&raw(f), name)], false);
            if let Some(a) = new.add.as_mut() {
                (a.add_last, a.from_index) = (None, Some(i as i32));
            }
            vec![rem(i, uris[i]), new]
        }
        FolderEdit::Drop(f) => {
            let (i, end) = (start(f)?, at(&format!("spotify:end-group:{}", raw(f)))?);
            vec![rem(end, uris[end]), rem(i, uris[i])]
        }
    })
}

/// The part of a Jam link that names the Jam.
fn jam_token(s: &str) -> Option<&str> {
    let t = s.split_once("socialsession/").or(s.split_once("socialsession:"))?.1;
    let t = &t[..t.find(|c: char| !c.is_ascii_alphanumeric() && !"-_".contains(c)).unwrap_or(t.len())];
    (!t.is_empty()).then_some(t)
}

/// Where these songs are, the last one first, so taking one out doesn't move the others. A song listed twice is two places.
fn places(all: &[&str], songs: &[(String, usize)]) -> Vec<usize> {
    let mut at: Vec<usize> = songs.iter().filter_map(|(s, n)| all.iter().enumerate().filter(|(_, u)| *u == s).nth(*n)).map(|(i, _)| i).collect();
    at.sort_unstable_by(|a, b| b.cmp(a));
    at
}

fn describe(name: &str, desc: &str) -> pl::ListAttributes {
    pl::ListAttributes { name: Some(name.into()), description: Some(desc.into()), ..Default::default() }
}

/// Asking whom one follows, following and unfollowing are one document with three parts.
const PEOPLE: &str = "c00e0cb6c7766e7230fc256cf4fe07aec63b53d1160a323940fce7b664e95596";

impl Back {
    async fn get(&self, path: &str) -> Res<Value> {
        let s = self.session()?;
        Ok(serde_json::from_slice(&s.spclient().request_as_json(&http::Method::GET, path, None, None).await?)?)
    }

    /// One of the questions the newer services know by the fingerprint of its text.
    pub(super) async fn ask(&self, name: &str, print: &str, about: Value) -> Res<Value> {
        let s = self.session()?;
        let body = serde_json::to_vec(&serde_json::json!({"variables": about, "operationName": name, "extensions": {"persistedQuery": {"version": 1, "sha256Hash": print}}}))?;
        let mut v = self.post(&s, "https://api-partner.spotify.com/pathfinder/v2/query", body).await?;
        match v["data"].take() {
            Value::Null => Err(format!("{name}: {}", v["errors"][0]["message"].as_str().unwrap_or("no answer")).into()),
            d => Ok(d),
        }
    }

    async fn post(&self, s: &Session, url: &str, body: Vec<u8>) -> Res<Value> {
        let token = s.login5().auth_token().await?;
        let q = http::Request::post(url)
            .header(http::header::CONTENT_TYPE, "application/json")
            .header(http::header::ACCEPT, "application/json")
            .header(http::header::CONTENT_LENGTH, body.len())
            .header(http::header::AUTHORIZATION, format!("{} {}", token.token_type, token.access_token))
            .header("client-token", s.spclient().client_token().await?);
        Ok(serde_json::from_slice(&s.http_client().request_body(q.body(body.into())?).await?)?)
    }

    /// Songs that would fit into a playlist, leaving out the ones in `skip`.
    pub(super) async fn suggest(&self, uri: &str, skip: &[String]) -> Res<Vec<Arc<Track>>> {
        let s = self.session()?;
        let skip: Vec<&str> = skip.iter().rev().take(300).filter_map(|u| u.strip_prefix("spotify:track:")).collect();
        let body = serde_json::to_vec(&serde_json::json!({"playlistURI": uri, "trackSkipIDs": skip, "numResults": 20}))?;
        let v = self.post(&s, &(s.spclient().base_url().await? + "/playlistextender/extendp/"), body).await?;
        let uris: Vec<String> = list(&v["recommendedTracks"]).filter_map(|t| Some(format!("spotify:track:{}", t["id"].as_str()?))).collect();
        self.tracks(&uris).await
    }

    /// A genre's page, or what's new from the artists one follows.
    pub(super) async fn shelves(&self, uri: &str) -> Res<Page> {
        if uri == NEW {
            let v = self.ask("queryWhatsNewFeed", "d889c8c936ab192af8ced595427f5ba2acdf63478fdc0a181c8d477f8322630e", serde_json::json!({"offset": 0, "limit": 50, "onlyUnPlayedItems": false, "includedContentTypes": [], "includeEpisodeContentRatingsV2": false})).await?;
            return Ok(Page::Shelves(Named { name: "New releases".into(), uri: uri.into() }, releases(&v, crate::app::unix_now())));
        }
        let v = self.ask("browsePage", "6725ed9af4252225fb94a93debf333e019889f1e2ee732642a3285d0f342ed2d", serde_json::json!({"uri": uri, "pagePagination": {"offset": 0, "limit": 20}, "sectionPagination": {"offset": 0, "limit": 20}, "browseEndUserIntegration": "INTEGRATION_WEB_PLAYER", "includeEpisodeContentRatingsV2": false})).await?;
        let name = text(&v["browse"]["header"]["title"]["transformedLabel"]);
        if name.is_empty() {
            return Err("there's no such page".into());
        }
        Ok(Page::Shelves(Named { name, uri: uri.into() }, genre(&v)))
    }

    pub(super) async fn home(&self) -> Res<Vec<Shelf>> {
        let h = home(&self.get("/homeview/v1/home?platform=desktop").await?);
        block_in_place(|| save("home.json", &h));
        Ok(h)
    }

    /// Songs through Spotify's search; artists and albums follow from them, playlists from the library and Home.
    /// Two searches at once: a quick one that only knows songs is shown right away, then the full one fills in around them.
    pub(super) async fn find(&self, q: &str) -> Res<()> {
        let quick = async {
            let f = self.find_songs(q).await;
            if let Ok(f) = &f
                && !f.tracks.is_empty()
            {
                self.say(Ev::Found(q.into(), f.clone()));
            }
            f
        };
        let mut f = match tokio::join!(quick, self.find_all(q)) {
            (Ok(q), Ok(f)) => fill_in(q, f),
            (_, Ok(f)) => f,
            (Ok(f), Err(e)) => {
                note(&format!("search: {e}"));
                f
            }
            (Err(_), Err(e)) => return Err(e),
        };
        self.with_counts(&mut f.tracks).await;
        self.say(Ev::Found(q.into(), f));
        Ok(())
    }

    async fn find_all(&self, q: &str) -> Res<Found> {
        let about = serde_json::json!({"searchTerm": q, "offset": 0, "limit": 20, "numberOfTopResults": 5, "includeAudiobooks": false, "includeArtistHasConcertsField": false, "includePreReleases": false, "includeAuthors": false, "sectionFilters": ["GENERIC"], "isPrefix": null});
        let v = self.ask("searchDesktop", "dd4baf2c2759133c5422531bda654eadd8363589991778e0496abb8b9d9a40bc", about).await?;
        let v = &v["searchV2"];
        let uris: Vec<String> = list(&v["tracksV2"]["items"]).filter_map(|t| t["item"]["data"]["uri"].as_str().map(str::to_owned)).collect();
        let cards = |k: &str| list(&v[k]["items"]).filter_map(thing).collect::<Vec<_>>();
        Ok(Found { tracks: self.tracks(&uris).await?, artists: cards("artists"), albums: cards("albumsV2"), playlists: cards("playlists"), people: cards("users") })
    }

    /// The quick search, which only knows songs.
    async fn find_songs(&self, q: &str) -> Res<Found> {
        let s = self.session()?;
        let enc: String = q.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else if b == b' ' { "+".into() } else { format!("%{b:02X}") }).collect();
        let c = s.spclient().get_context(&format!("spotify:search:{enc}")).await?;
        let uris: Vec<String> = c.pages.iter().flat_map(|p| &p.tracks).map(|t| t.uri().to_owned()).collect();
        let tracks = self.tracks(&uris).await?;
        let mut artists: Vec<(Named, usize)> = vec![];
        let mut albums: Vec<Card> = vec![];
        for t in &tracks {
            for a in &t.artists {
                match artists.iter_mut().find(|x| x.0.uri == a.uri) {
                    Some(x) => x.1 += 1,
                    None => artists.push((a.clone(), 1)),
                }
            }
            if !albums.iter().any(|c| c.uri == t.album.uri) {
                albums.push(Card { uri: t.album.uri.clone(), title: t.album.name.clone(), sub: t.artists.first().map(|a| a.name.clone()).unwrap_or_default(), cover: t.cover.clone(), round: false });
            }
        }
        artists.sort_by_key(|(a, n)| std::cmp::Reverse((a.name.to_lowercase() == q, a.name.to_lowercase().starts_with(q), *n)));
        artists.truncate(12);
        if !tracks.is_empty() {
            // the songs don't wait for the artists' pictures
            let named = artists.iter().map(|(a, _)| Card { uri: a.uri.clone(), title: a.name.clone(), sub: String::new(), cover: String::new(), round: true }).collect();
            self.say(Ev::Found(q.into(), Found { tracks: tracks.clone(), artists: named, albums: albums.clone(), playlists: vec![], people: vec![] }));
        }
        let ids: Vec<String> = artists.into_iter().map(|a| a.0.uri).collect();
        let faces = self.batch::<meta::Artist>(ExtensionKind::ARTIST_V4, &ids).await.unwrap_or_default();
        let lib: Library = block_in_place(|| load("library.json")).unwrap_or_default();
        let shown: Vec<Shelf> = block_in_place(|| load("home.json")).unwrap_or_default();
        let mut playlists: Vec<Card> = lib.items.into_iter().filter(|i| i.kind == Kind::Playlist).map(|i| Card { uri: i.uri, title: i.title, sub: i.owner, cover: i.cover, round: false }).collect();
        playlists.extend(shown.into_iter().flat_map(|s| s.cards).filter(|c| c.uri.contains(":playlist:")));
        playlists.retain(|c| c.title.to_lowercase().contains(q));
        let mut seen = std::collections::HashSet::new();
        playlists.retain(|c| seen.insert(c.uri.clone()));
        Ok(Found {
            tracks,
            artists: ids.iter().filter_map(|u| faces.get(u).map(|a| artist_card(u.clone(), a))).collect(),
            albums,
            playlists,
            people: vec![],
        })
    }

    /// The Browse tiles. Looked up again once a week.
    pub(super) async fn browse(&self) -> Res<Vec<Tile>> {
        let file = dir().join("browse.json");
        let fresh = std::fs::metadata(&file).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() < 7 * 86_400));
        if fresh && let Some(t) = block_in_place(|| load::<Vec<Tile>>("browse.json")).filter(|t| t.iter().any(|t| !t.uri.is_empty())) {
            return Ok(t);
        }
        match self.ask("browseAll", "dbd8b55e09a58afc52eab438bc228ba28fd72ac2f2148c6c26354980e4579001", serde_json::json!({"pagePagination": {"offset": 0, "limit": 10}, "sectionPagination": {"offset": 0, "limit": 99}, "browseEndUserIntegration": "INTEGRATION_WEB_PLAYER"})).await {
            Ok(v) => {
                let all = list(&v["browseStart"]["sections"]["items"]).flat_map(|s| list(&s["sectionItems"]["items"]));
                let out: Vec<Tile> = all.filter_map(|i| {
                    let c = &i["content"]["data"]["data"]["cardRepresentation"];
                    let title = c["title"]["transformedLabel"].as_str()?.to_owned();
                    // nothing on these can be opened here
                    let uri = i["uri"].as_str().filter(|u| u.starts_with("spotify:page:") && !["Podcasts", "Audiobooks", "Live Events"].contains(&title.as_str()))?;
                    Some((title, uri.to_owned(), short(c["artwork"]["sources"][0]["url"].as_str().unwrap_or_default())))
                }).enumerate().map(|(i, (title, uri, cover))| Tile { title, uri, cover, color: GENRES[i % GENRES.len()].1 }).collect();
                if !out.is_empty() {
                    block_in_place(|| save("browse.json", &out));
                    return Ok(out);
                }
            }
            Err(e) => note(&format!("browse: {e}")),
        }
        let mut out: Vec<Tile> = vec![];
        for (name, color) in GENRES {
            // one after the other: nobody is waiting for these
            let found = self.find_songs(&name.to_lowercase()).await?;
            let cover = found.tracks.iter().map(|t| &t.cover).find(|c| !c.is_empty() && !out.iter().any(|t| t.cover == **c)).cloned().unwrap_or_default();
            out.push(Tile { title: name.into(), color, cover, uri: String::new() });
        }
        block_in_place(|| save("browse.json", &out));
        Ok(out)
    }

    /// Someone's profile: their picture and public playlists.
    pub(super) async fn profile(&self, uri: &str) -> Res<Page> {
        let id = uri.rsplit(':').next().unwrap_or_default();
        let s = self.session()?;
        let (v, follows) = tokio::join!(async { s.spclient().get_user_profile(id, Some(50), Some(20)).await }, self.ask("isFollowingUsers", PEOPLE, serde_json::json!({"uris": [uri]})));
        let v: Value = serde_json::from_slice(&v?)?;
        let followed = follows.ok().and_then(|f| f["users"][0]["following"].as_bool()).filter(|_| id != s.username());
        let of = |k: &str, round: bool| {
            list(&v[k]).map(|p| Card { uri: text(&p["uri"]), title: text(&p["name"]), sub: if round { "Artist".into() } else { format!("By {}", text(&p["owner_name"])) }, cover: short(p["image_url"].as_str().unwrap_or_default()), round }).filter(|c| opens(&c.uri)).collect::<Vec<_>>()
        };
        let mut shelves = vec![Shelf { title: "Public playlists".into(), cards: of("public_playlists", false) }, Shelf { title: RECENT_ARTISTS.into(), cards: of("recently_played_artists", true) }];
        shelves.retain(|s| !s.cards.is_empty());
        Ok(Page::Artist(Artist { uri: uri.into(), name: text(&v["name"]), cover: short(v["image_url"].as_str().unwrap_or_default()), shelves, followers: v["followers_count"].as_u64().unwrap_or(0), label: "Profile".into(), followed, ..Default::default() }))
    }

    pub(super) async fn account(&self) -> Res<Account> {
        let s = self.session()?;
        let user = s.username();
        let v: Value = serde_json::from_slice(&s.spclient().get_user_profile(&user, Some(0), Some(0)).await?).unwrap_or_default();
        let of = |k: &str| s.get_user_attribute(k).unwrap_or_default();
        Ok(Account {
            plan: Some(of("name")).filter(|n| !n.is_empty()).unwrap_or(of("type")),
            family: !of("multiuserplan-member-type").is_empty(),
            country: s.country(),
            language: of("preferred-locale"),
            mail_ok: s.get_user_attribute("is_email_verified").map(|v| v == "1" || v == "true"),
            explicit_ok: !s.filter_explicit_content(),
            followers: v["followers_count"].as_u64().unwrap_or(0),
            following: v["following_count"].as_u64().unwrap_or(0),
            user,
        })
    }

    /// Who is on a song, as (name, role).
    pub(super) async fn credits(&self, uri: &str) -> Res<Vec<Credit>> {
        let id = uri.rsplit(':').next().unwrap_or_default();
        let mut c = read_credits(&self.get(&format!("/track-credits-view/v0/experimental/{id}/credits")).await?);
        if c.is_empty() {
            let t = self.tracks(&[uri.to_owned()]).await?;
            c = t.iter().flat_map(|t| &t.artists).map(|a| Credit { name: a.name.clone(), roles: "Main Artist".into(), uri: a.uri.clone() }).collect();
        }
        Ok(c)
    }

    /// What an artist's page tells about them. Nothing of it is needed, so nothing of it can fail.
    pub(super) async fn about(&self, uri: &str) -> Artist {
        let id = uri.rsplit(':').next().unwrap_or_default();
        let (a, b) = (format!("/creatorabout/v0/artist-insights/{id}"), format!("/artist-identity-view/v2/profile/{id}?fields=name,biography,avatar,verified"));
        let (a, b) = tokio::join!(self.get(&a), self.get(&b));
        let (a, b) = (a.unwrap_or_default(), b.unwrap_or_default());
        let header = a["headerImage"]["uri"].as_str().unwrap_or_default();
        Artist {
            listeners: a["monthlyListeners"].as_u64().unwrap_or(0),
            followers: a["followerCount"].as_u64().unwrap_or(0),
            verified: b["isVerified"].as_bool().unwrap_or(false),
            header: header.strip_prefix("spotify:image:").map_or(header.to_owned(), |h| format!("https://i.scdn.co/image/{h}")),
            ..Default::default()
        }
    }

    /// The people the account follows. Those who share what they play come first; for the others their profile has to do.
    pub(super) async fn friends(&self) -> Res<Vec<Friend>> {
        let me = self.session()?.username();
        let following = format!("/user-profile-view/v3/profile/{me}/following");
        let (live, all) = tokio::join!(self.get("/presence-view/v1/buddylist"), self.get(&following));
        let mut out = read_friends(&live.unwrap_or_default());
        let mut others: Vec<Friend> = list(&all?["profiles"])
            .filter(|p| text(&p["uri"]).starts_with("spotify:user:") && !out.iter().any(|f| f.uri == text(&p["uri"])))
            .map(|p| Friend { uri: text(&p["uri"]), name: text(&p["name"]), pic: short(p["image_url"].as_str().unwrap_or_default()), ..Default::default() })
            .take(30)
            .collect();
        for some in others.chunks_mut(6) {
            futures_util::future::join_all(some.iter_mut().map(|f| async {
                if let Ok(Page::Artist(a)) = self.profile(&f.uri).await {
                    let names: Vec<_> = a.shelves.iter().filter(|s| s.title == RECENT_ARTISTS).flat_map(|s| &s.cards).take(3).map(|c| c.title.clone()).collect();
                    f.recent = names.join(", ");
                }
            }))
            .await;
        }
        others.sort_by_key(|f| f.recent.is_empty());
        out.extend(others);
        Ok(out)
    }

    /// The playlist of similar music that belongs to a song, artist, album or playlist.
    pub(super) async fn radio(&self, uri: &str) -> Res<String> {
        let v = self.get(&format!("/inspiredby-mix/v2/seed_to_playlist/{uri}?response-format=json")).await?;
        Ok(v["mediaItems"][0]["uri"].as_str().ok_or("no radio for this")?.to_owned())
    }

    // ---------- changes ----------

    async fn change(&self, path: &str, base: Option<Vec<u8>>, ops: Vec<pl::Op>) -> Res<()> {
        let s = self.session()?;
        let info = pl::ChangeInfo { user: Some(s.username()), timestamp: Some(crate::app::unix_now() * 1000), ..Default::default() };
        let delta = pl::Delta { base_version: base.clone(), ops, info: MessageField::some(info), ..Default::default() };
        let c = pl::ListChanges { base_revision: base, deltas: vec![delta], want_resulting_revisions: Some(true), ..Default::default() };
        s.spclient().request_with_protobuf(&http::Method::POST, path, None, &c).await?;
        Ok(())
    }

    async fn content(&self, uri: &str) -> Res<(String, SelectedListContent)> {
        let id = SpotifyId::from_base62(uri.rsplit(':').next().unwrap_or_default())?;
        let list = SelectedListContent::parse_from_bytes(&self.session()?.spclient().get_playlist(&id).await?)?;
        Ok((format!("/playlist/v2/playlist/{}/changes", id.to_base62()?), list))
    }

    pub(super) async fn add_to(&self, uri: &str, songs: &[String]) -> Res<()> {
        let (path, l) = self.content(uri).await?;
        self.change(&path, l.revision, vec![add(songs, false)]).await
    }

    pub(super) async fn take_from(&self, uri: &str, songs: &[(String, usize)]) -> Res<()> {
        let (path, l) = self.content(uri).await?;
        let all: Vec<&str> = l.contents.items.iter().map(|i| i.uri()).collect();
        let at = places(&all, songs);
        if at.is_empty() {
            return Err("it's not in there any more".into());
        }
        self.change(&path, l.revision.clone(), at.into_iter().map(|i| rem(i, all[i])).collect()).await
    }

    pub(super) async fn folder(&self, e: &FolderEdit) -> Res<()> {
        let s = self.session()?;
        let root = SelectedListContent::parse_from_bytes(&s.spclient().get_rootlist(0, Some(1000)).await?)?;
        let ops = arrange(&root.contents.items.iter().map(|i| i.uri()).collect::<Vec<_>>(), e).ok_or("it's not in the library any more")?;
        if ops.is_empty() {
            return Ok(());
        }
        self.change(&format!("/playlist/v2/user/{}/rootlist/changes", s.username()), root.revision, ops).await
    }

    pub(super) async fn describe(&self, uri: &str, name: &str, desc: &str) -> Res<()> {
        let (path, l) = self.content(uri).await?;
        let state = pl::ListAttributesPartialState { values: MessageField::some(describe(name, desc)), ..Default::default() };
        let u = pl::UpdateListAttributes { new_attributes: MessageField::some(state), ..Default::default() };
        let op = pl::Op { kind: Some(EnumOrUnknown::new(pl::op::Kind::UPDATE_LIST_ATTRIBUTES)), update_list_attributes: MessageField::some(u), ..Default::default() };
        self.change(&path, l.revision, vec![op]).await
    }

    /// Whether the profile shows a playlist is kept with the account's list of playlists, not with the playlist.
    pub(super) async fn public(&self, uri: &str, on: bool) -> Res<()> {
        let s = self.session()?;
        let root = SelectedListContent::parse_from_bytes(&s.spclient().get_rootlist(0, Some(1000)).await?)?;
        let at = root.contents.items.iter().position(|i| i.uri() == uri).ok_or("it's not in the library")?;
        let values = pl::ItemAttributes { public: Some(on), ..Default::default() };
        let state = pl::ItemAttributesPartialState { values: MessageField::some(values), ..Default::default() };
        let u = pl::UpdateItemAttributes { index: Some(at as i32), new_attributes: MessageField::some(state), ..Default::default() };
        let op = pl::Op { kind: Some(EnumOrUnknown::new(pl::op::Kind::UPDATE_ITEM_ATTRIBUTES)), update_item_attributes: MessageField::some(u), ..Default::default() };
        self.change(&format!("/playlist/v2/user/{}/rootlist/changes", s.username()), root.revision, vec![op]).await
    }

    pub(super) async fn create(&self, name: &str, songs: &[String]) -> Res<String> {
        let s = self.session()?;
        let req = pl::ListUpdateRequest { attributes: MessageField::some(describe(name, "")), ..Default::default() };
        let r = s.spclient().request_with_protobuf(&http::Method::POST, "/playlist/v2/playlist", None, &req).await?;
        let uri = pl::CreateListReply::parse_from_bytes(&r)?.uri().to_owned();
        self.keep(&uri, true).await?;
        if !songs.is_empty() {
            self.add_to(&uri, songs).await?; // songs sent along with the name are ignored
        }
        Ok(uri)
    }

    /// Puts something into the library or takes it out. A playlist of one's own that's taken out is deleted, as in Spotify.
    pub(super) async fn keep(&self, uri: &str, on: bool) -> Res<()> {
        if let Some((_, who)) = uri.split_once(":user:") {
            let name = if on { "followUsers" } else { "unfollowUsers" };
            let v = self.ask(name, PEOPLE, serde_json::json!({"usernames": [who]})).await?;
            return if list(&v[name]["responses"]).any(|r| r["result"].as_bool() == Some(true)) { Ok(()) } else { Err("Spotify didn't take it".into()) };
        }
        if !uri.contains(":playlist:") {
            return self.mark(if uri.contains(":artist:") { "artist" } else { "collection" }, &[uri.to_owned()], on).await;
        }
        let s = self.session()?;
        let root = SelectedListContent::parse_from_bytes(&s.spclient().get_rootlist(0, Some(1000)).await?)?;
        let at = root.contents.items.iter().position(|i| i.uri() == uri);
        let op = match (on, at) {
            (true, None) => add(&[uri.to_owned()], true),
            (false, Some(at)) => rem(at, uri),
            _ => return Ok(()),
        };
        self.change(&format!("/playlist/v2/user/{}/rootlist/changes", s.username()), root.revision, vec![op]).await
    }

    /// Adds to or removes from one of the account's saved sets.
    pub(super) async fn mark(&self, set: &str, uris: &[String], on: bool) -> Res<()> {
        let s = self.session()?;
        for some in uris.chunks(100) {
            let mut body = vec![];
            wire::text(&mut body, 1, &s.username());
            wire::text(&mut body, 2, set);
            for uri in some {
                let mut item = vec![];
                wire::text(&mut item, 1, uri);
                wire::int(&mut item, 2, crate::app::unix_now() as u64);
                wire::int(&mut item, 3, !on as u64);
                wire::bytes(&mut body, 3, &item);
            }
            wire::text(&mut body, 4, &format!("{:016x}", crate::ui::id((some, on, crate::app::unix_now()))));
            s.spclient().request(&http::Method::POST, "/collection/v2/write", Some(collection_type()), Some(&body)).await?;
        }
        Ok(())
    }

    // ---------- listening together ----------

    /// The Jam this account is in: its link and who's there. `start` opens one if there is none.
    pub(super) async fn jam(&self, start: bool) -> Res<Jam> {
        let now = self.get("/social-connect/v2/sessions/current").await;
        if !start || now.as_ref().is_ok_and(|v| v["active"] != false) {
            return self.jam_of(&now?).await;
        }
        let device = self.jam_device().await?;
        let v = self.jam_ask("v3/sessions/new", serde_json::json!({"activate": true, "local_device_id": device})).await?;
        self.jam_of(&v).await
    }

    /// The device a Jam belongs to: Rustify's own player. Without one, friends who open the link are told the host ended the Jam.
    async fn jam_device(&self) -> Res<String> {
        let c = self.cluster().await?;
        let own = |id: &&String| c.device.get(*id).is_some_and(|d| d.name == "Rustify");
        let id = Some(&c.active_device_id).filter(own).or_else(|| c.device.keys().find(own));
        Ok(id.ok_or("Rustify's player isn't connected to Spotify")?.clone())
    }

    async fn jam_ask(&self, path: &str, body: Value) -> Res<Value> {
        let s = self.session()?;
        self.post(&s, &format!("{}/social-connect/{path}", s.spclient().base_url().await?), serde_json::to_vec(&body)?).await
    }

    /// Goes into someone else's Jam. Takes the short link people share, the long one, or the address inside it.
    pub(super) async fn join_jam(&self, link: &str) -> Res<Jam> {
        let mut at = link.trim().to_owned();
        if at.starts_with("https://spotify.link/") {
            at = self.http.get(&at).send().await?.url().to_string(); // it leads to the long one
        }
        let token = jam_token(&at).ok_or("that's not a Jam link")?;
        let attempt = format!("{:032x}", crate::ui::id((token, crate::app::unix_now())));
        let ask = serde_json::json!({"join_token": token, "join_type": "deeplinking", "playback_control": "LISTEN_AND_CONTROL", "permission_mode": "FULL", "local_device_id": self.jam_device().await?, "join_attempt_id": attempt});
        let v = self.jam_ask("v3/sessions/join", ask).await?;
        self.jam_of(&v).await
    }

    async fn jam_of(&self, v: &Value) -> Res<Jam> {
        let pick = |a: &str, b: &str| v[a].as_str().or(v[b].as_str()).unwrap_or_default().to_owned();
        let token = pick("join_session_token", "joinSessionToken");
        if token.is_empty() {
            return Err("no Jam in the answer".into());
        }
        let known = self.jam_link.lock().unwrap().clone().filter(|k| k.0 == token).map(|k| k.1);
        let link = match known {
            Some(l) => l,
            None => {
                let l = self.short_link(&format!("spotify:socialsession:{token}")).await.unwrap_or_else(|e| {
                    note(&format!("jam link: {e}"));
                    format!("https://open.spotify.com/socialsession/{token}")
                });
                *self.jam_link.lock().unwrap() = Some((token, l.clone()));
                l
            }
        };
        let members = v["session_members"].as_array().or(v["sessionMembers"].as_array());
        let people = members.into_iter().flatten().map(|m| m["display_name"].as_str().or(m["displayName"].as_str()).unwrap_or("Someone").to_owned()).collect();
        let mine = v["is_session_owner"].as_bool().or(v["isSessionOwner"].as_bool()).unwrap_or(false);
        Ok(Jam { id: pick("session_id", "sessionId"), link, people, mine })
    }

    /// The kind of link Spotify's own share buttons give out, which opens the app on any phone or PC.
    async fn short_link(&self, uri: &str) -> Res<String> {
        let ask = serde_json::json!({"spotify_uri": uri, "custom_data": [{"key": "app_destination", "value": "socialsession"}]}).to_string();
        let v: Value = serde_json::from_slice(&self.session()?.spclient().request_as_json(&http::Method::POST, "/url-dispenser/v1/generate-url", None, Some(&ask)).await?)?;
        let l = v["shareable_url"].as_str().or(v["shareableUrl"].as_str()).unwrap_or_default();
        if l.starts_with("https://") { Ok(l.into()) } else { Err("no link in the answer".into()) }
    }

    /// Ends the Jam for everyone, or only leaves it if somebody else started it.
    pub(super) async fn end_jam(&self, id: &str, mine: bool) -> Res<()> {
        let (how, path) = if mine { (http::Method::DELETE, "") } else { (http::Method::POST, "/leave") };
        self.session()?.spclient().request(&how, &format!("/social-connect/v3/sessions/{id}{path}"), None, None).await?;
        Ok(())
    }
}

const RECENT_ARTISTS: &str = "Recently played artists";

/// Everyone once, with all their jobs: "Main Artist • Composer".
fn read_credits(v: &Value) -> Vec<Credit> {
    let mut out: Vec<Credit> = vec![];
    for (group, a) in list(&v["roleCredits"]).flat_map(|r| list(&r["artists"]).map(move |a| (&r["roleTitle"], a))) {
        let (name, uri) = (text(&a["name"]), text(&a["uri"]));
        if name.is_empty() {
            continue;
        }
        let i = out.iter().position(|c| c.name == name).unwrap_or_else(|| {
            out.push(Credit { name, ..Default::default() });
            out.len() - 1
        });
        let c = &mut out[i];
        if uri.starts_with("spotify:artist:") {
            c.uri = uri;
        }
        // some only say which group they belong to, like "Writers"
        let bare = list(&a["subroles"]).next().is_none();
        for role in list(&a["subroles"]).chain(bare.then_some(group)) {
            let role = text(role).trim_end_matches(if bare { "s" } else { "" }).split_whitespace().map(|w| w.chars().take(1).flat_map(char::to_uppercase).chain(w.chars().skip(1)).collect::<String>()).collect::<Vec<_>>().join(" ");
            if !role.is_empty() && !c.roles.split(" • ").any(|r| r == role) {
                c.roles += if c.roles.is_empty() { "" } else { " • " };
                c.roles += &role;
            }
        }
    }
    out
}

fn read_friends(v: &Value) -> Vec<Friend> {
    let named = |v: &Value| Named { name: text(&v["name"]), uri: text(&v["uri"]) };
    let mut out: Vec<Friend> = list(&v["friends"])
        .map(|f| {
            let (u, t) = (&f["user"], &f["track"]);
            let song = (!text(&t["name"]).is_empty()).then(|| (named(t), text(&t["artist"]["name"]), named(&t["context"])));
            Friend { uri: text(&u["uri"]), name: text(&u["name"]), pic: short(u["imageUrl"].as_str().unwrap_or_default()), song, at: f["timestamp"].as_i64().unwrap_or(0) / 1000, recent: String::new() }
        })
        .filter(|f| !f.name.is_empty())
        .collect();
    out.sort_by_key(|f| -f.at);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn songs_on_the_screen_stay_when_the_rest_arrives() {
        let f = |v: &[&str], n: usize| Found { tracks: v.iter().map(|u| Arc::new(Track { uri: u.to_string(), ..Default::default() })).collect(), people: vec![Card::default(); n], ..Default::default() };
        let r = fill_in(f(&["a", "b"], 0), f(&["c", "b", "d"], 2));
        assert_eq!((r.tracks.iter().map(|t| t.uri.as_str()).collect::<String>(), r.people.len()), ("abcd".into(), 2));
    }

    #[test]
    fn things_and_releases_are_read() {
        let album = |day: &str, n: &str| serde_json::json!({"content": {"data": {"uri": format!("spotify:album:{n}"), "name": n, "date": {"isoString": day}, "artists": {"items": [{"profile": {"name": "A"}}, {"profile": {"name": "B"}}]}, "coverArt": {"sources": [{"width": 640, "url": "https://i.scdn.co/image/big"}, {"width": 300, "url": "https://i.scdn.co/image/mid"}, {"width": 64, "url": "https://i.scdn.co/image/small"}]}}}});
        let v = serde_json::json!({"whatsNewFeedItems": {"items": [album("2026-12-30T00:00:00Z", "x"), album("2026-10-01T00:00:00Z", "y")]}});
        let r = releases(&v, 1_798_675_200); // 2026-12-31
        assert_eq!(r.iter().map(|s| (s.title.as_str(), s.cards[0].title.as_str())).collect::<Vec<_>>(), [("This week", "x"), ("Earlier", "y")]);
        assert_eq!((r[0].cards[0].sub.as_str(), r[0].cards[0].cover.contains("mid")), ("A, B", true));
        let p = thing(&serde_json::json!({"data": {"uri": "spotify:playlist:p", "name": "P", "ownerV2": {"data": {"name": "O"}}, "images": {"items": [{"sources": [{"width": null, "url": "https://i.scdn.co/image/q"}]}]}}})).unwrap();
        assert_eq!((p.sub.as_str(), p.round, p.cover.ends_with('q')), ("By O", false, true));
        assert!(thing(&serde_json::json!({"data": {"uri": "spotify:episode:e", "name": "E"}})).is_none() && thing(&Value::Null).is_none());
    }

    #[test]
    fn folders_are_read_and_changed() {
        let p = |n: &str| format!("spotify:playlist:{n}");
        let list = [p("a"), folder_uri("1", "Zug & \u{dc}ben"), p("b"), folder_uri("2", "In"), p("c"), "spotify:end-group:2".into(), "spotify:end-group:1".into(), p("d")];
        let now: Vec<&str> = list.iter().map(String::as_str).collect();
        let (all, of) = folders(&now);
        assert_eq!(all, [("folder:1".into(), "Zug & \u{dc}ben".into(), String::new(), 1), ("folder:2".into(), "In".into(), "folder:1".into(), 3)]);
        assert_eq!((of.len(), of[p("b").as_str()].as_str(), of[p("c").as_str()].as_str()), (2, "folder:1", "folder:2"));
        // does what the steps say
        let run = |e: FolderEdit| {
            let mut v = list.to_vec();
            for o in arrange(&now, &e).unwrap() {
                if let Some(a) = o.add.as_ref() {
                    let at = if a.add_first() { 0 } else { a.from_index() as usize };
                    v.splice(at..at, a.items.iter().map(|i| i.uri().to_owned()));
                } else if let Some(r) = o.rem.as_ref() {
                    assert_eq!(v.remove(r.from_index() as usize), r.items[0].uri());
                } else if let Some(m) = o.mov.as_ref() {
                    let (from, to) = (m.from_index() as usize, m.to_index() as usize);
                    let x = v.remove(from);
                    v.insert(if to > from { to - 1 } else { to }, x);
                }
            }
            v.iter().map(|u| if let Some((f, n)) = folder_start(u) { format!("({}:{n}", &f[7..]) } else if u.contains("end-group") { ")".into() } else { u[17..].to_owned() }).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(run(FolderEdit::Put(p("d"), "folder:2".into())), "a (1:Zug & \u{dc}ben b (2:In d c ) )");
        assert_eq!(run(FolderEdit::Put(p("a"), "folder:1".into())), "(1:Zug & \u{dc}ben a b (2:In c ) ) d");
        assert_eq!(run(FolderEdit::Put(p("c"), String::new())), "a c (1:Zug & \u{dc}ben b (2:In ) ) d");
        assert_eq!(run(FolderEdit::New("folder:9".into(), "x".into(), Some(p("d")))), "(9:x d ) a (1:Zug & \u{dc}ben b (2:In c ) )");
        assert_eq!(run(FolderEdit::Rename("folder:2".into(), "Out".into())), "a (1:Zug & \u{dc}ben b (2:Out c ) ) d");
        assert_eq!(run(FolderEdit::Drop("folder:1".into())), "a b (2:In c ) d");
        assert!(arrange(&now, &FolderEdit::Put(p("d"), String::new())).is_none() && arrange(&now, &FolderEdit::Drop("folder:7".into())).is_none());
        assert_eq!(places(&["x", "y", "x"], &[("x".into(), 1), ("y".into(), 0), ("z".into(), 0), ("x".into(), 5)]), [2, 1]);
    }

    #[test]
    fn credits_and_friends_are_read() {
        let who = |n: &str, u: &str, r: &[&str]| serde_json::json!({"name": n, "uri": u, "subroles": r});
        let v = serde_json::json!({"roleCredits": [
            {"roleTitle": "Performers", "artists": [who("Ann", "spotify:artist:1", &["main artist", "élan vocal"])]},
            {"roleTitle": "Writers", "artists": [who("Ann", "", &["composer"]), who("Bo", "", &["composer", "lyricist", "composer"]), who("Cy", "", &[])]}]});
        let c: Vec<_> = read_credits(&v).into_iter().map(|c| (c.name, c.roles, c.uri)).collect();
        assert_eq!(c, [("Ann".into(), "Main Artist • Élan Vocal • Composer".into(), "spotify:artist:1".into()), ("Bo".into(), "Composer • Lyricist".into(), String::new()), ("Cy".into(), "Writer".into(), String::new())]);
        let f = |n: &str, at: i64| serde_json::json!({"timestamp": at, "user": {"name": n, "uri": "spotify:user:x"}, "track": {"name": "Song", "uri": "spotify:track:1", "artist": {"name": "Ann"}, "context": {"name": "Mix", "uri": "spotify:playlist:1"}}});
        let f = read_friends(&serde_json::json!({"friends": [f("Early", 1000), f("Late", 9000)]}));
        assert_eq!((f.len(), f[0].name.as_str(), f[0].at, f[0].song.as_ref().unwrap().2.name.as_str()), (2, "Late", 9, "Mix"));
        assert!(read_friends(&Value::Null).is_empty() && read_credits(&Value::Null).is_empty());
    }

    #[test]
    fn jam_links_are_understood() {
        assert_eq!(jam_token("https://open.spotify.com/socialsession/abC-9_x?si=1"), Some("abC-9_x"));
        assert_eq!(jam_token("spotify:socialsession:abc"), Some("abc"));
        assert_eq!(jam_token("https://open.spotify.com/track/abc"), None);
    }

    #[test]
    fn home_is_read() {
        let v = json!({"body": [
            {"component": {"id": "glue:sectionHeader"}, "text": {"title": "One"}},
            {"component": {"id": "glue2:card"}, "text": {"title": "A", "subtitle": "x &amp; y"}, "images": {"main": {"uri": "https://i.scdn.co/image/ab"}}, "metadata": {"uri": "spotify:artist:1"}},
            {"component": {"id": "glue2:card"}, "text": {"title": "B"}, "metadata": {"uri": "spotify:show:1"}},
            {"component": {"id": "glue:sectionHeader"}, "text": {"title": "Empty"}}]});
        let h = home(&v);
        assert_eq!((h.len(), h[0].cards.len(), h[0].cards[0].sub.as_str(), h[0].cards[0].cover.as_str(), h[0].cards[0].round), (1, 1, "x & y", "ab", true));
    }

    #[test]
    fn changes_name_the_right_song() {
        let (a, r) = (add(&["spotify:track:x".into()], false), rem(3, "spotify:track:y"));
        assert!(a.add.add_last() && !a.add.add_first() && a.add.items[0].uri() == "spotify:track:x");
        assert_eq!((r.rem.from_index(), r.rem.length(), r.rem.items[0].uri()), (3, 1, "spotify:track:y"));
        assert!(!a.write_to_bytes().unwrap().is_empty() && !r.write_to_bytes().unwrap().is_empty());
    }
}
