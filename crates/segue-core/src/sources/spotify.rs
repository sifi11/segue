//! Spotify's public embed pages carry the song list without a login. They stop at 100 songs.

use super::{Found, Link};
use crate::http::{self, told, Http, Result};
use crate::Song;
use serde_json::Value;

pub const KINDS: [&str; 4] = ["track", "album", "playlist", "artist"];
const LIMIT: usize = 100;

pub fn link(kind: &str, id: &str) -> Link {
    if KINDS.contains(&kind) && id.len() == 22 && id.chars().all(|c| c.is_ascii_alphanumeric()) {
        Link::Spotify {
            kind: kind.into(),
            id: id.into(),
        }
    } else {
        Link::Unsupported("That Spotify link isn't a song, album, playlist or artist.".into())
    }
}

pub async fn fetch(http: &Http, kind: &str, id: &str) -> Result<Found> {
    let html = http::text("Spotify", http.pages.get(format!("https://open.spotify.com/embed/{kind}/{id}"))).await?;
    match parse(&html) {
        Some(f) if !f.songs.is_empty() => Ok(f),
        _ => told(format!("Spotify didn't share that {kind}. It may be private, empty or removed.")),
    }
}

pub fn parse(html: &str) -> Option<Found> {
    let data = http::json_after(html, r#"<script id="__NEXT_DATA__" type="application/json">"#)?;
    let entity = data.pointer("/props/pageProps/state/data/entity")?;
    let name = entity["name"].as_str().unwrap_or("That playlist");

    if entity["type"] == "track" {
        let artists = entity["artists"]
            .as_array()?
            .iter()
            .filter_map(|a| Some(a["name"].as_str()?.to_string()))
            .collect();
        return Some(Found {
            songs: vec![song(entity["title"].as_str().unwrap_or(name), artists)],
            note: None,
        });
    }
    let songs: Vec<Song> = entity["trackList"].as_array()?.iter().filter_map(row).collect();
    let note = (songs.len() >= LIMIT).then(|| {
        format!("Spotify only shares the first {LIMIT} songs of a playlist, so “{name}” may be missing some. To add the rest, paste their song links.")
    });
    Some(Found { songs, note })
}

fn row(t: &Value) -> Option<Song> {
    if t["entityType"].as_str().is_some_and(|k| k != "track") {
        return None;
    }
    // Artists are joined with a comma and a no-break space, which keeps "Tyler, The Creator" whole.
    let artists = t["subtitle"]
        .as_str()?
        .split(",\u{a0}")
        .map(|a| a.replace('\u{a0}', " ").trim().to_string())
        .filter(|a| !a.is_empty())
        .collect();
    Some(song(t["title"].as_str()?, artists))
}

fn song(title: &str, artists: Vec<String>) -> Song {
    Song {
        title: title.trim().into(),
        artists,
        origin: "Spotify".into(),
        needs_check: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(entity: &str) -> String {
        format!(
            r#"<html><script id="__NEXT_DATA__" type="application/json">{{"props":{{"pageProps":{{"state":{{"data":{{"entity":{entity}}}}}}}}}}}</script></html>"#
        )
    }

    #[test]
    fn reads_a_playlist() {
        let f = parse(&page("{\"type\":\"playlist\",\"name\":\"Mix\",\"trackList\":[{\"title\":\"BbY WOW\",\"subtitle\":\"KAROL G,\u{a0}Judeline\",\"entityType\":\"track\"},{\"title\":\"EARFQUAKE\",\"subtitle\":\"Tyler, The Creator\",\"entityType\":\"track\"},{\"title\":\"A podcast\",\"subtitle\":\"Host\",\"entityType\":\"episode\"}]}")).unwrap();
        assert_eq!(f.songs.len(), 2);
        assert_eq!(f.songs[0].artists, ["KAROL G", "Judeline"]);
        assert_eq!(f.songs[1].artists, ["Tyler, The Creator"]);
        assert!(f.note.is_none());
    }

    #[test]
    fn reads_one_song_and_flags_cut_off_lists() {
        let f = parse(&page(
            r#"{"type":"track","name":"Creep","title":"Creep","artists":[{"name":"Radiohead"}]}"#,
        ))
        .unwrap();
        assert_eq!(f.songs[0].key(), "radiohead|creep");
        let rows = vec![r#"{"title":"T","subtitle":"A"}"#; 100].join(",");
        assert!(
            parse(&page(&format!(r#"{{"type":"playlist","name":"Long","trackList":[{rows}]}}"#)))
                .unwrap()
                .note
                .is_some()
        );
        assert!(parse("<html>sign in</html>").is_none());
    }
}
