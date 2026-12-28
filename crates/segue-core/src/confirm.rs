//! Confirms songs whose title or artist was guessed.

use crate::catalog::listenbrainz::{self, Match};
use crate::http::{Http, Result};
use crate::Song;
use std::future::Future;

/// Searches go one song at a time, so a long import only gets this many.
const MAX_SEARCHES: usize = 40;

/// Where names are checked. `Http` asks ListenBrainz.
pub trait Names: Sync {
    /// Finds songs by artist and title. The result lines up with `songs`.
    fn look_up(&self, songs: &[Song]) -> impl Future<Output = Result<Vec<Option<Match>>>> + Send;
    /// Finds a song from loose words, when there is an unmistakable hit.
    fn search(&self, words: &str) -> impl Future<Output = Result<Option<Song>>> + Send;
}

impl Names for Http {
    async fn look_up(&self, songs: &[Song]) -> Result<Vec<Option<Match>>> {
        listenbrainz::look_up(self, songs).await
    }

    async fn search(&self, words: &str) -> Result<Option<Song>> {
        listenbrainz::search(self, words).await
    }
}

/// Checks the unsure songs: as written, then swapped ("Title - Artist"), then by search.
/// Whatever can't be confirmed stays unsure, so the user can fix it. Other songs are left alone.
pub async fn confirm(names: &impl Names, songs: &mut [Song]) {
    let unsure: Vec<usize> = (0..songs.len()).filter(|&i| songs[i].needs_check).collect();
    let (named, unnamed): (Vec<usize>, Vec<usize>) = unsure.into_iter().partition(|&i| songs[i].is_usable());

    let mut asks: Vec<Song> = named.iter().map(|&i| songs[i].clone()).collect();
    asks.extend(named.iter().map(|&i| Song::new(&songs[i].title, songs[i].main_artist())));
    let Ok(hits) = names.look_up(&asks).await else {
        return;
    };
    let mut left = unnamed;
    for (n, &i) in named.iter().enumerate() {
        match hits[n].as_ref().or(hits[n + named.len()].as_ref()) {
            Some(hit) => accept(&mut songs[i], hit.song.clone()),
            None => left.push(i),
        }
    }
    for i in left.into_iter().take(MAX_SEARCHES) {
        let words = format!("{} {}", songs[i].main_artist(), songs[i].title);
        match names.search(words.trim()).await {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::Error;
    use std::sync::Mutex;

    /// Knows a few songs by exact name. Searching finds them by title.
    #[derive(Default)]
    struct Fake {
        known: Vec<Song>,
        lookups_down: bool,
        searches_down: bool,
        searched: Mutex<Vec<String>>,
    }

    impl Names for Fake {
        async fn look_up(&self, songs: &[Song]) -> Result<Vec<Option<Match>>> {
            if self.lookups_down {
                return Err(Error::Offline("ListenBrainz".into()));
            }
            let find = |s: &Song| self.known.iter().find(|k| k.key() == s.key());
            let hit = |k: &Song| Match {
                recording: k.key(),
                artist: None,
                song: k.clone(),
            };
            Ok(songs.iter().map(|s| find(s).map(hit)).collect())
        }

        async fn search(&self, words: &str) -> Result<Option<Song>> {
            self.searched.lock().unwrap().push(words.into());
            if self.searches_down {
                return Err(Error::Offline("ListenBrainz".into()));
            }
            Ok(self.known.iter().find(|k| words.contains(&k.title)).cloned())
        }
    }

    fn knows(songs: &[(&str, &str)]) -> Fake {
        Fake {
            known: songs.iter().map(|(a, t)| Song::new(a, t)).collect(),
            ..Fake::default()
        }
    }

    fn unsure(artist: &str, title: &str) -> Song {
        let mut s = Song::new(artist, title).from("Typed");
        s.needs_check = true;
        s
    }

    async fn confirmed(names: &Fake, mut songs: Vec<Song>) -> Vec<(String, bool)> {
        confirm(names, &mut songs).await;
        assert!(songs.iter().all(|s| s.origin == "Typed" || !s.needs_check));
        songs.iter().map(|s| (s.label(), s.needs_check)).collect()
    }

    fn sure(label: &str) -> (String, bool) {
        (label.into(), false)
    }

    #[tokio::test]
    async fn takes_the_known_spelling_as_written_or_swapped() {
        let names = knows(&[("Radiohead", "Creep"), ("Blur", "Song 2")]);
        let got = confirmed(&names, vec![unsure("radiohead", "creep"), unsure("Song 2", "Blur")]).await;
        assert_eq!(got, [sure("Creep by Radiohead"), sure("Song 2 by Blur")]);
        assert!(names.searched.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn prefers_the_order_the_user_wrote() {
        let names = knows(&[("Ride", "Taste"), ("Taste", "Ride")]);
        assert_eq!(confirmed(&names, vec![unsure("Taste", "Ride")]).await, [sure("Ride by Taste")]);
    }

    #[tokio::test]
    async fn searches_for_the_rest_and_leaves_strangers_unsure() {
        let names = knows(&[("Duster", "Constellations")]);
        let got = confirmed(&names, vec![unsure("", "Constellations"), unsure("Nobody", "Nothing")]).await;
        assert_eq!(got, [sure("Constellations by Duster"), ("Nothing by Nobody".into(), true)]);
        assert_eq!(*names.searched.lock().unwrap(), ["Constellations", "Nobody Nothing"]);
    }

    #[tokio::test]
    async fn leaves_songs_that_were_never_in_doubt() {
        let names = knows(&[("Radiohead", "Creep")]);
        let got = confirmed(&names, vec![Song::new("radiohead", "creep (live)"), unsure("Radiohead", "Creep")]).await;
        assert_eq!(got, [sure("creep (live) by radiohead"), sure("Creep by Radiohead")]);
    }

    #[tokio::test]
    async fn stops_asking_when_listenbrainz_is_down() {
        let songs = || vec![unsure("Radiohead", "Creep"), unsure("", "One"), unsure("", "Two")];
        let mut names = knows(&[("Radiohead", "Creep")]);
        names.searches_down = true;
        let got = confirmed(&names, songs()).await;
        assert_eq!(
            got.iter().map(|g| g.1).collect::<Vec<_>>(),
            [false, true, true],
            "keeps what it had"
        );
        assert_eq!(*names.searched.lock().unwrap(), ["One"]);

        names.lookups_down = true;
        assert!(confirmed(&names, songs()).await.iter().all(|g| g.1));
        assert_eq!(names.searched.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn limits_searches() {
        let names = knows(&[]);
        confirmed(&names, (0..MAX_SEARCHES + 5).map(|i| unsure("", &format!("Song {i}"))).collect()).await;
        assert_eq!(names.searched.lock().unwrap().len(), MAX_SEARCHES);
    }
}
