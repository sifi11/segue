//! Playlists and the Last.fm key, as files in the app's data folder.

use segue_core::playlist::{Id, Playlist, Playlists, View};
use serde::Serialize;
use serde_json::{json, Value};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// Holds the only copy of the playlists while the app is open, and saves it after every change.
pub struct Store {
    dir: PathBuf,
    playlists: Mutex<Playlists>,
    writing: Mutex<()>,
}

/// A playlist after a change, and anything the user should know. A failed save is a note, because the change itself stands.
#[derive(Debug, Serialize)]
pub struct Changed {
    pub playlist: View,
    pub notes: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Listing {
    pub playlists: Vec<View>,
    pub notes: Vec<String>,
}

impl Store {
    pub fn open(dir: PathBuf) -> std::io::Result<Self> {
        fs::create_dir_all(&dir)?;
        let playlists = Mutex::new(Playlists::new(read_playlists(&dir)));
        Ok(Store {
            dir,
            playlists,
            writing: Mutex::new(()),
        })
    }

    pub fn views(&self) -> Vec<View> {
        self.lock().views()
    }

    pub fn blank(&self) -> View {
        self.lock().blank().view()
    }

    /// Reads from a playlist. None when it has been deleted.
    pub fn read<T>(&self, id: Id, look: impl FnOnce(&Playlist) -> T) -> Option<T> {
        self.lock().get(id).map(|p| look(p))
    }

    /// Changes a playlist and saves. `change` returns notes for the user. None when the playlist has been deleted.
    pub fn change(&self, id: Id, change: impl FnOnce(&mut Playlist) -> Vec<String>) -> Option<Changed> {
        let mut all = self.lock();
        let playlist = all.get(id)?;
        let mut notes = change(playlist);
        let playlist = playlist.view();
        notes.extend(self.save(&all).err());
        Some(Changed { playlist, notes })
    }

    pub fn delete(&self, id: Id) -> Listing {
        let mut all = self.lock();
        all.delete(id);
        Listing {
            playlists: all.views(),
            notes: self.save(&all).err().into_iter().collect(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Playlists> {
        self.playlists.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, all: &Playlists) -> Result<(), String> {
        self.write("playlists.json", &json!(all.saved()))
    }

    pub fn key(&self) -> Option<String> {
        let v: Value = serde_json::from_str(&fs::read_to_string(self.dir.join("settings.json")).ok()?).ok()?;
        v["lastfmKey"].as_str().filter(|k| !k.is_empty()).map(String::from)
    }

    pub fn set_key(&self, key: &str) -> Result<(), String> {
        self.write("settings.json", &json!({ "lastfmKey": key }))
    }

    /// Writes beside the file and then swaps it in, so a crash can't leave half a file.
    fn write(&self, name: &str, value: &Value) -> Result<(), String> {
        let _one_at_a_time = self.writing.lock().unwrap_or_else(|e| e.into_inner());
        let path = self.dir.join(name);
        write_private(&path.with_extension("tmp"), value.to_string().as_bytes())
            .and_then(|()| fs::rename(path.with_extension("tmp"), &path))
            .map_err(|e| format!("Couldn't save to {}: {e}", path.display()))
    }
}

fn read_playlists(dir: &Path) -> Vec<Playlist> {
    let path = dir.join("playlists.json");
    let text = match fs::read(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return vec![],
        text => text.unwrap_or_default(),
    };
    serde_json::from_slice(&text).unwrap_or_else(|_| {
        // Keep a file that can't be read rather than saving over it.
        let _ = fs::rename(&path, dir.join("playlists.unreadable.json"));
        vec![]
    })
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut o = fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut f = o.open(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use segue_core::playlist::Change;

    /// A folder of its own for one test, removed afterwards.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("segue-test-{}-{name}", std::process::id()));
            Dir(dir)
        }

        fn open(&self) -> Store {
            Store::open(self.0.clone()).unwrap()
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn rename(s: &Store, id: Id, name: &str) -> Option<Changed> {
        s.change(id, |p| {
            p.change(Change::Name { name: name.into() });
            vec!["said".into()]
        })
    }

    #[test]
    fn saves_every_change() {
        let dir = Dir::new("saves");
        let s = dir.open();
        let first = s.views()[0].id;
        assert_eq!(rename(&s, first, "A").unwrap().notes, ["said"]);
        let second = s.blank().id;
        rename(&s, second, "B").unwrap();
        s.blank();
        let names = |s: Store| s.views().into_iter().map(|v| v.name).collect::<Vec<_>>();
        assert_eq!(names(dir.open()), ["A", "B"]);

        assert_eq!(s.delete(first).playlists.len(), 2);
        assert_eq!(names(dir.open()), ["B"]);
    }

    #[test]
    fn a_job_for_a_deleted_playlist_changes_nothing() {
        let dir = Dir::new("deleted");
        let s = dir.open();
        let id = s.views()[0].id;
        s.delete(id);
        assert!(rename(&s, id, "Ghost").is_none());
        assert!(s.read(id, Playlist::view).is_none());
        assert_eq!(s.views()[0].name, "");
    }

    #[test]
    fn a_failed_save_keeps_the_change_and_says_so() {
        let dir = Dir::new("failed");
        let s = dir.open();
        // A folder in the way of the temporary file makes the write fail.
        fs::create_dir(dir.0.join("playlists.tmp")).unwrap();
        let changed = rename(&s, s.views()[0].id, "Mix").unwrap();
        assert!(changed.notes[1].starts_with("Couldn't save"), "{:?}", changed.notes);
        assert_eq!(s.views()[0].name, "Mix");
    }

    #[test]
    fn sets_broken_files_aside() {
        for (name, text) in [("cut", "{oops"), ("shape", r#"[{"songs": 3}]"#), ("empty", "")] {
            let dir = Dir::new(name);
            fs::create_dir_all(&dir.0).unwrap();
            fs::write(dir.0.join("playlists.json"), text).unwrap();
            assert_eq!(dir.open().views().len(), 1);
            assert_eq!(fs::read_to_string(dir.0.join("playlists.unreadable.json")).unwrap(), text);
        }
    }

    #[test]
    fn keeps_the_key() {
        let dir = Dir::new("key");
        let s = dir.open();
        assert_eq!(s.key(), None);
        s.set_key("k").unwrap();
        assert_eq!(s.key().as_deref(), Some("k"));
    }
}
