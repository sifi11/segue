//! Last.fm: songs played by the same people. Optional: needs the user's own API key, which requires a paid Pro account.

use super::{rescale, Neighbour};
use crate::http::{self, told, Error, Http, Result};
use crate::Song;
use serde_json::Value;

const API: &str = "https://ws.audioscrobbler.com/2.0/";

pub async fn similar(http: &Http, key: &str, song: &Song) -> Result<Vec<Neighbour>> {
    let v = call(
        http,
        &[
            ("method", "track.getSimilar"),
            ("artist", song.main_artist()),
            ("track", &song.title),
            ("autocorrect", "1"),
            ("limit", "100"),
            ("api_key", key),
            ("format", "json"),
        ],
    )
    .await?;
    Ok(v.map(|v| parse(&v)).unwrap_or_default())
}

/// Ok when Last.fm accepts the key.
pub async fn check_key(http: &Http, key: &str) -> Result<()> {
    call(
        http,
        &[
            ("method", "chart.getTopArtists"),
            ("limit", "1"),
            ("api_key", key),
            ("format", "json"),
        ],
    )
    .await
    .map(|_| ())
}

/// None when Last.fm doesn't know the song.
async fn call(http: &Http, query: &[(&str, &str)]) -> Result<Option<Value>> {
    // Errors come back as JSON with a 4xx status, so the body matters more than the code.
    let res = http::send("Last.fm", http.api.get(API).query(query)).await?;
    let status = res.status().as_u16();
    let v: Value = res.json().await.map_err(|_| Error::Status("Last.fm".into(), status))?;
    match v["error"].as_i64() {
        None => Ok(Some(v)),
        Some(6) => Ok(None),
        Some(4 | 10 | 26) => {
            told("Last.fm didn't accept that API key. Check that it was copied in full and that your Last.fm Pro account is active.")
        }
        Some(29) => told("Last.fm asked Segue to slow down. Try again in a few minutes."),
        Some(_) => Err(Error::Status("Last.fm".into(), status)),
    }
}

pub fn parse(v: &Value) -> Vec<Neighbour> {
    let rows = v["similartracks"]["track"].as_array().into_iter().flatten();
    let list = rows
        .filter_map(|t| {
            Some(Neighbour {
                song: Song::new(t["artist"]["name"].as_str()?, t["name"].as_str()?),
                closeness: number(&t["match"])?,
                plays: number(&t["playcount"]),
            })
        })
        .collect();
    rescale(list, 1.0)
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|n: &f64| n.is_finite() && *n >= 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_numbers_in_either_form() {
        let v = serde_json::json!({"similartracks": {"track": [
            {"name": "Ray of Light", "match": "0.5", "playcount": "10", "artist": {"name": "Madonna"}},
            {"name": "Hung Up", "match": 0.25, "playcount": 20, "artist": {"name": "Madonna"}},
            {"name": "Broken", "artist": {}}]}});
        let n = parse(&v);
        assert_eq!(n.len(), 2);
        assert_eq!((n[0].closeness, n[1].closeness, n[1].plays), (1.0, 0.5, Some(20.0)));
        assert!(parse(&serde_json::json!({})).is_empty());
    }
}
