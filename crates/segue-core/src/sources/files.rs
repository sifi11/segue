//! Audio files. Only the name of the song is read, never the sound.

use crate::song::split_artist_title;
use crate::Song;
use lofty::file::TaggedFileExt;
use lofty::tag::Accessor;
use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const EXTENSIONS: [&str; 7] = ["mp3", "m4a", "flac", "ogg", "opus", "wav", "aac"];
const MAX_FILES: usize = 2000;

/// The audio files among `paths`, looking inside folders.
pub fn collect(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = vec![];
    let mut todo: Vec<(PathBuf, usize)> = paths.iter().rev().map(|p| (p.clone(), 0)).collect();
    while let Some((p, depth)) = todo.pop() {
        if out.len() >= MAX_FILES {
            break;
        }
        if p.is_dir() {
            if depth > 8 {
                continue;
            }
            let mut kids: Vec<_> = std::fs::read_dir(&p)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| depth == 0 || !e.file_type().is_ok_and(|t| t.is_symlink()))
                .map(|e| e.path())
                .collect();
            kids.sort();
            todo.extend(kids.into_iter().rev().map(|k| (k, depth + 1)));
        } else if p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| EXTENSIONS.contains(&e.to_lowercase().as_str()))
        {
            out.push(p);
        }
    }
    out
}

/// Names a file's song from its tags, then from its file name.
pub fn read(path: &Path) -> Song {
    if let Ok(file) = lofty::read_from_path(path) {
        if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
            if let (Some(t), Some(a)) = (tag.title(), tag.artist()) {
                let s = Song::new(&a, &t).from("MP3");
                if s.is_usable() {
                    return s;
                }
            }
        }
    }
    from_name(&path.file_stem().unwrap_or_default().to_string_lossy())
}

pub fn from_name(stem: &str) -> Song {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{1,3}(?:\s*[-.)]\s*|\s+)").unwrap());
    let name = stem.replace('_', " ");
    let bare = NUMBER.replace(&name, "");
    let parts = split_artist_title(&bare).or_else(|| split_artist_title(&name));
    let mut s = match parts {
        Some((a, t)) => Song::new(&a, &t),
        None => Song::new("", if bare.trim().is_empty() { &name } else { &bare }),
    };
    s.needs_check = true;
    s.from("MP3")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_file_names() {
        for n in [
            "Duster - Constellations",
            "01 - Duster - Constellations",
            "01. Duster - Constellations",
            "Duster_-_Constellations",
        ] {
            assert_eq!(from_name(n).key(), "duster|constellations", "{n}");
        }
        assert!(!from_name("track01").is_usable());
    }
}
