//! The user's playlists and every rule for changing them. Nothing here touches the disk or the network: jobs that
//! do, such as an import or a search, hand their results to `add` and `take`.

use crate::import::Import;
use crate::rank::Suggestion;
use crate::suggest::{Outcome, Request};
use crate::Song;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Names a playlist, or a song or suggestion within one. Given out when the app loads, and never saved.
pub type Id = u32;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Rating {
    Up,
    Down,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ListedSong {
    #[serde(skip)]
    id: Id,
    #[serde(flatten)]
    song: Song,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ListedSuggestion {
    #[serde(skip)]
    id: Id,
    #[serde(flatten)]
    suggestion: Suggestion,
    /// Saved as "vote" up to version 0.1.1.
    #[serde(default, alias = "vote", skip_serializing_if = "Option::is_none")]
    rating: Option<Rating>,
}

/// Serializes to its saved form. The page gets a `View` instead.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Playlist {
    #[serde(skip)]
    id: Id,
    #[serde(skip)]
    last_id: Id,
    name: String,
    songs: Vec<ListedSong>,
    /// Newest first.
    suggestions: Vec<ListedSuggestion>,
    /// Turned down before, kept so they never come back.
    disliked: Vec<Song>,
    count: usize,
    adventure: f64,
}

impl Default for Playlist {
    fn default() -> Self {
        Playlist {
            id: 0,
            last_id: 0,
            name: String::new(),
            songs: vec![],
            suggestions: vec![],
            disliked: vec![],
            count: 20,
            adventure: 0.25,
        }
    }
}

/// Something the user did to a playlist.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Change {
    Name {
        name: String,
    },
    Count {
        count: usize,
    },
    Adventure {
        adventure: f64,
    },
    EditSong {
        id: Id,
        title: String,
        artist: String,
    },
    RemoveSong {
        id: Id,
    },
    /// Giving the same rating again takes it back.
    Rate {
        id: Id,
        rating: Rating,
    },
}

