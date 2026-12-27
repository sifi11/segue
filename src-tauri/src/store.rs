//! Playlists and the Last.fm key, as files in the app's data folder.

use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub struct Store {
    dir: PathBuf,
    writing: Mutex<()>,
}

impl Store {
    pub fn open(dir: PathBuf) -> std::io::Result<Self> {
        fs::create_dir_all(&dir)?;
        Ok(Store {
            dir,
            writing: Mutex::new(()),
        })
    }

    pub fn playlists(&self) -> Result<Value, String> {
        let path = self.dir.join("playlists.json");
        let Ok(text) = fs::read_to_string(&path) else {
            return Ok(json!([]));
        };
        match serde_json::from_str::<Value>(&text) {
            Ok(v) if v.is_array() => Ok(v),
            // Keep a file that can't be read rather than saving over it.
            _ => {
                let _ = fs::rename(&path, self.dir.join("playlists.unreadable.json"));
                Ok(json!([]))
            }
        }
    }

    pub fn save_playlists(&self, playlists: &Value) -> Result<(), String> {
        self.write("playlists.json", playlists)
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

    #[test]
    fn keeps_playlists_and_sets_broken_files_aside() {
        let dir = std::env::temp_dir().join(format!("segue-test-{}", std::process::id()));
        let s = Store::open(dir.clone()).unwrap();
        assert_eq!(s.playlists().unwrap(), json!([]));
        s.save_playlists(&json!([{"name": "A"}])).unwrap();
        s.save_playlists(&json!([{"name": "B"}])).unwrap();
        assert_eq!(s.playlists().unwrap()[0]["name"], "B");
        assert_eq!(s.key(), None);
        s.set_key("k").unwrap();
        assert_eq!(s.key().as_deref(), Some("k"));
        fs::write(dir.join("playlists.json"), "{oops").unwrap();
        assert_eq!(s.playlists().unwrap(), json!([]));
        assert!(dir.join("playlists.unreadable.json").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
