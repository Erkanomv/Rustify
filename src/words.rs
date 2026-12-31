//! Lyrics: line by line from Spotify, and word by word from LRCLIB or NetEase when a song has that.
use crate::model::{Line, Track};
use serde_json::Value;

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Word timing first, since it sings along best; otherwise `lines` as they came from Spotify, otherwise LRCLIB's lines.
pub async fn find(http: &reqwest::Client, t: &Track, spotify: Vec<Line>) -> Vec<Line> {
    let lrclib = lrclib(http, t).await.unwrap_or_default();
    let timed = |l: &[Line]| l.iter().any(|x| !x.words.is_empty());
    if timed(&lrclib) {
        return clean(lrclib, t);
    }
    if let Ok(l) = netease(http, t).await
        && timed(&l)
    {
        return clean(l, t);
    }
    clean(if spotify.is_empty() { lrclib } else { spotify }, t)
}

async fn lrclib(http: &reqwest::Client, t: &Track) -> Res<Vec<Line>> {
    let secs = (t.ms / 1000).to_string();
    let artist = t.artists.first().map_or("", |a| a.name.as_str());
    let q = [("track_name", t.title.as_str()), ("artist_name", artist), ("album_name", &t.album.name), ("duration", &secs)];
    let r = http.get("https://lrclib.net/api/get").query(&q).send().await?.error_for_status()?;
    let v: Value = serde_json::from_slice(&r.bytes().await?)?;
    let words = v["lyricsfile"].as_str().map(lyricsfile).unwrap_or_default();
    Ok(if words.is_empty() { lrc(v["syncedLyrics"].as_str().unwrap_or_default()) } else { words })
}

async fn netease(http: &reqwest::Client, t: &Track) -> Res<Vec<Line>> {
    let get = |url: &'static str, q: Vec<(&'static str, String)>| async move {
        let r = http.get(url).query(&q).header("Referer", "https://music.163.com/").send().await?.error_for_status()?;
        Res::Ok(serde_json::from_slice::<Value>(&r.bytes().await?)?)
    };
    let artist = t.artists.first().map_or("", |a| a.name.as_str());
    let found = get("https://music.163.com/api/cloudsearch/pc", vec![("s", format!("{artist} {}", t.title)), ("type", "1".into()), ("limit", "5".into())]).await?;
    for s in found["result"]["songs"].as_array().into_iter().flatten() {
        let artists: Vec<&str> = s["ar"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect();
        if !same(t, s["name"].as_str().unwrap_or_default(), &artists.join(" "), s["dt"].as_i64().unwrap_or(0)) {
            continue;
        }
        let q = [("id", s["id"].to_string()), ("lv", "0".into()), ("yv", "1".into()), ("tv", "0".into()), ("rv", "0".into())];
        let l = yrc(get("https://music.163.com/api/song/lyric/v1", q.to_vec()).await?["yrc"]["lyric"].as_str().unwrap_or_default());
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
    !a.is_empty() && a == b && norm(artists).contains(&artist) && (ms - t.ms as i64).abs() <= 4000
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
    l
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

/// `[01:02.34] words` lines.
pub fn lrc(s: &str) -> Vec<Line> {
    let mut out: Vec<Line> = s
        .lines()
        .filter_map(|l| {
            let (t, words) = l.strip_prefix('[')?.split_once(']')?;
            let (m, s) = t.split_once(':')?;
            Some(line(m.parse::<u32>().ok()? * 60_000 + (s.parse::<f32>().ok()? * 1000.0) as u32, words))
        })
        .collect();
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
    fn lines_are_read_and_credits_dropped() {
        let t = Track { title: "Some Song (Remix)".into(), artists: vec![Named { name: "A Band".into(), uri: String::new() }], ms: 90_000, ..Default::default() };
        let l = clean(lrc("[00:00.00] A Band - Some Song\n[00:01.00] Written by: Someone\n[01:02.50] la la\n[00:05.00]\n[00:09.00] music is by my side\n[bad]"), &t);
        let got: Vec<_> = l.iter().map(|x| (x.ms, x.end, x.text.as_str())).collect();
        assert_eq!(got[0], (5000, 9000, "♪"));
        assert_eq!(*got.last().unwrap(), (62_500, 90_000, "la la"));
        let brackets = |s: &str| clean(vec![line(0, s)], &t)[0].text.clone();
        assert_eq!((brackets("la la（la）"), brackets("\u{6b4c}（la）")), ("la la (la)".into(), "\u{6b4c}（la）".into()));
        assert!(same(&t, "Some Song", "A Band / Other", 91_000) && !same(&t, "Some Song", "A Band", 99_000) && !same(&t, "Other", "A Band", 90_000));
    }
}
