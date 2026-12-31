//! Lyrics: line by line from Spotify, word by word from LRCLIB or NetEase when a song has that, and lines from them or Kugou otherwise.
use crate::model::{Line, Track};
use base64::{Engine, prelude::BASE64_STANDARD as BASE64};
use serde_json::Value;

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Word timing first, since it sings along best; otherwise lines, `spotify`'s own before all others.
pub async fn find(http: &reqwest::Client, t: &Track, spotify: Vec<Line>) -> Vec<Line> {
    let timed = |l: &[Line]| l.iter().any(|x| !x.words.is_empty());
    // whatever isn't sung is dropped first, so a source that only knows the credits doesn't stop the search
    let sung = |l: Res<Vec<Line>>| l.map(|l| clean(l, t)).unwrap_or_default();
    let spotify = clean(spotify, t);
    // LRCLIB mostly knows at once; when it has to search, the next source starts meanwhile
    let (first, second) = (lrclib(http, t), async {
        tokio::time::sleep(std::time::Duration::from_millis(350)).await;
        netease(http, t).await
    });
    tokio::pin!(first, second);
    let mut early = None;
    let lrclib = sung(loop {
        tokio::select! {
            l = &mut first => break l,
            l = &mut second, if early.is_none() => early = Some(l),
        }
    });
    if timed(&lrclib) {
        return lrclib;
    }
    let netease = sung(if let Some(l) = early { l } else { second.await });
    if timed(&netease) {
        return netease;
    }
    if let Some(l) = [spotify, lrclib, netease].into_iter().find(|l| !l.is_empty()) {
        return l;
    }
    sung(kugou(http, t).await)
}

async fn json(q: reqwest::RequestBuilder) -> Res<Value> {
    Ok(serde_json::from_slice(&q.send().await?.error_for_status()?.bytes().await?)?)
}

/// The right song's entry, or else a search: many songs are listed under another album or with another length.
async fn lrclib(http: &reqwest::Client, t: &Track) -> Res<Vec<Line>> {
    let read = |v: &Value| {
        let words = v["lyricsfile"].as_str().map(lyricsfile).unwrap_or_default();
        if words.iter().any(|l| !l.words.is_empty()) { words } else { lrc(v["syncedLyrics"].as_str().unwrap_or_default()) }
    };
    let secs = ((t.ms + 500) / 1000).to_string();
    let artist = t.artists.first().map_or("", |a| a.name.as_str());
    let q = [("track_name", t.title.as_str()), ("artist_name", artist), ("album_name", &t.album.name), ("duration", &secs)];
    if let Ok(v) = json(http.get("https://lrclib.net/api/get").query(&q)).await {
        let l = read(&v);
        if !l.is_empty() {
            return Ok(l);
        }
    }
    let short = norm(&t.title);
    for title in [t.title.as_str(), &short] {
        let v = json(http.get("https://lrclib.net/api/search").query(&[("track_name", title), ("artist_name", artist)])).await?;
        let found = nearest(t, &v, |x| (text(&x["trackName"]), text(&x["artistName"]), (x["duration"].as_f64().unwrap_or(0.0) * 1000.0) as i64));
        let all: Vec<_> = found.iter().map(|x| read(x)).filter(|l| !l.is_empty()).collect();
        if let Some(l) = all.iter().find(|l| l.iter().any(|x| !x.words.is_empty())).or(all.first()) {
            return Ok(l.clone());
        }
    }
    Ok(vec![])
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

/// The entries that are this song, the closest length first. `about` gives a title, its artists and the length in ms.
fn nearest<'a>(t: &Track, v: &'a Value, about: impl Fn(&Value) -> (String, String, i64)) -> Vec<&'a Value> {
    let mut l: Vec<(i64, &Value)> = v.as_array().into_iter().flatten().filter_map(|x| { let (title, artists, ms) = about(x); same(t, &title, &artists, ms).then_some(((ms - t.ms as i64).abs(), x)) }).collect();
    l.sort_by_key(|x| x.0);
    l.into_iter().map(|x| x.1).collect()
}

