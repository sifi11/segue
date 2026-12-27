//! Apple's iTunes previews. Apple lets apps stream these next to a store link and a credit, but not save them,
//! so Segue looks one up only when play is pressed and hands the address straight to the player.

use crate::http::{self, Http, Result};
use crate::song::{artist_key, main_title, normalize, title_key};
use crate::Song;
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub url: String,
    pub store_url: String,
}

pub async fn preview(http: &Http, song: &Song) -> Result<Option<Preview>> {
    let term = format!("{} {}", song.main_artist(), main_title(&song.title));
    let q = [("term", term.as_str()), ("media", "music"), ("entity", "song"), ("limit", "15")];
    let v = http::json("iTunes", http.api.get("https://itunes.apple.com/search").query(&q)).await?;
    Ok(pick(&v, song))
}

fn pick(v: &Value, song: &Song) -> Option<Preview> {
    let want_artist = artist_key(song.main_artist());
    let same = |r: &&Value| {
        r["artistName"].as_str().is_some_and(|a| artist_key(a) == want_artist)
            && r["trackName"].as_str().is_some_and(|t| title_key(t) == title_key(&song.title))
            && r["previewUrl"].as_str().is_some_and(|u| u.starts_with("https://"))
    };
    let rows: Vec<&Value> = v["results"].as_array()?.iter().filter(same).collect();
    // Prefer the plain recording over a live or acoustic one.
    let best = rows
        .iter()
        .find(|r| r["trackName"].as_str().is_some_and(|t| normalize(t) == normalize(&song.title)))
        .or(rows.first())?;
    Some(Preview {
        url: best["previewUrl"].as_str()?.into(),
        store_url: best["trackViewUrl"].as_str()?.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_the_plain_recording_by_the_right_artist() {
        let row = |a: &str, t: &str, n: &str| serde_json::json!({"artistName": a, "trackName": t, "previewUrl": format!("https://p/{n}"), "trackViewUrl": "https://s"});
        let v = serde_json::json!({"results": [row("Cover Band", "Creep", "0"), row("Radiohead", "Creep (Acoustic)", "1"), row("Radiohead", "Creep", "2")]});
        assert_eq!(pick(&v, &Song::new("Radiohead", "Creep")).unwrap().url, "https://p/2");
        assert!(pick(&v, &Song::new("TLC", "Creep")).is_none());
        let v = serde_json::json!({"results": [row("Pink Floyd", "Time (Part 1)", "1"), row("Pink Floyd", "Time, Pt. 2", "2")]});
        assert_eq!(pick(&v, &Song::new("Pink Floyd", "Time (Part 2)")).unwrap().url, "https://p/2");
    }
}
