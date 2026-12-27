//! Turns pasted text and files into songs.

use crate::catalog::listenbrainz;
use crate::http::Http;
use crate::song::split_artist_title;
use crate::sources::{files, pandora, parse_link, spotify, youtube, Found, Link};
use crate::Song;
use serde::Serialize;
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Import {
    pub songs: Vec<Song>,
    /// Things that went wrong or came through incomplete, ready to show.
    pub notes: Vec<String>,
}

/// Reads links, and lines written as "Artist - Title".
pub async fn read_text(http: &Http, text: &str, progress: impl Fn(String)) -> Import {
    let mut out = Import::default();
    let mut seen = vec![];
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let links: Vec<Link> = line.split_whitespace().filter_map(parse_link).collect();
        if links.is_empty() {
            match split_artist_title(line) {
                Some((a, t)) => {
                    let mut s = Song::new(&a, &t).from("Typed");
                    s.needs_check = true;
                    out.songs.push(s);
                }
                None => out
                    .notes
                    .push(format!("“{line}” isn't a link. To add a song by name, write it as Artist - Title.")),
            }
        }
        for link in links {
            if seen.contains(&link) {
                continue;
            }
            seen.push(link.clone());
            progress(format!("Reading {}", describe(&link)));
            match fetch(http, link).await {
                Ok(f) => {
                    out.songs.extend(f.songs);
                    out.notes.extend(f.note);
                }
                Err(e) => out.notes.push(e.to_string()),
            }
        }
    }
    finish(http, out, progress).await
}

pub async fn read_files(http: &Http, paths: Vec<PathBuf>, progress: impl Fn(String)) -> Import {
    progress("Reading files".into());
    let songs = tokio::task::spawn_blocking(move || files::collect(&paths).iter().map(|p| files::read(p)).collect::<Vec<_>>())
        .await
        .unwrap_or_default();
    let mut out = Import { songs, notes: vec![] };
    if out.songs.is_empty() {
        out.notes.push("There were no audio files in that.".into());
    }
    finish(http, out, progress).await
}

fn describe(link: &Link) -> &'static str {
    match link {
        Link::Spotify { .. } => "Spotify",
        Link::Pandora { .. } => "Pandora",
        Link::YouTubeVideo(_) | Link::YouTubePlaylist(_) => "YouTube",
        _ => "link",
    }
}

async fn fetch(http: &Http, link: Link) -> crate::http::Result<Found> {
    let link = match link {
        Link::Short(url) => {
            let res = crate::http::send("That short link", http.pages.get(url)).await?;
            let landed = res.url().to_string();
            match parse_link(&landed) {
                Some(l @ (Link::Spotify { .. } | Link::Pandora { .. })) => l,
                // Some share links name their target in the page instead of redirecting.
                _ => {
                    let body = res.text().await.unwrap_or_default();
                    body.split(['"', '\'', ' ', '<', '>'])
                        .filter_map(parse_link)
                        .find(|l| matches!(l, Link::Spotify { .. } | Link::Pandora { .. }))
                        .unwrap_or(Link::Unsupported(
                            "That short link doesn't lead to a song, album, artist or playlist.".into(),
                        ))
                }
            }
        }
        l => l,
    };
    match link {
        Link::Spotify { kind, id } => spotify::fetch(http, &kind, &id).await,
        Link::Pandora { url, kind } => pandora::fetch(http, &url, kind).await,
        Link::YouTubeVideo(id) => youtube::fetch_video(http, &id).await,
        Link::YouTubePlaylist(id) => youtube::fetch_playlist(http, &id).await,
        Link::Unsupported(why) => crate::http::told(why),
        Link::Short(_) => crate::http::told("That short link leads to another short link."),
    }
}

/// Confirms guessed names and drops repeats.
async fn finish(http: &Http, mut out: Import, progress: impl Fn(String)) -> Import {
    if out.songs.iter().any(|s| s.needs_check) {
        progress("Matching songs".into());
        confirm(http, &mut out.songs).await;
    }
    let mut seen = HashSet::new();
    out.songs.retain(|s| seen.insert(s.key()));
    out
}

/// Checks guessed songs against ListenBrainz: as written, then swapped ("Title - Artist"), then by search.
/// Whatever can't be confirmed keeps its flag, so the user can fix it.
async fn confirm(http: &Http, songs: &mut [Song]) {
    let unsure: Vec<usize> = (0..songs.len()).filter(|&i| songs[i].needs_check).collect();
    let (named, unnamed): (Vec<usize>, Vec<usize>) = unsure.into_iter().partition(|&i| songs[i].is_usable());

    let mut asks: Vec<Song> = named.iter().map(|&i| songs[i].clone()).collect();
    asks.extend(named.iter().map(|&i| Song::new(&songs[i].title, songs[i].main_artist())));
    let Ok(hits) = listenbrainz::look_up(http, &asks).await else {
        return;
    };
    let mut left = unnamed;
    for (n, &i) in named.iter().enumerate() {
        match hits[n].as_ref().or(hits[n + named.len()].as_ref()) {
            Some(hit) => accept(&mut songs[i], hit.song.clone()),
            None => left.push(i),
        }
    }
    for i in left.into_iter().take(40) {
        let words = format!("{} {}", songs[i].main_artist(), songs[i].title);
        match listenbrainz::search(http, words.trim()).await {
            Ok(Some(hit)) => accept(&mut songs[i], hit),
            Ok(None) => {}
            Err(_) => return,
        }
    }
}

fn accept(song: &mut Song, found: Song) {
    song.title = found.title;
    song.artists = found.artists;
    song.needs_check = false;
}
