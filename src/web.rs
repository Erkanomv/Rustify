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

/// The part of a Jam link that names the Jam.
fn jam_token(s: &str) -> Option<&str> {
    let t = s.split_once("socialsession/").or(s.split_once("socialsession:"))?.1;
    let t = &t[..t.find(|c: char| !c.is_ascii_alphanumeric() && !"-_".contains(c)).unwrap_or(t.len())];
    (!t.is_empty()).then_some(t)
}

fn describe(name: &str, desc: &str) -> pl::ListAttributes {
    pl::ListAttributes { name: Some(name.into()), description: Some(desc.into()), ..Default::default() }
}

impl Back {
    async fn get(&self, path: &str) -> Res<Value> {
        let s = self.session()?;
        Ok(serde_json::from_slice(&s.spclient().request_as_json(&http::Method::GET, path, None, None).await?)?)
    }

    pub(super) async fn home(&self) -> Res<Vec<Shelf>> {
        let h = home(&self.get("/homeview/v1/home?platform=desktop").await?);
        block_in_place(|| save("home.json", &h));
        Ok(h)
    }

    /// Songs through Spotify's search; artists and albums follow from them, playlists from the library and Home.
    pub(super) async fn find(&self, q: &str) -> Res<Found> {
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
        })
    }

    /// The Browse tiles, each with the cover of a song people find under that name. Looked up again once a week.
    pub(super) async fn browse(&self) -> Res<Vec<Tile>> {
        let file = dir().join("browse.json");
        let fresh = std::fs::metadata(&file).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() < 7 * 86_400));
        if fresh && let Some(t) = block_in_place(|| load("browse.json")) {
            return Ok(t);
        }
        let mut out: Vec<Tile> = vec![];
        for (name, color) in GENRES {
            // one after the other: nobody is waiting for these
            let found = self.find(&name.to_lowercase()).await?;
            let cover = found.tracks.iter().map(|t| &t.cover).find(|c| !c.is_empty() && !out.iter().any(|t| t.cover == **c)).cloned().unwrap_or_default();
            out.push(Tile { title: name.into(), color, cover });
        }
        block_in_place(|| save("browse.json", &out));
        Ok(out)
    }

    /// Someone's profile: their picture and public playlists.
    pub(super) async fn profile(&self, uri: &str) -> Res<Page> {
        let id = uri.rsplit(':').next().unwrap_or_default();
        let s = self.session()?;
        let v: Value = serde_json::from_slice(&s.spclient().get_user_profile(id, Some(50), Some(20)).await?)?;
        let of = |k: &str, round: bool| {
            list(&v[k]).map(|p| Card { uri: text(&p["uri"]), title: text(&p["name"]), sub: if round { "Artist".into() } else { format!("By {}", text(&p["owner_name"])) }, cover: short(p["image_url"].as_str().unwrap_or_default()), round }).filter(|c| opens(&c.uri)).collect::<Vec<_>>()
        };
        let mut shelves = vec![Shelf { title: "Public playlists".into(), cards: of("public_playlists", false) }, Shelf { title: RECENT_ARTISTS.into(), cards: of("recently_played_artists", true) }];
        shelves.retain(|s| !s.cards.is_empty());
        Ok(Page::Artist(Artist { uri: uri.into(), name: text(&v["name"]), cover: short(v["image_url"].as_str().unwrap_or_default()), shelves, followers: v["followers_count"].as_u64().unwrap_or(0), label: "Profile".into(), ..Default::default() }))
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

    pub(super) async fn take_from(&self, uri: &str, song: &str) -> Res<()> {
        let (path, l) = self.content(uri).await?;
        let at = l.contents.items.iter().position(|i| i.uri() == song).ok_or("it's not in there any more")?;
        self.change(&path, l.revision.clone(), vec![rem(at, song)]).await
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
        if !uri.contains(":playlist:") {
            return self.mark(if uri.contains(":artist:") { "artist" } else { "collection" }, uri, on).await;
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
    pub(super) async fn mark(&self, set: &str, uri: &str, on: bool) -> Res<()> {
        let s = self.session()?;
        let mut item = vec![];
        wire::text(&mut item, 1, uri);
        wire::int(&mut item, 2, crate::app::unix_now() as u64);
        wire::int(&mut item, 3, !on as u64);
        let mut body = vec![];
        wire::text(&mut body, 1, &s.username());
        wire::text(&mut body, 2, set);
        wire::bytes(&mut body, 3, &item);
        wire::text(&mut body, 4, &format!("{:016x}", crate::ui::id((uri, on, crate::app::unix_now()))));
        s.spclient().request(&http::Method::POST, "/collection/v2/write", Some(collection_type()), Some(&body)).await?;
        Ok(())
    }

    // ---------- listening together ----------

    /// The Jam this account is in: its link and who's there. `start` opens one if there is none.
    pub(super) async fn jam(&self, start: bool) -> Res<Jam> {
        let v = self.get(if start { "/social-connect/v2/sessions/current_or_new?activate=true" } else { "/social-connect/v2/sessions/current" }).await?;
        self.jam_of(&v).await
    }

    /// Goes into someone else's Jam. Takes the short link people share, the long one, or the address inside it.
    pub(super) async fn join_jam(&self, link: &str) -> Res<Jam> {
        let mut at = link.trim().to_owned();
        if at.starts_with("https://spotify.link/") {
            at = self.http.get(&at).send().await?.url().to_string(); // it leads to the long one
        }
        let token = jam_token(&at).ok_or("that's not a Jam link")?;
        let path = format!("/social-connect/v2/sessions/join/{token}?playback_control=listen_and_control&join_type=deeplinking");
        let v: Value = serde_json::from_slice(&self.session()?.spclient().request_as_json(&http::Method::POST, &path, None, None).await?)?;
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

    pub(super) async fn end_jam(&self, id: &str) -> Res<()> {
        self.session()?.spclient().request(&http::Method::DELETE, &format!("/social-connect/v3/sessions/{id}"), None, None).await?;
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