async fn netease(http: &reqwest::Client, t: &Track) -> Res<Vec<Line>> {
    let get = |url: &'static str, q: Vec<(&'static str, String)>| json(http.get(url).query(&q).header("Referer", "https://music.163.com/"));
    let artist = t.artists.first().map_or("", |a| a.name.as_str());
    let found = get("https://music.163.com/api/cloudsearch/pc", vec![("s", format!("{artist} {}", t.title)), ("type", "1".into()), ("limit", "5".into())]).await?;
    let mut lines = vec![];
    for s in nearest(t, &found["result"]["songs"], |s| (text(&s["name"]), s["ar"].as_array().into_iter().flatten().map(|a| text(&a["name"]) + " ").collect(), s["dt"].as_i64().unwrap_or(0))) {
        let q = [("id", s["id"].to_string()), ("lv", "0".into()), ("yv", "1".into()), ("tv", "0".into()), ("rv", "0".into())];
        let v = get("https://music.163.com/api/song/lyric/v1", q.to_vec()).await?;
        let l = yrc(v["yrc"]["lyric"].as_str().unwrap_or_default());
        if !l.is_empty() {
            return Ok(l);
        }
        if lines.is_empty() {
            lines = lrc(v["lrc"]["lyric"].as_str().unwrap_or_default());
        }
    }
    Ok(lines)
}

async fn kugou(http: &reqwest::Client, t: &Track) -> Res<Vec<Line>> {
    let artist = t.artists.first().map_or("", |a| a.name.as_str());
    let q = [("ver", "1"), ("man", "yes"), ("client", "mobi"), ("keyword", &format!("{artist} - {}", t.title)), ("duration", &t.ms.to_string()), ("hash", "")];
    let found = json(http.get("https://krcs.kugou.com/search").query(&q)).await?;
    for s in nearest(t, &found["candidates"], |s| (text(&s["song"]), text(&s["singer"]), s["duration"].as_i64().unwrap_or(0))).into_iter().take(3) {
        let q = [("ver", "1"), ("client", "pc"), ("id", &text(&s["id"])), ("accesskey", &text(&s["accesskey"])), ("fmt", "lrc"), ("charset", "utf8")];
        let v = json(http.get("https://lyrics.kugou.com/download").query(&q)).await?;
        let l = lrc(&String::from_utf8_lossy(&BASE64.decode(v["content"].as_str().unwrap_or_default())?));
        if !l.is_empty() {
            return Ok(l);
        }
    }
    Ok(vec![])
}

