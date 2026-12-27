//! YouTube and YouTube Music. Uploads only have a title and a channel, so the artist is a guess until confirmed.

use super::{Found, Link};
use crate::http::{self, told, Http, Result};
use crate::song::{split_artist_title, strip_video_noise};
use crate::Song;
use regex::Regex;
use serde_json::{json, Value};
use std::sync::LazyLock;

/// 100 uploads per page.
const MAX_PAGES: usize = 20;

pub fn link(video: Option<String>, list: Option<String>) -> Link {
    let safe = |s: &String| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    let video = video.filter(|v| safe(v) && v.len() == 11);
    // RD… lists are endless mixes made for one listener; WL and LL are private.
    let list = list.filter(|l| safe(l) && !l.starts_with("RD") && l != "WL" && l != "LL");
    match (list, video) {
        (Some(l), _) => Link::YouTubePlaylist(l),
        (None, Some(v)) => Link::YouTubeVideo(v),
        _ => Link::Unsupported("That YouTube link isn't a video or a public playlist.".into()),
    }
}

pub async fn fetch_video(http: &Http, id: &str) -> Result<Found> {
    let page = format!("https://www.youtube.com/watch?v={id}");
    let req = http
        .pages
        .get("https://www.youtube.com/oembed")
        .query(&[("format", "json"), ("url", &page)]);
    let res = http::send("YouTube", req).await?;
    if !res.status().is_success() {
        return told("YouTube didn't share that video. It may be private or removed.");
    }
    let v: Value = res.json().await.unwrap_or_default();
    match (v["title"].as_str(), v["author_name"].as_str()) {
        (Some(t), Some(a)) => Ok(Found {
            songs: vec![song(t, a)],
            note: None,
        }),
        _ => told("YouTube didn't share that video's title."),
    }
}

pub async fn fetch_playlist(http: &Http, id: &str) -> Result<Found> {
    let req = http
        .pages
        .get("https://www.youtube.com/playlist")
        .query(&[("list", id), ("hl", "en")])
        // Skips the cookie notice shown in place of the page in Europe.
        .header("cookie", "SOCS=CAI");
    let html = http::text("YouTube", req).await?;
    let Some(first) = http::json_after(&html, "var ytInitialData = ") else {
        return told("YouTube didn't share that playlist. It may be private or removed.");
    };
    static VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""INNERTUBE_CLIENT_VERSION":"([\d.]+)""#).unwrap());
    let version = VERSION.captures(&html).map(|c| c[1].to_string());

    let (mut songs, mut next) = parse(&first);
    let mut pages = 1;
    let mut cut_off = false;
    while let Some(token) = next.take() {
        let (Some(version), true) = (&version, pages < MAX_PAGES) else {
            cut_off = true;
            break;
        };
        let body = json!({"context": {"client": {"clientName": "WEB", "clientVersion": version, "hl": "en"}}, "continuation": token});
        match http::json("YouTube", http.pages.post("https://www.youtube.com/youtubei/v1/browse").json(&body)).await {
            Ok(v) => {
                let (more, after) = parse(&v);
                if !more.is_empty() {
                    next = after;
                }
                songs.extend(more);
            }
            Err(_) => cut_off = true,
        }
        pages += 1;
    }
    if songs.is_empty() {
        return told("YouTube didn't share any videos for that playlist. It may be private, empty or removed.");
    }
    let note = cut_off.then(|| format!("YouTube shared the first {} videos of that playlist. It has more.", songs.len()));
    Ok(Found { songs, note })
}

/// The uploads on one page of a playlist, and the token for the next page.
pub fn parse(v: &Value) -> (Vec<Song>, Option<String>) {
    let (mut songs, mut token) = (vec![], None);
    walk(v, &mut songs, &mut token);
    (songs, token)
}

