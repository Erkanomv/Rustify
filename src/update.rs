//! New versions from the project's GitHub page. Only the program itself is replaced; the `data` folder beside it isn't touched.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::Duration;

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Written by the release build, like the answer of GitHub's API. The API itself only answers 60 times an hour per connection.
const LATEST: &str = "https://github.com/Erkanomv/Rustify/releases/latest/download/latest.json";
const FROM: &str = "https://github.com/Erkanomv/Rustify/releases/download/";

/// How much of the download is here, in thousandths.
pub static GOT: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct News {
    pub version: String,
    url: String,
    sha: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// There is a newer version.
    Out,
    Getting,
    /// It's in place and runs from the next start on.
    Ready,
    Failed,
}

impl News {
    /// For the demo and for pictures.
    pub fn made_up(version: &str) -> News {
        News { version: version.into(), ..Default::default() }
    }
}

fn number(v: &str) -> Option<[u32; 3]> {
    let mut n = v.trim_start_matches('v').split('.').map(|p| p.parse().ok());
    Some([n.next()??, n.next()??, n.next()??])
}

/// What GitHub says about the newest release, if it's newer than `have` and complete.
fn read(v: &Value, have: &str) -> Option<News> {
    let tag = v["tag_name"].as_str()?;
    if number(tag)? <= number(have)? {
        return None;
    }
    let a = v["assets"].as_array()?.iter().find(|a| a["name"] == "Rustify.exe")?;
    let (url, sha) = (a["browser_download_url"].as_str()?, a["digest"].as_str()?.strip_prefix("sha256:")?);
    (url.starts_with(FROM) && sha.len() == 64).then(|| News { version: tag.trim_start_matches('v').into(), url: url.into(), sha: sha.to_lowercase() })
}

pub async fn look(http: &reqwest::Client, have: &str) -> Res<Option<News>> {
    let r = http.get(LATEST).send().await?;
    if r.status() == http::StatusCode::NOT_FOUND {
        return Ok(None); // no release yet
    }
    Ok(read(&serde_json::from_slice(&r.error_for_status()?.bytes().await?)?, have))
}

/// Downloads it, makes sure it is what GitHub lists, and puts it where the running program is.
pub async fn install(http: &reqwest::Client, n: &News) -> Res<()> {
    GOT.store(0, Relaxed);
    let mut r = http.get(&n.url).timeout(Duration::from_secs(600)).send().await?.error_for_status()?;
    let all = r.content_length().unwrap_or(14 << 20).max(1);
    let mut b = Vec::new();
    while let Some(c) = r.chunk().await? {
        b.extend_from_slice(&c);
        GOT.store((b.len() as u64 * 1000 / all).min(1000) as u32, Relaxed);
    }
    let exe = std::env::current_exe()?;
    let sha = n.sha.clone();
    tokio::task::spawn_blocking(move || put(&exe, &b, &sha)).await?
}

fn beside(exe: &Path, what: &str) -> PathBuf {
    exe.with_extension(what)
}

/// Windows lets a running program be renamed, but not overwritten.
fn put(exe: &Path, b: &[u8], sha: &str) -> Res<()> {
    let is: String = Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect();
    if is != sha || !b.starts_with(b"MZ") {
        return Err("the download isn't the released file".into());
    }
    let (new, old) = (beside(exe, "new"), beside(exe, "old"));
    std::fs::write(&new, b)?;
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old)?;
    if let Err(e) = std::fs::rename(&new, exe) {
        std::fs::rename(&old, exe)?; // back to how it was
        return Err(e.into());
    }
    Ok(())
}

/// Removes what the last update left behind.
pub fn tidy() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(beside(&exe, "old"));
        let _ = std::fs::remove_file(beside(&exe, "new"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_newer_complete_releases_count() {
        let rel = |tag: &str, url: &str| json!({"tag_name": tag, "assets": [{"name": "Rustify.exe", "digest": format!("sha256:{}", "A".repeat(64)), "browser_download_url": url}]});
        let ok = format!("{FROM}v0.10.0/Rustify.exe");
        assert_eq!(read(&rel("v0.10.0", &ok), "0.9.1").unwrap().version, "0.10.0");
        assert!(read(&rel("v0.9.1", &ok), "0.9.1").is_none() && read(&rel("v0.9.0", &ok), "0.9.1").is_none());
        assert!(read(&rel("v0.10.0", "https://example.com/Rustify.exe"), "0.9.1").is_none());
        assert!(read(&json!({"tag_name": "v1.0.0", "assets": []}), "0.9.1").is_none() && read(&json!({}), "0.9.1").is_none());
    }

    /// Asks the real GitHub page, as an older version would.
    #[tokio::test]
    #[ignore]
    async fn the_released_version_is_found() {
        let n = look(&reqwest::Client::new(), "0.0.1").await.unwrap().expect("no release found");
        println!("found {}", n.version);
        let b = reqwest::get(&n.url).await.unwrap().bytes().await.unwrap();
        let is: String = Sha256::digest(&b).iter().map(|x| format!("{x:02x}")).collect();
        assert_eq!(is, n.sha);
    }

    #[test]
    fn the_program_is_swapped_and_the_data_stays() {
        let d = std::env::temp_dir().join(format!("rustify-update-{}", std::process::id()));
        std::fs::create_dir_all(d.join("data")).unwrap();
        let exe = d.join("Rustify.exe");
        std::fs::write(&exe, "MZ one").unwrap();
        std::fs::write(d.join("data").join("settings.json"), "mine").unwrap();
        let sha: String = Sha256::digest(b"MZ two").iter().map(|x| format!("{x:02x}")).collect();
        assert!(put(&exe, b"MZ bad", &sha).is_err() && std::fs::read(&exe).unwrap() == b"MZ one");
        put(&exe, b"MZ two", &sha).unwrap();
        assert_eq!((std::fs::read(&exe).unwrap(), std::fs::read(d.join("Rustify.old")).unwrap()), (b"MZ two".to_vec(), b"MZ one".to_vec()));
        assert_eq!(std::fs::read_to_string(d.join("data").join("settings.json")).unwrap(), "mine");
        std::fs::remove_dir_all(d).unwrap();
    }
}