/// Lower case letters and digits only, without what's in brackets or after a dash.
pub fn norm(s: &str) -> String {
    let s = s.split(['(', '[']).next().unwrap_or_default().split(" - ").next().unwrap_or_default();
    s.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn same(t: &Track, title: &str, artists: &str, ms: i64) -> bool {
    let (a, b) = (norm(&t.title), norm(title));
    let artist = t.artists.first().map(|a| norm(&a.name)).unwrap_or_default();
    // one name may say more than the other, but only in whole words
    let within = |a: &str, b: &str| !a.is_empty() && !b.is_empty() && (format!(" {a} ").contains(&format!(" {b} ")) || format!(" {b} ").contains(&format!(" {a} ")));
    // shortcut: a remix or a live version with nearly the same length passes; compare what's in the brackets if that ever shows
    within(&a, &b) && within(&norm(artists), &artist) && (ms - t.ms as i64).abs() <= 8000
}

/// Drops what isn't sung: credits, "artist - title" headers and watermarks.
fn clean(l: Vec<Line>, t: &Track) -> Vec<Line> {
    const CREDITS: [&str; 26] = [
        "lyric", "music", "words", "written", "composed", "composer", "lyricist", "produced", "producer", "arranged", "arranger", "mixed", "mastered", "recorded", "engineered", "vocals", "synced", "sync", "timed", "transcribed",
        "subtitle", "edited", "uploaded", "created", "provided", "source",
    ];
    const MARKS: [&str; 18] = ["http://", "https://", "www.", ".com", ".net", ".org", "©", "℗", "rentanadviser", "megalobiz", "lyricsify", "musixmatch", "lrclib", "netease", "网易云", "qq音乐", "azlyrics", "genius."];
    const CJK: [&str; 12] = ["作词", "作曲", "编曲", "制作", "监制", "混音", "母带", "和声", "录音", "出品", "发行", "词："];
    let (title, artist) = (norm(&t.title), t.artists.first().map(|a| norm(&a.name)).unwrap_or_default());
    let sung = |s: &str| {
        let low = s.to_lowercase();
        let start = low.trim_start_matches(|c: char| !c.is_alphanumeric());
        let head: String = start.chars().take(34).collect();
        // "Lyrics: x", "Words and music by x"; but not "music is by my side"
        let is = |w: &str| CREDITS.iter().any(|c| w.starts_with(c));
        let named = head.split_whitespace().collect::<Vec<_>>().windows(2).any(|w| is(w[0]) && matches!(w[1], "by" | "from"));
        let credit = is(start) && (head.contains(':') || head.contains('：') || named);
        let n = low.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
        let header = !title.is_empty() && !artist.is_empty() && n.contains(&title) && n.contains(&artist) && n.len() <= title.len() + artist.len() + 6;
        !credit && !header && !MARKS.iter().any(|m| low.contains(m)) && !CJK.iter().any(|m| start.starts_with(m))
    };
    let mut l: Vec<Line> = l.into_iter().filter(|x| sung(&x.text)).collect();
    l.iter_mut().for_each(narrow);
    // each line lasts until the next one unless its own end is known
    for i in 0..l.len() {
        let next = l.get(i + 1).map_or(t.ms.max(l[i].ms + 1), |n| n.ms);
        if l[i].end <= l[i].ms {
            l[i].end = next;
        }
    }
    pauses(l, t.ms)
}

/// A line that stands for a pause, drawn as three dots.
pub const PAUSE: &str = "♪";

/// Gives every long pause a line of its own, also before the first words, and drops the short ones some sources mark.
pub fn pauses(l: Vec<Line>, song: u32) -> Vec<Line> {
    const LONG: u32 = 5000;
    let mut out: Vec<Line> = vec![];
    let mut quiet = Some(0); // since when nobody sings
    for (i, x) in l.iter().enumerate() {
        if x.text == PAUSE {
            quiet = quiet.or(Some(x.ms));
            continue;
        }
        if let Some(from) = quiet.filter(|q| x.ms >= q + LONG) {
            out.push(Line { ms: from, end: x.ms, ..line(from, "") });
        }
        out.push(x.clone());
        let next = l.get(i + 1).map_or(song, |n| n.ms);
        // shortcut: without word timing nobody says when a line ends, so it's guessed from its length; drop this once every source says so
        let sung = x.words.last().map_or(x.ms + 2000 + 120 * x.text.chars().count() as u32, |w| w.1 + 400);
        quiet = (next >= sung + LONG).then_some(sung);
    }
    // after the last words there's nothing to count down to
    out
}

/// Some sources use the wide signs of Chinese and Japanese text in Latin lines, like the brackets in "la（la）".
fn narrow(l: &mut Line) {
    let wide = |c: char| ('\u{ff01}'..='\u{ff5e}').contains(&c);
    if !l.text.contains(wide) || l.text.chars().any(|c| ('\u{3040}'..'\u{ff00}').contains(&c)) {
        return;
    }
    // one letter for one, because words with their own times are found by position
    l.text = l.text.chars().map(|c| if wide(c) { char::from_u32(c as u32 - 0xfee0).unwrap_or(c) } else { c }).collect();
    if l.words.is_empty() {
        l.text = l.text.replace('(', " (").split_whitespace().collect::<Vec<_>>().join(" ").replace("( ", "(");
    }
}

pub fn line(ms: u32, text: &str) -> Line {
    let text = text.trim();
    Line { ms, end: 0, text: if text.is_empty() { "♪".into() } else { text.into() }, words: vec![] }
}

/// Joins syllables into words and notes where each word stands in the line.
fn timed(start: u32, end: u32, parts: &[(String, u32, u32)]) -> Option<Line> {
    let (mut text, mut words) = (String::new(), vec![]);
    let mut open: Option<(u32, u32)> = None; // start, position in the text
    let mut at = 0u32;
    for (i, (s, from, to)) in parts.iter().enumerate() {
        let s = if text.is_empty() { s.trim_start() } else { s };
        let (from, mut to) = (*from, *to);
        if to <= from {
            to = parts.get(i + 1).map_or(end, |n| n.1).max(from + 20);
        }
        let (ws, wp) = *open.get_or_insert((from, at));
        text.push_str(s);
        at += s.encode_utf16().count() as u32;
        if s.ends_with(char::is_whitespace) || i + 1 == parts.len() {
            words.push((ws, to.max(ws + 20), wp, at));
            open = None;
        }
    }
    let trimmed = text.trim_end();
    (!trimmed.is_empty()).then(|| Line { ms: start.min(words[0].0), end: end.max(words.last().unwrap().1), text: trimmed.into(), words })
}

/// NetEase's word timing: `[start,length](start,length,0)word(start,length,0)word`.
fn yrc(s: &str) -> Vec<Line> {
    let pair = |s: &str| -> Option<(u32, u32)> {
        let mut n = s.split(',').map(|x| x.parse::<u32>());
        Some((n.next()?.ok()?, n.next()?.ok()?))
    };
    s.lines()
        .filter_map(|l| {
            let (head, mut rest) = l.strip_prefix('[')?.split_once(']')?;
            let (start, len) = pair(head)?;
            let mut parts: Vec<(String, u32, u32)> = vec![];
            while !rest.is_empty() {
                let tag = rest.strip_prefix('(').and_then(|r| r.split_once(')')).and_then(|(t, after)| Some((pair(t)?, after)));
                if let Some(((from, len), after)) = tag {
                    parts.push((String::new(), from, from + len));
                    rest = after;
                } else {
                    let c = rest.chars().next()?;
                    parts.last_mut()?.0.push(c); // a bracket that belongs to the words
                    rest = &rest[c.len_utf8()..];
                }
            }
            timed(start, start + len, &parts)
        })
        .collect()
}

/// LRCLIB's word timing, a small YAML file: `lines:` of `text`, `start_ms`, `end_ms` and `words:` of the same.
fn lyricsfile(s: &str) -> Vec<Line> {
    let unquote = |v: &str| {
        let v = v.trim();
        if v.starts_with('"') { serde_json::from_str::<String>(v).unwrap_or_default() } else { v.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')).map_or(v.to_owned(), |v| v.replace("''", "'")) }
    };
    let (mut out, mut section) = (vec![], String::new());
    let mut cur: Option<(u32, u32, Vec<(String, u32, u32)>)> = None;
    for raw in s.lines().filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')) {
        let mut body = raw.trim_start();
        let mut indent = raw.len() - body.len();
        let item = body.starts_with("- ");
        if item {
            body = &body[2..];
            indent += 2;
        }
        let Some((key, val)) = body.split_once(':') else { continue };
        if indent == 0 {
            section = key.to_owned();
        } else if section == "lines" && indent == 2 {
            if item {
                out.extend(cur.take().and_then(|(a, b, w)| timed(a, b, &w)));
                cur = Some((0, 0, vec![]));
            }
            let Some(c) = &mut cur else { continue };
            match key {
                "start_ms" => c.0 = val.trim().parse().unwrap_or(0),
                "end_ms" => c.1 = val.trim().parse().unwrap_or(0),
                _ => {}
            }
        } else if section == "lines" && indent == 4 {
            let Some(c) = &mut cur else { continue };
            if item {
                c.2.push(Default::default());
            }
            let Some(w) = c.2.last_mut() else { continue };
            match key {
                "text" => w.0 = unquote(val),
                "start_ms" => w.1 = val.trim().parse().unwrap_or(0),
                "end_ms" => w.2 = val.trim().parse().unwrap_or(0),
                _ => {}
            }
        }
    }
    out.extend(cur.and_then(|(a, b, w)| timed(a, b, &w)));
    out.sort_by_key(|l: &Line| l.ms);
    out
}

/// `[01:02.34] words` lines. One text may stand at several moments, and `<01:02.50>` before a word gives it a time of its own.
pub fn lrc(s: &str) -> Vec<Line> {
    let time = |s: &str| -> Option<u32> {
        let (m, s) = s.split_once(':')?;
        Some(m.trim().parse::<u32>().ok()? * 60_000 + (s.trim().parse::<f32>().ok().filter(|s| (0.0..60.0).contains(s))? * 1000.0).round() as u32)
    };
    let mut out: Vec<Line> = vec![];
    for l in s.lines() {
        let (mut rest, mut at) = (l.trim_start_matches('\u{feff}').trim(), vec![]);
        while let Some((ms, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')).and_then(|(t, after)| Some((time(t)?, after.trim_start()))) {
            at.push(ms);
            rest = after;
        }
        let mut parts: Vec<(String, u32, u32)> = vec![];
        let mut plain = String::new();
        for (i, piece) in rest.split('<').enumerate() {
            match piece.split_once('>').and_then(|(t, after)| Some((time(t)?, after))) {
                Some((ms, after)) if i > 0 => {
                    if let Some(p) = parts.last_mut() {
                        p.2 = ms;
                    }
                    parts.push((after.to_owned(), ms, 0));
                    plain.push_str(after);
                }
                _ => plain.push_str(&if i > 0 { format!("<{piece}") } else { piece.to_owned() }),
            }
        }
        parts.retain(|p| !p.0.trim().is_empty());
        let words = at.first().and_then(|&ms| timed(ms, parts.last()?.1 + 400, &parts));
        for ms in &at {
            out.push(match &words {
                Some(w) if at.len() == 1 => w.clone(),
                _ => line(*ms, &plain),
            });
        }
    }
    out.sort_by_key(|x| x.ms);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Named;

    #[test]
    fn word_timing_is_read_from_both_sources() {
        let l = yrc("{\"t\":0}\n[1000,900](1000,300,0)Oh(1300,100,0) (1400,500,0)hi (you)\n");
        assert_eq!((l[0].ms, l[0].end, l[0].text.as_str()), (1000, 1900, "Oh hi (you)"));
        assert_eq!(l[0].words, [(1000, 1400, 0, 3), (1400, 1900, 3, 11)]);
        let l = lyricsfile("version: 1\nlines:\n- text: \"ab cd\"\n  start_ms: 100\n  end_ms: 900\n  words:\n  - text: \"a\"\n    start_ms: 100\n  - text: \"b \"\n    start_ms: 200\n  - text: cd\n    start_ms: 400\n");
        assert_eq!((l[0].text.as_str(), l[0].words.clone()), ("ab cd", vec![(100, 400, 0, 3), (400, 900, 3, 5)]));
    }

    #[test]
    fn only_long_pauses_get_dots() {
        let sung = |ms: u32, end: u32| Line { ms, end, text: "la".into(), words: vec![(ms, end, 0, 2)] };
        let at = |l: Vec<Line>| pauses(l, 60_000).iter().filter(|x| x.text == PAUSE).map(|x| (x.ms, x.end)).collect::<Vec<_>>();
        assert_eq!(at(vec![sung(4000, 5000), sung(9000, 10_000), sung(20_000, 21_000)]), [(10_400, 20_000)]);
        // marked by the source: a short one goes, two in a row are one, and nothing follows the last words
        assert_eq!(at(vec![sung(1000, 2000), line(2000, ""), sung(5000, 6000), line(6000, ""), line(9000, ""), sung(30_000, 31_000), line(31_000, "")]), [(6000, 30_000)]);
        assert_eq!(at(vec![]), []);
    }

    #[test]
    fn lines_are_read_and_credits_dropped() {
        let t = Track { title: "Some Song (Remix)".into(), artists: vec![Named { name: "A Band".into(), uri: String::new() }], ms: 90_000, ..Default::default() };
        let l = clean(lrc("[00:00.00] A Band - Some Song\n[00:01.00] Written by: Someone\n[01:02.50] la la\n[00:05.00]\n[00:09.00] music is by my side\n[bad]"), &t);
        let got: Vec<_> = l.iter().map(|x| (x.ms, x.end, x.text.as_str())).collect();
        assert_eq!(got, [(0, 9000, PAUSE), (9000, 62_500, "music is by my side"), (13_280, 62_500, PAUSE), (62_500, 90_000, "la la")]);
        let brackets = |s: &str| clean(vec![line(0, s)], &t)[0].text.clone();
        assert_eq!((brackets("la la（la）"), brackets("\u{6b4c}（la）")), ("la la (la)".into(), "\u{6b4c}（la）".into()));
        assert!(same(&t, "Some Song", "A Band / Other", 91_000) && !same(&t, "Some Song", "A Band", 99_000) && !same(&t, "Other", "A Band", 90_000));
        assert!(same(&t, "Some Song - Remastered", "a band", 88_000) && !same(&t, "So", "A Band", 90_000) && !same(&t, "Some Song", "Band Aid", 90_000));
    }

    #[test]
    fn lrc_files_may_repeat_lines_and_time_words() {
        let l = lrc("[ar:Someone]\n[00:30.00][00:10.50] again\n[00:20.00]<00:20.00>one <00:20.50>two<00:21.00>\n[00:40.00]a < b");
        let got: Vec<_> = l.iter().map(|x| (x.ms, x.text.as_str(), x.words.len())).collect();
        assert_eq!(got, [(10_500, "again", 0), (20_000, "one two", 2), (30_000, "again", 0), (40_000, "a < b", 0)]);
        assert_eq!(l[1].words, [(20_000, 20_500, 0, 4), (20_500, 21_000, 4, 7)]);
    }

    /// Asks the real sources about a few well known songs. Prints no words.
    #[test]
    #[ignore]
    fn the_real_sources() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let http = reqwest::Client::builder().user_agent("Rustify").timeout(std::time::Duration::from_secs(12)).build().unwrap();
        for (title, artist, ms) in [("Umbrella", "Rihanna", 275_986), ("Mr. Brightside", "The Killers", 222_973), ("Take on Me - 2016 Remaster", "a-ha", 225_280)] {
            let t = Track { title: title.into(), artists: vec![Named { name: artist.into(), uri: String::new() }], ms, ..Default::default() };
            let n = |l: Res<Vec<Line>>| l.map(|l| clean(l, &t)).map_or_else(|e| e.to_string(), |l| format!("{} lines, {} timed", l.len(), l.iter().filter(|x| !x.words.is_empty()).count()));
            println!("{title}: LRCLIB {} | NetEase {} | Kugou {}", n(rt.block_on(lrclib(&http, &t))), n(rt.block_on(netease(&http, &t))), n(rt.block_on(kugou(&http, &t))));
        }
    }
}
