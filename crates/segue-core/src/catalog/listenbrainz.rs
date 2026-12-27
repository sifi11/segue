//! ListenBrainz: open listening data, no key needed.

use super::{rescale, Neighbour};
use crate::http::{self, Http, Result};
use crate::song::{artist_key, main_title, normalize, part};
use crate::Song;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

const LABS: &str = "https://labs.api.listenbrainz.org";
const API: &str = "https://api.listenbrainz.org/1";
const MODEL: &str = "session_based_days_7500_session_300_contribution_5_threshold_15_limit_50_skip_30";
const WHO: &str = "ListenBrainz";

#[derive(Debug, Clone)]
pub struct Match {
    pub recording: String,
    pub artist: Option<String>,
    pub song: Song,
}

async fn labs(http: &Http, name: &str, body: Value) -> Result<Vec<Value>> {
    let v = http::json(WHO, http.api.post(format!("{LABS}/{name}/json")).json(&body)).await?;
    Ok(match v {
        Value::Array(a) => a,
        _ => vec![],
    })
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

/// Looks songs up by artist and title. The result lines up with `songs`.
pub async fn look_up(http: &Http, songs: &[Song]) -> Result<Vec<Option<Match>>> {
    let mut out = vec![None; songs.len()];
    for (start, chunk) in songs.chunks(50).enumerate().map(|(i, c)| (i * 50, c)) {
        let body = chunk
            .iter()
            .map(|s| json!({"artist_credit_name": s.main_artist(), "recording_name": s.title}))
            .collect();
        for r in labs(http, "acr-lookup", Value::Array(body)).await? {
            let (Some(i), Some(id)) = (r["index"].as_u64(), r["recording_mbid"].as_str()) else {
                continue;
            };
            if let Some(slot) = out.get_mut(start + i as usize) {
                *slot = Some(Match {
                    recording: id.into(),
                    artist: r["artist_mbids"][0].as_str().map(String::from),
                    song: Song::new(&text(&r["artist_credit_name"]), &text(&r["recording_name"])),
                });
            }
        }
    }
    Ok(out)
}

/// Finds a song from loose words, such as a title alone. Only an unmistakable hit counts.
pub async fn search(http: &Http, words: &str) -> Result<Option<Song>> {
    let rows = labs(http, "recording-search", json!([{"query": words}])).await?;
    let given = normalize(words);
    Ok(rows
        .iter()
        .take(3)
        .map(|r| Song::new(&text(&r["artist_credit_name"]), &text(&r["recording_name"])))
        .filter(|s| part(&s.title) == part(words))
        .find(|s| s.is_usable() && given.contains(&normalize(main_title(&s.title))) && given.contains(&artist_key(s.main_artist()))))
}

/// Songs heard in the same sittings, by recording id.
pub async fn similar(http: &Http, recordings: &[String]) -> Result<HashMap<String, Vec<Neighbour>>> {
    let mut out: HashMap<String, Vec<Neighbour>> = HashMap::new();
    for chunk in recordings.chunks(25) {
        for r in labs(http, "similar-recordings", json!([{"recording_mbids": chunk, "algorithm": MODEL}])).await? {
            let Some(seed) = r["reference_mbid"].as_str() else { continue };
            let song = Song::new(&text(&r["artist_credit_name"]), &text(&r["recording_name"]));
            if song.is_usable() {
                out.entry(seed.into()).or_default().push(Neighbour {
                    song,
                    closeness: r["score"].as_f64().unwrap_or(0.0),
                    plays: None,
                });
            }
        }
    }
    Ok(out.into_iter().map(|(k, v)| (k, rescale(v, 1.0))).collect())
}

/// Popular songs by artists close to this one. Broader than `similar`, so it counts for less.
pub async fn around_artist(http: &Http, artist: &str) -> Result<Vec<Neighbour>> {
    // ListenBrainz asks for at most one call a second.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let q = [
        ("mode", "easy"),
        ("max_similar_artists", "12"),
        ("max_recordings_per_artist", "4"),
        ("pop_begin", "30"),
        ("pop_end", "100"),
    ];
    let v = http::json(WHO, http.api.get(format!("{API}/lb-radio/artist/{artist}")).query(&q)).await?;
    let mut plays: Vec<(String, f64)> = v
        .as_object()
        .into_iter()
        .flat_map(|o| o.values())
        .flat_map(|a| a.as_array().into_iter().flatten())
        .filter_map(|r| {
            Some((
                r["recording_mbid"].as_str()?.to_string(),
                r["total_listen_count"].as_f64().unwrap_or(0.0),
            ))
        })
        .collect();
    plays.truncate(60);
    if plays.is_empty() {
        return Ok(vec![]);
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    let ids: Vec<&str> = plays.iter().map(|p| p.0.as_str()).collect();
    let names = http::json(
        WHO,
        http.api
            .post(format!("{API}/metadata/recording/"))
            .json(&json!({"recording_mbids": ids, "inc": "artist"})),
    )
    .await?;
    let list = plays
        .iter()
        .filter_map(|(id, n)| {
            let r = &names[id];
            let song = Song::new(r["artist"]["name"].as_str()?, r["recording"]["name"].as_str()?);
            Some(Neighbour {
                song,
                closeness: 1.0 + (1.0 + n).ln(),
                plays: Some(*n),
            })
        })
        .collect();
    Ok(rescale(list, 0.6))
}

/// A Spotify track id for the song, if ListenBrainz knows one.
pub async fn spotify_id(http: &Http, song: &Song) -> Result<Option<String>> {
    let body = json!([{"artist_name": song.main_artist(), "release_name": "", "track_name": song.title}]);
    let rows = labs(http, "spotify-id-from-metadata", body).await?;
    Ok(rows
        .first()
        .and_then(|r| r["spotify_track_ids"][0].as_str())
        .filter(|id| id.len() == 22 && id.chars().all(|c| c.is_ascii_alphanumeric()))
        .map(String::from))
}
