//! Chooses the seeds for a search, then ranks their neighbours.

use crate::http::Result;
use crate::neighbours::{Listening, Neighbours, OBSCURE};
use crate::rank::{rank, Options, Suggestion};
use crate::song::artist_key;
use crate::Song;
use std::collections::HashSet;

/// Longer playlists are sampled evenly, which keeps a search to about a minute.
const MAX_SEEDS: usize = 150;

#[derive(Debug)]
pub struct Request {
    pub songs: Vec<Song>,
    pub liked: Vec<Song>,
    pub disliked: Vec<Song>,
    /// Suggested before, so not wanted again.
    pub shown: Vec<Song>,
    pub count: usize,
    pub adventure: f64,
}

#[derive(Debug)]
pub struct Outcome {
    pub suggestions: Vec<Suggestion>,
    /// Songs with too little listening data to lead anywhere.
    pub obscure: Vec<String>,
    /// How many songs the search started from, when it couldn't use them all.
    pub sampled: Option<usize>,
}

pub async fn suggest<L: Listening>(
    neighbours: &Neighbours<L>,
    key: Option<&str>,
    req: Request,
    progress: impl Fn(String),
) -> Result<Outcome> {
    let mut seen = HashSet::new();
    let mut unique = |songs: &[Song]| -> Vec<Song> { songs.iter().filter(|s| s.is_usable() && seen.insert(s.key())).cloned().collect() };
    let liked = unique(&req.liked);
    let mine = unique(&req.songs);
    let disliked = unique(&req.disliked);
    let exclude: HashSet<String> = req.shown.iter().chain(&req.songs).chain(&req.disliked).map(Song::key).collect();

    let known_artists = req.songs.iter().map(|s| artist_key(s.main_artist())).collect();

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
    let mut found = neighbours.of(key, &all, progress).await?;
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
        known_artists: &known_artists,
    };
    Ok(Outcome {
        suggestions: rank(&found, &away, &opts),
        obscure,
        sampled,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::neighbours::fake::{neighbour, Fake};

    #[tokio::test]
    async fn known_artists_are_the_ones_in_the_playlist() {
        let songs: Vec<Song> = (0..200).map(|i| Song::new(&format!("Band{i}"), "own")).collect();
        let liked = Song::new("Liked", "own");
        // Band3 is one of the songs that sampling leaves out.
        let near = vec![neighbour("Band3", "new"), neighbour("Liked", "new")];
        let neighbours = Neighbours::new(Fake {
            similar: [(songs[0].key(), near)].into(),
            ..Fake::default()
        });
        let req = Request {
            songs,
            liked: vec![liked],
            disliked: vec![],
            shown: vec![],
            count: 100,
            adventure: 0.0,
        };
        let out = suggest(&neighbours, None, req, |_| {}).await.unwrap();
        assert_eq!(out.sampled, Some(150));
        let known = |artist: &str| {
            out.suggestions
                .iter()
                .find(|s| s.song.main_artist() == artist)
                .unwrap()
                .known_artist
        };
        assert!(known("Band3"));
        assert!(!known("Liked"));
    }
}