/// What the page needs to draw a playlist.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub id: Id,
    pub name: String,
    pub songs: Vec<SongView>,
    pub suggestions: Vec<SuggestionView>,
    pub count: usize,
    pub adventure: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SongView {
    pub id: Id,
    #[serde(flatten)]
    pub song: Song,
    /// Has both a title and an artist, so a search can use it.
    pub usable: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestionView {
    pub id: Id,
    #[serde(flatten)]
    pub suggestion: Suggestion,
    pub rating: Option<Rating>,
}

impl Playlist {
    /// Adds the songs this playlist doesn't have yet. Returns what to tell the user.
    pub fn add(&mut self, import: Import) -> Vec<String> {
        let mut have: HashSet<String> = self.songs.iter().map(|s| s.song.key()).collect();
        let (mut added, mut skipped) = (0, 0);
        for song in import.songs {
            if have.insert(song.key()) {
                let id = self.next_id();
                self.songs.push(ListedSong { id, song });
                added += 1;
            } else {
                skipped += 1;
            }
        }
        let mut notes = import.notes;
        match (added, skipped) {
            (_, 0) => {}
            (0, _) => notes.push("Those songs are already in this playlist.".into()),
            (_, n) => notes.push(format!(
                "Skipped {n} {} this playlist already has. Other versions of a song count as the same one.",
                if n == 1 { "song" } else { "songs" }
            )),
        }
        notes
    }

    pub fn change(&mut self, change: Change) {
        match change {
            Change::Name { name } => self.name = name.trim().into(),
            Change::Count { count } => self.count = count.clamp(1, 100),
            Change::Adventure { adventure } => self.adventure = adventure.clamp(0.0, 1.0),
            Change::EditSong { id, title, artist } => {
                if let Some(s) = self.songs.iter_mut().find(|s| s.id == id) {
                    s.song.title = title.trim().into();
                    // The form shows all artists as one line. Left as it was, they stay separate.
                    if artist.trim() != s.song.artists.join(", ") {
                        s.song.artists = Some(artist.trim().to_string()).filter(|a| !a.is_empty()).into_iter().collect();
                    }
                    s.song.needs_check = false;
                }
            }
            Change::RemoveSong { id } => self.songs.retain(|s| s.id != id),
            Change::Rate { id, rating } => {
                if let Some(s) = self.suggestions.iter_mut().find(|s| s.id == id) {
                    s.rating = (s.rating != Some(rating)).then_some(rating);
                    let song = &s.suggestion.song;
                    self.disliked.retain(|d| d.key() != song.key());
                    if s.rating == Some(Rating::Down) {
                        self.disliked.push(song.clone());
                    }
                }
            }
        }
    }

    /// What to search for next. Hand the outcome to `take`.
    pub fn request(&self) -> Request {
        let shown = || self.suggestions.iter().map(|s| s.suggestion.song.clone());
        let liked = self.suggestions.iter().filter(|s| s.rating == Some(Rating::Up));
        Request {
            songs: self.songs.iter().map(|s| s.song.clone()).collect(),
            liked: liked.map(|s| s.suggestion.song.clone()).collect(),
            disliked: self.disliked.clone(),
            shown: shown().collect(),
            count: self.count,
            adventure: self.adventure,
        }
    }

    /// Puts new suggestions on top, and drops the ones turned down. Returns what to tell the user.
    pub fn take(&mut self, outcome: Outcome) -> Vec<String> {
        let mut notes = vec![];
        if !outcome.suggestions.is_empty() {
            let fresh: Vec<ListedSuggestion> = outcome
                .suggestions
                .into_iter()
                .map(|suggestion| ListedSuggestion {
                    id: self.next_id(),
                    suggestion,
                    rating: None,
                })
                .collect();
            self.suggestions.retain(|s| s.rating != Some(Rating::Down));
            self.suggestions.splice(0..0, fresh);
        } else if self.suggestions.is_empty() {
            notes.push("Nothing turned up for these songs. Add a few more and try again.".into());
        } else {
            notes.push("Nothing new turned up. Add more songs, or move the slider towards adventurous.".into());
        }
        if let Some(n) = outcome.sampled {
            notes.push(format!(
                "This is a long playlist, so the search used {n} songs spread evenly across it."
            ));
        }
        match outcome.obscure.len() {
            0 => {}
            1 => notes.push("1 of your songs has too few logged plays to go on, so it had less say in these picks.".into()),
            n => notes.push(format!(
                "{n} of your songs have too few logged plays to go on, so they had less say in these picks."
            )),
        }
        notes
    }

    pub fn view(&self) -> View {
        View {
            id: self.id,
            name: self.name.clone(),
            songs: self
                .songs
                .iter()
                .map(|s| SongView {
                    id: s.id,
                    song: s.song.clone(),
                    usable: s.song.is_usable(),
                })
                .collect(),
            suggestions: self
                .suggestions
                .iter()
                .map(|s| SuggestionView {
                    id: s.id,
                    suggestion: s.suggestion.clone(),
                    rating: s.rating,
                })
                .collect(),
            count: self.count,
            adventure: self.adventure,
        }
    }

    fn is_blank(&self) -> bool {
        self.songs.is_empty() && self.name.is_empty()
    }

    fn next_id(&mut self) -> Id {
        self.last_id += 1;
        self.last_id
    }

    fn give_ids(&mut self) {
        let mut next = self.last_id;
        let ids = self
            .songs
            .iter_mut()
            .map(|s| &mut s.id)
            .chain(self.suggestions.iter_mut().map(|s| &mut s.id));
        for id in ids {
            next += 1;
            *id = next;
        }
        self.last_id = next;
    }
}

/// All the user's playlists. There is always at least one, even if it is blank.
#[derive(Debug)]
pub struct Playlists {
    all: Vec<Playlist>,
    last_id: Id,
}

impl Playlists {
    pub fn new(saved: Vec<Playlist>) -> Self {
        let mut out = Playlists { all: vec![], last_id: 0 };
        for mut playlist in saved {
            playlist.give_ids();
            out.push(playlist);
        }
        if out.all.is_empty() {
            out.push(Playlist::default());
        }
        out
    }

    /// The playlists worth saving, which leaves out blank ones.
    pub fn saved(&self) -> Vec<&Playlist> {
        self.all.iter().filter(|p| !p.is_blank()).collect()
    }

    pub fn views(&self) -> Vec<View> {
        self.all.iter().map(Playlist::view).collect()
    }

    /// None when the playlist has been deleted, perhaps while a job was running for it.
    pub fn get(&mut self, id: Id) -> Option<&mut Playlist> {
        self.all.iter_mut().find(|p| p.id == id)
    }

    /// A blank playlist to fill in: the one already waiting, or a new one.
    pub fn blank(&mut self) -> &Playlist {
        let at = self.all.iter().position(Playlist::is_blank).unwrap_or_else(|| {
            self.push(Playlist::default());
            self.all.len() - 1
        });
        &self.all[at]
    }

    pub fn delete(&mut self, id: Id) {
        self.all.retain(|p| p.id != id);
        if self.all.is_empty() {
            self.push(Playlist::default());
        }
    }

    fn push(&mut self, mut playlist: Playlist) {
        self.last_id += 1;
        playlist.id = self.last_id;
        self.all.push(playlist);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn import(songs: &[(&str, &str)]) -> Import {
        Import {
            songs: songs.iter().map(|(a, t)| Song::new(a, t)).collect(),
            notes: vec![],
        }
    }

    fn outcome(songs: &[(&str, &str)]) -> Outcome {
        Outcome {
            suggestions: songs
                .iter()
                .map(|(a, t)| Suggestion {
                    song: Song::new(a, t),
                    because: vec!["Creep by Radiohead".into()],
                    known_artist: false,
                })
                .collect(),
            obscure: vec![],
            sampled: None,
        }
    }

    fn titles(p: &Playlist) -> Vec<String> {
        p.view().songs.into_iter().map(|s| s.song.title).collect()
    }

    fn suggested(p: &Playlist) -> Vec<(String, Option<Rating>)> {
        p.view()
            .suggestions
            .into_iter()
            .map(|s| (s.suggestion.song.title, s.rating))
            .collect()
    }

    fn rate(p: &mut Playlist, title: &str, rating: Rating) {
        let id = p.view().suggestions.iter().find(|s| s.suggestion.song.title == title).unwrap().id;
        p.change(Change::Rate { id, rating });
    }

    #[test]
    fn adds_each_song_once() {
        let mut p = Playlist::default();
        assert!(p.add(import(&[("Radiohead", "Creep"), ("X", "?")])).is_empty());
        let notes = p.add(import(&[
            ("Radiohead", "Creep - 2011 Remaster"),
            ("X", "!"),
            ("The Strokes", "Reptilia"),
            ("Strokes", "Reptilia (Live)"),
        ]));
        assert_eq!(titles(&p), ["Creep", "?", "!", "Reptilia"]);
        assert!(notes[0].starts_with("Skipped 2 songs"), "{notes:?}");
        assert_eq!(
            p.add(import(&[("Radiohead", "Creep")])),
            ["Those songs are already in this playlist."]
        );
    }

    #[test]
    fn keeps_the_notes_of_an_import() {
        let mut found = import(&[("A", "a")]);
        found.notes.push("Spotify stopped at 100.".into());
        assert_eq!(Playlist::default().add(found), ["Spotify stopped at 100."]);
    }

    #[test]
    fn editing_confirms_a_song_and_never_drops_one() {
        let mut p = Playlist::default();
        let mut found = import(&[("Radiohead", "Creep"), ("", "track01")]);
        found.songs[1].needs_check = true;
        p.add(found);
        let unsure = &p.view().songs[1];
        assert!(!unsure.usable);
        p.change(Change::EditSong {
            id: unsure.id,
            title: " Creep ".into(),
            artist: "Radiohead".into(),
        });
        let view = p.view();
        assert_eq!(titles(&p), ["Creep", "Creep"]);
        assert!(view.songs[1].usable && !view.songs[1].song.needs_check);

        p.change(Change::RemoveSong { id: view.songs[0].id });
        assert_eq!(p.view().songs[0].id, view.songs[1].id);
    }

    #[test]
    fn editing_the_title_keeps_artists_separate() {
        let mut p = Playlist::default();
        let mut found = import(&[("KAROL G", "Bby")]);
        found.songs[0].artists.push("Judeline".into());
        p.add(found);
        let id = p.view().songs[0].id;
        let edit = |artist: &str| Change::EditSong {
            id,
            title: "BbY WOW".into(),
            artist: artist.into(),
        };
        p.change(edit("KAROL G, Judeline"));
        assert_eq!(p.view().songs[0].song.artists, ["KAROL G", "Judeline"]);
        p.change(edit("Tyler, The Creator"));
        assert_eq!(p.view().songs[0].song.artists, ["Tyler, The Creator"]);
        p.change(edit(""));
        assert!(p.view().songs[0].song.artists.is_empty());
    }

    #[test]
    fn ratings_shape_the_next_search() {
        let mut p = Playlist::default();
        p.add(import(&[("Radiohead", "Creep")]));
        p.take(outcome(&[("A", "a"), ("B", "b"), ("C", "c")]));
        rate(&mut p, "a", Rating::Up);
        rate(&mut p, "b", Rating::Down);
        let keys = |songs: Vec<Song>| songs.iter().map(Song::key).collect::<Vec<_>>();
        let r = p.request();
        assert_eq!((keys(r.liked), keys(r.disliked)), (vec!["a|a".into()], vec!["b|b".into()]));
        assert_eq!(keys(r.shown), ["a|a", "b|b", "c|c"]);

        // Rating again takes it back, and changing one's mind moves it across.
        rate(&mut p, "a", Rating::Up);
        rate(&mut p, "b", Rating::Up);
        let r = p.request();
        assert_eq!((keys(r.liked), keys(r.disliked)), (vec!["b|b".into()], vec![]));
    }

    #[test]
    fn new_suggestions_go_on_top_and_push_out_the_ones_turned_down() {
        let mut p = Playlist::default();
        p.take(outcome(&[("A", "a"), ("B", "b")]));
        rate(&mut p, "a", Rating::Down);
        rate(&mut p, "b", Rating::Up);

        let notes = p.take(outcome(&[]));
        assert!(notes[0].starts_with("Nothing new"), "{notes:?}");
        assert_eq!(suggested(&p).len(), 2);

        assert!(p.take(outcome(&[("C", "c")])).is_empty());
        assert_eq!(suggested(&p), [("c".into(), None), ("b".into(), Some(Rating::Up))]);
        assert_eq!(p.request().disliked[0].key(), "a|a", "turned down songs never come back");
    }

    #[test]
    fn explains_a_thin_or_sampled_search() {
        let thin = |n: usize| Outcome {
            obscure: vec!["x".into(); n],
            sampled: Some(150),
            ..outcome(&[])
        };
        let notes = Playlist::default().take(thin(1));
        assert!(notes[0].starts_with("Nothing turned up for these"));
        assert!(notes[1].contains("150 songs") && notes[2].starts_with("1 of your songs has"));
        assert!(Playlist::default().take(thin(2))[2].starts_with("2 of your songs have"));
    }

    #[test]
    fn keeps_settings_in_range() {
        let mut p = Playlist::default();
        p.change(Change::Count { count: 0 });
        p.change(Change::Adventure { adventure: 3.0 });
        p.change(Change::Name { name: " Mix ".into() });
        let v = p.view();
        assert_eq!((v.count, v.adventure, v.name.as_str()), (1, 1.0, "Mix"));
    }

    #[test]
    fn reads_files_from_the_first_versions() {
        let old = json!([{
            "id": "5b0c", "name": "Mix", "count": 12, "adventure": 0,
            "songs": [{"title": "Creep", "artists": ["Radiohead"], "origin": "Spotify", "needsCheck": false}],
            "suggestions": [
                {"song": {"title": "a", "artists": ["A"], "origin": "", "needsCheck": false}, "because": ["Creep by Radiohead"], "knownArtist": false, "vote": "up"},
                {"song": {"title": "b", "artists": ["B"], "origin": "", "needsCheck": false}, "because": [], "knownArtist": true}],
            "disliked": [{"title": "z", "artists": ["Z"], "origin": "", "needsCheck": false}]
        }]);
        let all = Playlists::new(serde_json::from_value(old).unwrap());
        assert_eq!(suggested(&all.all[0]), [("a".into(), Some(Rating::Up)), ("b".into(), None)]);
        assert_eq!(all.all[0].request().disliked[0].key(), "z|z");

        let saved = serde_json::to_value(all.saved()).unwrap();
        assert_eq!(saved[0]["suggestions"][0]["rating"], "up");
        assert_eq!(saved[0]["songs"][0]["origin"], "Spotify");
        assert!(saved[0].get("id").is_none() && saved[0]["songs"][0].get("id").is_none());
        let again = Playlists::new(serde_json::from_value(saved).unwrap());
        assert_eq!(suggested(&again.all[0]), suggested(&all.all[0]));
    }

    #[test]
    fn ids_tell_everything_apart() {
        let mut p = Playlist::default();
        p.add(import(&[("A", "a"), ("B", "b")]));
        p.take(outcome(&[("C", "c")]));
        let saved = serde_json::to_value([&p, &p]).unwrap();
        let mut all = Playlists::new(serde_json::from_value(saved).unwrap());
        let views = all.views();
        assert_ne!(views[0].id, views[1].id);
        let p = all.get(views[0].id).unwrap();
        p.add(import(&[("D", "d")]));
        let v = p.view();
        let ids: HashSet<Id> = v.songs.iter().map(|s| s.id).chain(v.suggestions.iter().map(|s| s.id)).collect();
        assert_eq!(ids.len(), 4);
    }

    #[test]
    fn there_is_always_a_playlist_and_only_one_blank() {
        let mut all = Playlists::new(vec![]);
        let first = all.views()[0].id;
        assert_eq!(all.blank().view().id, first);
        assert!(all.saved().is_empty());

        all.get(first).unwrap().change(Change::Name { name: "Mix".into() });
        let second = all.blank().view().id;
        assert_ne!(second, first);
        assert_eq!((all.views().len(), all.saved().len()), (2, 1));

        all.delete(first);
        all.delete(second);
        assert!(all.get(first).is_none());
        assert_eq!(all.views().len(), 1);
    }

    /// The page sends these exact shapes. See src/api.ts.
    #[test]
    fn reads_changes_from_the_page() {
        for c in [
            json!({"kind": "name", "name": "Mix"}),
            json!({"kind": "count", "count": 5}),
            json!({"kind": "adventure", "adventure": 1}),
            json!({"kind": "editSong", "id": 1, "title": "t", "artist": "a"}),
            json!({"kind": "removeSong", "id": 1}),
            json!({"kind": "rate", "id": 1, "rating": "down"}),
        ] {
            serde_json::from_value::<Change>(c.clone()).unwrap_or_else(|e| panic!("{c}: {e}"));
        }
        let mut p = Playlist::default();
        p.add(import(&[("A", "a")]));
        p.take(outcome(&[("B", "b")]));
        let v = serde_json::to_value(p.view()).unwrap();
        assert_eq!(
            v["songs"][0],
            json!({"id": 1, "title": "a", "artists": ["A"], "origin": "", "needsCheck": false, "usable": true})
        );
        assert_eq!(v["suggestions"][0]["song"]["title"], "b");
        assert_eq!(v["suggestions"][0]["rating"], json!(null));
    }
}
