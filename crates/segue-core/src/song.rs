use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Song {
    pub title: String,
    /// Main artist first. Empty when the artist isn't known yet.
    pub artists: Vec<String>,
    /// Where it came from: "Spotify", "YouTube", "Pandora", "MP3", "Typed".
    #[serde(default)]
    pub origin: String,
    /// The title or artist was guessed and nothing confirmed it.
    #[serde(default)]
    pub needs_check: bool,
}

impl Song {
    pub fn new(artist: &str, title: &str) -> Self {
        let artist = artist.trim();
        Song {
            title: title.trim().to_string(),
            artists: if artist.is_empty() { vec![] } else { vec![artist.to_string()] },
            origin: String::new(),
            needs_check: false,
        }
    }

    pub fn from(mut self, origin: &str) -> Self {
        self.origin = origin.into();
        self
    }

    pub fn main_artist(&self) -> &str {
        self.artists.first().map(String::as_str).unwrap_or("")
    }

    pub fn is_usable(&self) -> bool {
        !self.title.trim().is_empty() && !self.main_artist().trim().is_empty()
    }

    /// Two entries with the same key are the same song, whichever edition or service they came from.
    pub fn key(&self) -> String {
        format!("{}|{}", artist_key(self.main_artist()), normalize(main_title(&self.title)))
    }

    pub fn label(&self) -> String {
        format!("{} by {}", self.title, self.main_artist())
    }
}

/// Lowercase letters and digits only, accents removed: "Beyoncé" -> "beyonce".
pub fn normalize(text: &str) -> String {
    let folded: String = text
        .replace('&', " and ")
        .nfkd()
        .filter(|c| !is_combining_mark(*c))
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    // Titles made only of symbols ("?", "÷") still need to differ from each other.
    if folded.is_empty() {
        text.trim().to_lowercase()
    } else {
        folded
    }
}

/// "Lady Gaga & Bruno Mars" and "Lady Gaga feat. X" both key as Lady Gaga.
pub fn artist_key(artist: &str) -> String {
    static JOIN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\s+(?:feat\.?|ft\.?|featuring|with|x|and|&|vs\.?)\s+|\s*[,;]\s+").unwrap());
    let first = JOIN.split(artist.trim()).find(|s| !s.trim().is_empty()).unwrap_or(artist);
    let n = normalize(first);
    match n.strip_prefix("the") {
        Some(rest) if first.to_lowercase().starts_with("the ") && !rest.is_empty() => rest.to_string(),
        _ => n,
    }
}

/// The title without "(feat. …)", "(Live)", " - 2011 Remaster" and similar notes.
pub fn main_title(title: &str) -> &str {
    static NOTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s+(?:[(\[]|-\s|feat\.|ft\.).*$").unwrap());
    match NOTE.find(title) {
        Some(m) if m.start() > 0 => title[..m.start()].trim(),
        _ => title.trim(),
    }
}

/// Whether the title names a remix, live take, demo or similar rather than the usual recording.
pub fn is_variant(title: &str) -> bool {
    static WORDS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:remix|mix|live|demo|acoustic|unplugged|edit|instrumental|karaoke|sessions?|slowed|sped|reverb|cover|version|chopped|extended|rehearsal|commentary)\b").unwrap()
    });
    let note = &title[main_title(title).len().min(title.len())..];
    !note.to_lowercase().contains("taylor") && WORDS.is_match(note)
}

/// Reads "Artist - Title (Official Video)". None when there is no separator.
pub fn split_artist_title(text: &str) -> Option<(String, String)> {
    static DASH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+[-–—]\s+").unwrap());
    let clean = strip_video_noise(text);
    let m = DASH.find(&clean)?;
    let (a, t) = (clean[..m.start()].trim(), clean[m.end()..].trim());
    (!a.is_empty() && !t.is_empty()).then(|| (a.to_string(), t.trim_matches('"').to_string()))
}

/// Drops "(Official Music Video)", "[Lyrics]", "| HD" and similar from an upload's title.
pub fn strip_video_noise(text: &str) -> String {
    static BRACKET: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\s*[(\[][^)\]]*\b(?:official|video|audio|lyrics?|visuali[sz]er|hd|hq|4k|mv|m/v|remaster(?:ed)?)\b[^)\]]*[)\]]")
            .unwrap()
    });
    static TAIL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\s*(?:\|.*|\s(?:official (?:music |lyric )?(?:video|audio)|lyrics?|hd|hq))\s*$").unwrap());
    let s = BRACKET.replace_all(text, "");
    let s = TAIL.replace(&s, "").trim().to_string();
    if s.is_empty() {
        text.trim().to_string()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editions_and_services_share_a_key() {
        let k = Song::new("Radiohead", "Creep").key();
        for t in [
            "Creep (Acoustic)",
            "CREEP",
            "Creep - 2011 Remaster",
            "Creep [Live]",
            "Creep feat. Somebody",
        ] {
            assert_eq!(Song::new("radiohead", t).key(), k, "{t}");
        }
        assert_ne!(Song::new("Radiohead", "Creep").key(), Song::new("TLC", "Creep").key());
        assert_eq!(Song::new("The Strokes", "Reptilia").key(), Song::new("Strokes", "Reptilia").key());
        assert_eq!(Song::new("Lady Gaga & Bruno Mars", "X").key(), Song::new("Lady Gaga", "X").key());
    }

    #[test]
    fn spots_variants_but_not_plain_titles() {
        for t in [
            "Creep (Acoustic)",
            "Royals (Ross Horkings Remix)",
            "yes, and? (edit)",
            "Song - Live at Wembley",
        ] {
            assert!(is_variant(t), "{t}");
        }
        for t in [
            "Live Forever",
            "Acoustic",
            "Good Mix",
            "Montero (Call Me by Your Name)",
            "Style (Taylor’s version)",
        ] {
            assert!(!is_variant(t), "{t}");
        }
    }

    #[test]
    fn unusual_names_stay_distinct() {
        assert_ne!(Song::new("X", "?").key(), Song::new("X", "!").key());
        assert_ne!(Song::new("宇多田ヒカル", "光").key(), Song::new("宇多田ヒカル", "道").key());
        assert_eq!(normalize("ROSE\u{301}"), "rose");
        assert_eq!(artist_key("The The"), "the");
        assert_eq!(artist_key("Therapy?"), "therapy");
        assert_eq!(main_title("(I Can't Get No) Satisfaction"), "(I Can't Get No) Satisfaction");
    }

    #[test]
    fn reads_upload_titles() {
        let s = |t| split_artist_title(t).unwrap();
        assert_eq!(
            s("The Weeknd - Save Your Tears (Official Music Video)"),
            ("The Weeknd".into(), "Save Your Tears".into())
        );
        assert_eq!(s("Duster — Constellations [HD]"), ("Duster".into(), "Constellations".into()));
        assert_eq!(
            s("a-ha - Take On Me (Official Video) [Remastered in 4K]"),
            ("a-ha".into(), "Take On Me".into())
        );
        assert!(split_artist_title("Constellations").is_none());
    }
}
