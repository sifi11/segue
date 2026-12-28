//! Finds the neighbours of songs: which service to ask, what to fall back on, and what to remember.

use crate::catalog::listenbrainz::{self, Match};
use crate::catalog::{lastfm, Neighbour};
use crate::http::{Error, Http, Result};
use crate::rank::Seed;
use crate::Song;
use futures::{stream, StreamExt, TryStreamExt};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::Mutex;

/// A song with fewer neighbours than this is obscure.
pub const OBSCURE: usize = 10;
/// Each one takes about two seconds, because ListenBrainz asks for a pause between calls.
const MAX_ARTIST_LOOKUPS: usize = 12;

/// The listening data that neighbours come from. `Http` asks the real services.
pub trait Listening: Sync {
    /// Last.fm's neighbours for a song. Needs the user's key.
    fn lastfm(&self, key: &str, song: &Song) -> impl Future<Output = Result<Vec<Neighbour>>> + Send;
    /// Finds songs on ListenBrainz. The result lines up with `songs`.
    fn look_up(&self, songs: &[Song]) -> impl Future<Output = Result<Vec<Option<Match>>>> + Send;
    /// ListenBrainz's neighbours, by recording id.
    fn similar(&self, recordings: &[String]) -> impl Future<Output = Result<HashMap<String, Vec<Neighbour>>>> + Send;
    /// Popular songs by artists close to this one.
    fn around_artist(&self, artist: &str) -> impl Future<Output = Result<Vec<Neighbour>>> + Send;
}

impl Listening for Http {
    async fn lastfm(&self, key: &str, song: &Song) -> Result<Vec<Neighbour>> {
        lastfm::similar(self, key, song).await
    }

    async fn look_up(&self, songs: &[Song]) -> Result<Vec<Option<Match>>> {
        listenbrainz::look_up(self, songs).await
    }

    async fn similar(&self, recordings: &[String]) -> Result<HashMap<String, Vec<Neighbour>>> {
        listenbrainz::similar(self, recordings).await
    }

    async fn around_artist(&self, artist: &str) -> Result<Vec<Neighbour>> {
        listenbrainz::around_artist(self, artist).await
    }
}

/// Looks up neighbours, and remembers them for as long as the app is open.
pub struct Neighbours<L = Http> {
    listening: L,
    /// By whether there was a Last.fm key, and the song's key.
    known: Mutex<HashMap<(bool, String), Vec<Neighbour>>>,
}

impl<L: Listening> Neighbours<L> {
    pub fn new(listening: L) -> Self {
        Neighbours {
            listening,
            known: Mutex::default(),
        }
    }

    /// The neighbours of each song, in the order given. Uses Last.fm when there is a key, and ListenBrainz for
    /// whatever that leaves obscure.
    pub async fn of(&self, key: Option<&str>, songs: &[Song], progress: impl Fn(String)) -> Result<Vec<Seed>> {
        let has_key = key.is_some();
        let mut lists: Vec<Option<Vec<Neighbour>>> = {
            let known = self.known.lock().await;
            songs.iter().map(|s| known.get(&(has_key, s.key())).cloned()).collect()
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
                    let list = self.listening.lastfm(key, &songs[i]).await?;
                    progress(looked_up(done.fetch_add(1, Ordering::Relaxed) + 1));
                    Ok::<_, Error>((i, list))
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
        // Songs whose answer was cut short. They aren't remembered, so the next search tries them again.
        let mut unfinished = HashSet::new();
        if !thin.is_empty() {
            match self.fill(songs, &thin, &mut lists, progress).await {
                Ok(cut_short) => unfinished = cut_short,
                // With Last.fm results in hand this is only a top-up, so carry on without it.
                Err(_) if has_key && lists.iter().flatten().any(|l| !l.is_empty()) => unfinished.extend(thin),
                Err(e) => return Err(e),
            }
        }

        let mut known = self.known.lock().await;
        Ok(songs
            .iter()
            .zip(lists)
            .enumerate()
            .map(|(i, (song, list))| {
                let neighbours = list.unwrap_or_default();
                if !unfinished.contains(&i) {
                    known.insert((has_key, song.key()), neighbours.clone());
                }
                Seed {
                    song: song.clone(),
                    neighbours,
                }
            })
            .collect())
    }

    /// Tops up the `thin` songs from ListenBrainz. Returns the ones that still need an artist looked around.
    async fn fill(
        &self,
        songs: &[Song],
        thin: &[usize],
        lists: &mut [Option<Vec<Neighbour>>],
        progress: impl Fn(String),
    ) -> Result<HashSet<usize>> {
        let asks: Vec<Song> = thin.iter().map(|&i| songs[i].clone()).collect();
        progress(format!("Asking ListenBrainz about {} songs", asks.len()));
        let hits = self.listening.look_up(&asks).await?;
        let ids: Vec<String> = hits.iter().flatten().map(|m| m.recording.clone()).collect();
        let similar = self.listening.similar(&ids).await?;

        let mut unfinished = HashSet::new();
        // None for an artist whose lookup failed.
        let mut around: HashMap<String, Option<Vec<Neighbour>>> = HashMap::new();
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
                around.insert(artist.clone(), self.listening.around_artist(artist).await.ok());
            }
            match around.get(artist) {
                Some(Some(songs)) => list.extend(songs.iter().cloned()),
                _ => drop(unfinished.insert(i)),
            }
        }
        Ok(unfinished)
    }
}

