//! Places songs can come from.

pub mod files;
pub mod pandora;
pub mod spotify;
pub mod youtube;

use crate::Song;
use url::Url;

/// What a link led to.
#[derive(Debug, Default)]
pub struct Found {
    pub songs: Vec<Song>,
    /// Something the user should know, such as a cut-off list.
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Link {
    Spotify {
        kind: String,
        id: String,
    },
    Pandora {
        url: String,
        kind: pandora::Kind,
    },
    YouTubeVideo(String),
    YouTubePlaylist(String),
    /// A share link that only names its target after a redirect.
    Short(Url),
    /// A link to somewhere Segue can't read, with the reason.
    Unsupported(String),
}

/// Reads one word of pasted text as a link. None when it isn't a link at all.
pub fn parse_link(word: &str) -> Option<Link> {
    let word = word.trim_matches(|c: char| matches!(c, '<' | '>' | '"' | '\'' | '(' | ')' | ',' | ';'));
    if let Some(rest) = word.strip_prefix("spotify:") {
        let (kind, id) = rest.split_once(':')?;
        return Some(spotify::link(kind, id));
    }
    let known = [
        "spotify.com",
        "spotify.link",
        "youtube.com",
        "youtu.be",
        "pandora.com",
        "pandora.app.link",
    ];
    let has_scheme = word.starts_with("http://") || word.starts_with("https://");
    if !has_scheme
        && !known
            .iter()
            .any(|k| word.split('/').next().is_some_and(|h| h == *k || h.ends_with(&format!(".{k}"))))
    {
        return None;
    }
    let url = Url::parse(&if has_scheme { word.to_string() } else { format!("https://{word}") }).ok()?;
    let host = url.host_str()?.trim_start_matches("www.").to_lowercase();
    let path: Vec<&str> = url.path_segments()?.filter(|s| !s.is_empty()).collect();
    let q = |name: &str| url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned());

    Some(match host.as_str() {
        "open.spotify.com" | "play.spotify.com" => match path.iter().position(|p| spotify::KINDS.contains(p)) {
            Some(i) if path.len() > i + 1 => spotify::link(path[i], path[i + 1]),
            _ => Link::Unsupported("That Spotify link isn't a song, album, playlist or artist.".into()),
        },
        "spotify.link" | "pandora.app.link" => {
            let mut url = url;
            let _ = url.set_scheme("https");
            Link::Short(url)
        }
        "youtu.be" => youtube::link(path.first().map(|s| s.to_string()), q("list")),
        "youtube.com" | "m.youtube.com" | "music.youtube.com" => {
            let id = match path.first() {
                Some(&"shorts" | &"live" | &"embed") => path.get(1).map(|s| s.to_string()),
                _ => q("v"),
            };
            youtube::link(id, q("list"))
        }
        "pandora.com" => pandora::link(&path),
        _ => Link::Unsupported(format!(
            "Segue can't read links from {host}. It reads YouTube, Spotify and Pandora."
        )),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_link_style() {
        let sp = Some(Link::Spotify {
            kind: "playlist".into(),
            id: "37i9dQZF1DXcBWIGoYBM5M".into(),
        });
        assert_eq!(parse_link("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M?si=abc"), sp);
        assert_eq!(parse_link("open.spotify.com/intl-de/playlist/37i9dQZF1DXcBWIGoYBM5M"), sp);
        assert_eq!(parse_link("spotify:playlist:37i9dQZF1DXcBWIGoYBM5M"), sp);

        let v = Some(Link::YouTubeVideo("XFkzRNyygfk".into()));
        for l in [
            "https://youtu.be/XFkzRNyygfk?t=3",
            "https://www.youtube.com/watch?v=XFkzRNyygfk",
            "https://music.youtube.com/watch?v=XFkzRNyygfk&list=RDAMVMabc",
            "youtube.com/shorts/XFkzRNyygfk",
        ] {
            assert_eq!(parse_link(l), v, "{l}");
        }
        let p = Some(Link::YouTubePlaylist("PLMC9KNkIncKtPzgY".into()));
        assert_eq!(parse_link("https://www.youtube.com/playlist?list=PLMC9KNkIncKtPzgY"), p);
        assert_eq!(
            parse_link("https://www.youtube.com/watch?v=XFkzRNyygfk&list=PLMC9KNkIncKtPzgY&index=2"),
            p
        );

        assert!(matches!(
            parse_link("https://www.pandora.com/playlist/PL:562949965221902:1749433530?shared=1"),
            Some(Link::Pandora {
                kind: pandora::Kind::Playlist,
                ..
            })
        ));
        assert!(matches!(
            parse_link("pandora.com/artist/sza/ARlwggXgwmp2hnq"),
            Some(Link::Pandora {
                kind: pandora::Kind::Artist,
                ..
            })
        ));
        assert!(matches!(parse_link("https://pandora.app.link/abc"), Some(Link::Short(_))));
    }

    #[test]
    fn refuses_other_things() {
        assert_eq!(parse_link("Radiohead"), None);
        assert!(matches!(parse_link("https://example.com/x"), Some(Link::Unsupported(_))));
        assert!(matches!(
            parse_link("https://open.spotify.com.evil.test/playlist/37i9dQZF1DXcBWIGoYBM5M"),
            Some(Link::Unsupported(_))
        ));
        assert!(matches!(
            parse_link("https://www.pandora.com/station/play/1905171527744266012"),
            Some(Link::Unsupported(_))
        ));
        assert!(matches!(
            parse_link("https://open.spotify.com/playlist/../../x"),
            Some(Link::Unsupported(_))
        ));
    }
}