fn walk(v: &Value, songs: &mut Vec<Song>, token: &mut Option<String>) {
    match v {
        Value::Object(o) => {
            for (k, v) in o {
                match k.as_str() {
                    "lockupViewModel" => songs.extend(lockup(v)),
                    "playlistVideoRenderer" => songs.extend(renderer(v)),
                    _ => walk(v, songs, token),
                }
            }
        }
        Value::Array(a) => {
            // A page has several "load more" markers. The playlist's own sits in the same list as its uploads;
            // others load recommendations.
            let has = |keys: [&str; 2]| a.iter().find_map(|v| keys.iter().find_map(|k| v.get(k)));
            if has(["lockupViewModel", "playlistVideoRenderer"]).is_some() {
                if let Some(next) = has(["continuationItemViewModel", "continuationItemRenderer"]) {
                    *token = token.take().or_else(|| find_token(next));
                }
            }
            a.iter().for_each(|v| walk(v, songs, token));
        }
        _ => {}
    }
}

fn find_token(v: &Value) -> Option<String> {
    match v {
        Value::Object(o) => o
            .get("token")
            .and_then(Value::as_str)
            .map(String::from)
            .or_else(|| o.values().find_map(find_token)),
        Value::Array(a) => a.iter().find_map(find_token),
        _ => None,
    }
}

fn lockup(v: &Value) -> Option<Song> {
    if v["contentType"].as_str().is_some_and(|t| t != "LOCKUP_CONTENT_TYPE_VIDEO") {
        return None;
    }
    let meta = &v["metadata"]["lockupMetadataViewModel"];
    let channel = meta.pointer("/metadata/contentMetadataViewModel/metadataRows/0/metadataParts/0/text/content");
    Some(song(
        meta["title"]["content"].as_str()?,
        channel.and_then(Value::as_str).unwrap_or(""),
    ))
}

fn renderer(v: &Value) -> Option<Song> {
    let channel = v.pointer("/shortBylineText/runs/0/text").and_then(Value::as_str)?;
    Some(song(v.pointer("/title/runs/0/text")?.as_str()?, channel))
}

pub fn song(title: &str, channel: &str) -> Song {
    static OFFICIAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:vevo|\s+official)$").unwrap());
    // "Artist - Topic" channels are filled by YouTube from the label's own data.
    if let Some(artist) = channel.strip_suffix(" - Topic") {
        return Song::new(artist, title).from("YouTube");
    }
    let mut s = match split_artist_title(title) {
        Some((artist, title)) => Song::new(&artist, &title),
        None => Song::new(OFFICIAL.replace(channel, "").trim(), &strip_video_noise(title)),
    };
    s.needs_check = true;
    s.from("YouTube")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_artist() {
        let a = song("Lady Gaga, Bruno Mars - Die With A Smile (Official Music Video)", "Lady Gaga");
        assert_eq!(a.key(), "ladygaga|diewithasmile");
        let t = song("Constellations", "Duster - Topic");
        assert_eq!((t.main_artist(), t.needs_check), ("Duster", false));
        assert_eq!(song("Bad Guy (Lyrics)", "BillieEilishVEVO").main_artist(), "BillieEilish");
    }

    #[test]
    fn reads_a_page_and_its_next_token() {
        let v = json!({"c": [
            {"lockupViewModel": {"contentType": "LOCKUP_CONTENT_TYPE_VIDEO", "metadata": {"lockupMetadataViewModel": {"title": {"content": "A - B"},
              "metadata": {"contentMetadataViewModel": {"metadataRows": [{"metadataParts": [{"text": {"content": "Chan"}}]}]}}}}}},
            {"playlistVideoRenderer": {"title": {"runs": [{"text": "C - D"}]}, "shortBylineText": {"runs": [{"text": "Chan"}]}}},
            {"continuationItemViewModel": {"continuationCommand": {"innertubeCommand": {"continuationCommand": {"token": "tok"}}}}}
        ], "d": [{"continuationItemViewModel": {"token": "recommendations"}}]});
        let (songs, token) = parse(&v);
        assert_eq!(songs.iter().map(Song::key).collect::<Vec<_>>(), ["a|b", "c|d"]);
        assert_eq!(token.as_deref(), Some("tok"));
    }
}
