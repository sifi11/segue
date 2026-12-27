//! Pandora's public web pages carry the catalog data they were rendered from. US only.

use super::{Found, Link};
use crate::http::{self, told, Http, Result};
use crate::Song;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Track,
    Album,
    Artist,
    Playlist,
}

pub fn link(path: &[&str]) -> Link {
    let safe = |s: &str| s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.~%:".contains(c)) && s != "..";
    let last = path.last().copied().unwrap_or("");
    let kind = match (path.first().copied(), last.get(..2)) {
        (Some("playlist"), Some("PL")) => Some(Kind::Playlist),
        (Some("artist"), Some("TR")) => Some(Kind::Track),
        (Some("artist"), Some("AL")) => Some(Kind::Album),
        (Some("artist"), Some("AR")) => Some(Kind::Artist),
        _ => None,
    };
    match kind {
        Some(kind) if path.iter().all(|s| safe(s)) => Link::Pandora {
            url: format!("https://www.pandora.com/{}", path.join("/")),
            kind,
        },
        _ if path.first() == Some(&"station") => {
            Link::Unsupported("Pandora stations have no fixed song list to read. Use a playlist, album, artist or song link.".into())
        }
        _ => Link::Unsupported("That Pandora link isn't a song, album, artist or playlist.".into()),
    }
}

pub async fn fetch(http: &Http, url: &str, kind: Kind) -> Result<Found> {
    let html = http::text("Pandora", http.pages.get(url)).await?;
    match parse(&html, kind) {
        Some(f) if !f.songs.is_empty() => Ok(f),
        _ => told("Pandora didn't share that link's songs. It may be private or removed, and Pandora only works in the US."),
    }
}

pub fn parse(html: &str, kind: Kind) -> Option<Found> {
    let store = http::json_after(html, "window._store =")?;
    let shared = &store["v4/catalog/annotateObjects"][0];

    if kind == Kind::Playlist {
        let list = &store["v7/playlists/getTracks"][0];
        let rows = list["tracks"].as_array()?;
        let songs: Vec<Song> = rows
            .iter()
            .filter_map(|r| r["trackPandoraId"].as_str().or(r["pandoraId"].as_str()))
            .filter_map(|id| song(&list["annotations"][id]).or_else(|| song(&shared[id])))
            .collect();
        let total = list["totalTracks"].as_u64().unwrap_or(0) as usize;
        let note = (total > songs.len()).then(|| {
            format!(
                "Pandora shared {} of the {total} songs in “{}”.",
                songs.len(),
                list["name"].as_str().unwrap_or("that playlist")
            )
        });
        return Some(Found { songs, note });
    }

    let details = &store["v4/catalog/getDetails"][0];
    let note_of = |id: &str| {
        let own = &details["annotations"][id];
        if own.is_null() {
            shared[id].clone()
        } else {
            own.clone()
        }
    };
    let ids: Vec<String> = match kind {
        Kind::Track => vec![details["trackDetails"]["pandoraId"].as_str()?.into()],
        Kind::Album => strings(&note_of(details["albumDetails"]["pandoraId"].as_str()?)["tracks"]),
        _ => strings(&details["artistDetails"]["topTracks"]),
    };
    Some(Found {
        songs: ids.iter().filter_map(|id| song(&note_of(id))).collect(),
        note: None,
    })
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| Some(x.as_str()?.to_string()))
        .collect()
}

fn song(v: &Value) -> Option<Song> {
    if v["type"].as_str().is_some_and(|t| t != "TR") {
        return None;
    }
    Some(Song::new(v["artistName"].as_str()?, v["name"].as_str()?).from("Pandora"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_playlist_and_notes_missing_songs() {
        let html = r#"<script>window._store = {"v4/catalog/annotateObjects":[{"TR:1":{"type":"TR","name":"One","artistName":"A"}}],
          "v7/playlists/getTracks":[{"name":"Mix","totalTracks":3,"tracks":[{"trackPandoraId":"TR:1"},{"trackPandoraId":"TR:2"}],"annotations":{"TR:2":{"type":"TR","name":"Two; {x}","artistName":"B"}}}]};</script>"#;
        let f = parse(html, Kind::Playlist).unwrap();
        assert_eq!(f.songs.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["One", "Two; {x}"]);
        assert!(f.note.unwrap().contains("2 of the 3"));
    }

    #[test]
    fn reads_an_artist() {
        let html = r#"window._store = {"v4/catalog/getDetails":[{"artistDetails":{"topTracks":["TR:1"]},"annotations":{"TR:1":{"type":"TR","name":"Snooze","artistName":"SZA"}}}]}"#;
        assert_eq!(parse(html, Kind::Artist).unwrap().songs[0].key(), "sza|snooze");
    }
}