/// Listening data for tests. ListenBrainz recognizes every song, and uses its key and artist as ids.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    pub struct Fake {
        /// By song key.
        pub lastfm: HashMap<String, Vec<Neighbour>>,
        /// By song key.
        pub similar: HashMap<String, Vec<Neighbour>>,
        /// "ListenBrainz", or an artist that can't be looked around right now.
        pub down: Mutex<Vec<String>>,
        /// Everything asked so far.
        pub asked: Mutex<Vec<String>>,
    }

    impl Fake {
        fn ask(&self, what: String) {
            self.asked.lock().unwrap().push(what);
        }

        fn check(&self, name: &str) -> Result<()> {
            match self.down.lock().unwrap().iter().any(|d| d == name) {
                true => Err(Error::Offline(name.into())),
                false => Ok(()),
            }
        }
    }

    pub fn neighbour(artist: &str, title: &str) -> Neighbour {
        Neighbour {
            song: Song::new(artist, title),
            closeness: 1.0,
            plays: None,
        }
    }

    pub fn many(n: usize) -> Vec<Neighbour> {
        (0..n).map(|i| neighbour(&format!("Other{i}"), "x")).collect()
    }

    impl Listening for Fake {
        async fn lastfm(&self, _key: &str, song: &Song) -> Result<Vec<Neighbour>> {
            self.ask(format!("lastfm {}", song.label()));
            Ok(self.lastfm.get(&song.key()).cloned().unwrap_or_default())
        }

        async fn look_up(&self, songs: &[Song]) -> Result<Vec<Option<Match>>> {
            songs.iter().for_each(|s| self.ask(format!("listenbrainz {}", s.label())));
            self.check("ListenBrainz")?;
            let hit = |s: &Song| Match {
                recording: s.key(),
                artist: Some(s.main_artist().into()),
                song: s.clone(),
            };
            Ok(songs.iter().map(|s| Some(hit(s))).collect())
        }

        async fn similar(&self, recordings: &[String]) -> Result<HashMap<String, Vec<Neighbour>>> {
            Ok(recordings
                .iter()
                .filter_map(|r| Some((r.clone(), self.similar.get(r)?.clone())))
                .collect())
        }

        /// Every artist has 20 songs around them.
        async fn around_artist(&self, artist: &str) -> Result<Vec<Neighbour>> {
            self.ask(format!("around {artist}"));
            self.check(artist)?;
            Ok(many(20))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{many, Fake};
    use super::*;

    fn songs(n: usize) -> Vec<Song> {
        (0..n).map(|i| Song::new(&format!("Band{i}"), "own")).collect()
    }

    /// How many neighbours each song gets.
    async fn counts(n: &Neighbours<Fake>, key: Option<&str>, songs: &[Song]) -> Vec<usize> {
        let found = n.of(key, songs, |_| {}).await.unwrap();
        found.iter().map(|s| s.neighbours.len()).collect()
    }

    fn asked(n: &Neighbours<Fake>) -> Vec<String> {
        std::mem::take(&mut n.listening.asked.lock().unwrap())
    }

    #[tokio::test]
    async fn asks_listenbrainz_only_about_what_lastfm_leaves_obscure() {
        let songs = songs(2);
        let n = Neighbours::new(Fake {
            lastfm: [(songs[0].key(), many(30)), (songs[1].key(), many(2))].into(),
            similar: [(songs[1].key(), many(15))].into(),
            ..Fake::default()
        });
        assert_eq!(counts(&n, Some("k"), &songs).await, [30, 17]);
        assert_eq!(
            asked(&n),
            ["lastfm own by Band0", "lastfm own by Band1", "listenbrainz own by Band1"]
        );
        assert_eq!(counts(&n, Some("k"), &songs).await, [30, 17]);
        assert!(asked(&n).is_empty(), "remembered");
        // Without the key the answers differ, so they are looked up afresh.
        assert_eq!(counts(&n, None, &songs[1..]).await, [15]);
    }

    #[tokio::test]
    async fn tries_an_artist_again_after_a_failure() {
        let songs = songs(2);
        let n = Neighbours::new(Fake::default());
        n.listening.down.lock().unwrap().push("Band0".into());
        assert_eq!(counts(&n, None, &songs).await, [0, 20]);
        n.listening.down.lock().unwrap().clear();
        asked(&n);
        assert_eq!(counts(&n, None, &songs).await, [20, 20]);
        assert_eq!(asked(&n), ["listenbrainz own by Band0", "around Band0"]);
    }

    #[tokio::test]
    async fn reaches_more_obscure_artists_with_each_search() {
        let songs = songs(MAX_ARTIST_LOOKUPS + 3);
        let n = Neighbours::new(Fake::default());
        let empty = |c: Vec<usize>| c.iter().filter(|&&n| n == 0).count();
        assert_eq!(empty(counts(&n, None, &songs).await), 3);
        assert_eq!(empty(counts(&n, None, &songs).await), 0);
    }

    #[tokio::test]
    async fn keeps_what_lastfm_covered_when_listenbrainz_is_down() {
        let songs = songs(2);
        let n = Neighbours::new(Fake {
            lastfm: [(songs[0].key(), many(30))].into(),
            ..Fake::default()
        });
        n.listening.down.lock().unwrap().push("ListenBrainz".into());
        assert_eq!(counts(&n, Some("k"), &songs).await, [30, 0]);
        assert!(n.of(None, &songs, |_| {}).await.is_err(), "nothing to fall back on without a key");
        n.listening.down.lock().unwrap().clear();
        asked(&n);
        assert_eq!(counts(&n, Some("k"), &songs).await, [30, 20]);
        assert_eq!(asked(&n), ["lastfm own by Band1", "listenbrainz own by Band1", "around Band1"]);
    }
}
