//! Gathers neighbours for every seed, then ranks them.

use crate::catalog::{lastfm, listenbrainz, Neighbour};
use crate::http::{Http, Result};
use crate::rank::{rank, Options, Seed, Suggestion};
use crate::Song;
use futures::{stream, StreamExt, TryStreamExt};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::Mutex;

/// A song with fewer neighbours than this is obscure.
pub const OBSCURE: usize = 10;
/// Longer playlists are sampled evenly, which keeps a search to about a minute.
const MAX_SEEDS: usize = 150;
const MAX_ARTIST_LOOKUPS: usize = 12;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub songs: Vec<Song>,
    pub liked: Vec<Song>,
    pub disliked: Vec<Song>,
    /// Suggested before, so not wanted again.
    pub shown: Vec<Song>,
    pub count: usize,
    pub adventure: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub suggestions: Vec<Suggestion>,
    /// Songs with too little listening data to lead anywhere.
    pub obscure: Vec<String>,
    /// How many songs the search started from, when it couldn't use them all.
    pub sampled: Option<usize>,
}

/// Neighbours already looked up. Kept in memory only, for as long as the app is open.
#[derive(Default)]
pub struct Cache(Mutex<HashMap<(bool, String), Vec<Neighbour>>>);

pub async fn suggest(http: &Http, cache: &Cache, key: Option<&str>, req: Request, progress: impl Fn(String)) -> Result<Outcome> {
    let mut seen = HashSet::new();
    let mut unique = |songs: &[Song]| -> Vec<Song> { songs.iter().filter(|s| s.is_usable() && seen.insert(s.key())).cloned().collect() };
    let liked = unique(&req.liked);
    let mine = unique(&req.songs);
    let disliked = unique(&req.disliked);
    let exclude: HashSet<String> = req.shown.iter().chain(&req.songs).chain(&req.disliked).map(Song::key).collect();

    let room = MAX_SEEDS.saturating_sub(liked.len()).max(1);
    let sampled = (mine.len() > room).then_some(room + liked.len());
    let mut seeds: Vec<Song> = if sampled.is_some() {
        (0..room).map(|i| mine[i * mine.len() / room].clone()).collect()
    } else {
        mine
    };
    seeds.extend(liked);

    let split = seeds.len();
    let all: Vec<Song> = seeds.into_iter().chain(disliked.into_iter().rev().take(30)).collect();
    let mut found = neighbours(http, cache, key, &all, progress).await?;
    let away = found.split_off(split);

    let obscure = found
        .iter()
        .filter(|s| s.neighbours.len() < OBSCURE)
        .map(|s| s.song.label())
        .collect();
    let opts = Options {
        count: req.count.clamp(1, 100),
        adventure: req.adventure,
        exclude: &exclude,
    };
    Ok(Outcome {
        suggestions: rank(&found, &away, &opts),
        obscure,
        sampled,
    })
}

async fn neighbours(http: &Http, cache: &Cache, key: Option<&str>, songs: &[Song], progress: impl Fn(String)) -> Result<Vec<Seed>> {
    let has_key = key.is_some();
    let mut lists: Vec<Option<Vec<Neighbour>>> = {
        let c = cache.0.lock().await;
        songs.iter().map(|s| c.get(&(has_key, s.key())).cloned()).collect()
    };
    let todo: Vec<usize> = (0..songs.len()).filter(|&i| lists[i].is_none()).collect();
    let total = todo.len();
    let looked_up = |n: usize| format!("Looked up {n} of {total} songs");
    let (progress, looked_up) = (&progress, &looked_up);
    if total > 0 {
        progress(looked_up(0));
    }

    if let Some(key) = key {
        let done = AtomicUsize::new(0);
        let done = &done;
        let got: Vec<(usize, Vec<Neighbour>)> = stream::iter(todo.clone())
            .map(|i| async move {
                let list = lastfm::similar(http, key, &songs[i]).await?;
                progress(looked_up(done.fetch_add(1, Ordering::Relaxed) + 1));
                Ok::<_, crate::http::Error>((i, list))
            })
            .buffer_unordered(4)
            .try_collect()
            .await?;
        got.into_iter().for_each(|(i, l)| lists[i] = Some(l));
    }

    // Open listening data fills in whatever Last.fm didn't cover, or everything when there's no key.
    let thin: Vec<usize> = todo
        .iter()
        .copied()
        .filter(|&i| lists[i].as_ref().is_none_or(|l| l.len() < OBSCURE))
        .collect();
    let mut complete = true;
    if !thin.is_empty() {
        match fill(http, songs, &thin, &mut lists, progress).await {
            Ok(()) => {}
            // With Last.fm results in hand this is only a top-up, so carry on without it.
            Err(_) if has_key && lists.iter().flatten().any(|l| !l.is_empty()) => complete = false,
            Err(e) => return Err(e),
        }
    }

    let mut c = cache.0.lock().await;
    Ok(songs
        .iter()
        .zip(lists)
        .map(|(song, list)| {
            let neighbours = list.unwrap_or_default();
            if complete {
                c.insert((has_key, song.key()), neighbours.clone());
            }
            Seed {
                song: song.clone(),
                neighbours,
            }
        })
        .collect())
}

async fn fill(http: &Http, songs: &[Song], thin: &[usize], lists: &mut [Option<Vec<Neighbour>>], progress: impl Fn(String)) -> Result<()> {
    let asks: Vec<Song> = thin.iter().map(|&i| songs[i].clone()).collect();
    progress(format!("Asking ListenBrainz about {} songs", asks.len()));
    let hits = listenbrainz::look_up(http, &asks).await?;
    let ids: Vec<String> = hits.iter().flatten().map(|m| m.recording.clone()).collect();
    let similar = listenbrainz::similar(http, &ids).await?;

    let mut around: HashMap<String, Vec<Neighbour>> = HashMap::new();
    for (&i, hit) in thin.iter().zip(&hits) {
        let list = lists[i].get_or_insert_default();
        let Some(hit) = hit else { continue };
        list.extend(similar.get(&hit.recording).into_iter().flatten().cloned());
        let Some(artist) = hit.artist.as_ref().filter(|_| list.len() < OBSCURE) else {
            continue;
        };
        if !around.contains_key(artist) && around.len() < MAX_ARTIST_LOOKUPS {
            progress(format!("Looking around {}", hit.song.main_artist()));
            // One artist failing shouldn't lose the rest of the search.
            around.insert(artist.clone(), listenbrainz::around_artist(http, artist).await.unwrap_or_default());
        }
        list.extend(around.get(artist).into_iter().flatten().cloned());
    }
    Ok(())
}
