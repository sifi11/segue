//! Picks suggestions from what the seeds' neighbours have in common.
//!
//! Each seed is a voter, and its neighbours are the songs it votes for. Picks are made one at a time, and a
//! seed's vote counts for less once it has been given something it likes. That keeps the list in proportion: 20 metal
//! songs and 5 jazz songs get about 80% metal and 20% jazz, with no genres involved. See docs/adr/0002.

use crate::catalog::Neighbour;
use crate::song::{artist_key, is_variant};
use crate::Song;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const PER_ARTIST: usize = 3;

pub struct Seed {
    pub song: Song,
    pub neighbours: Vec<Neighbour>,
}

pub struct Options<'a> {
    pub count: usize,
    /// 0.0 stays close to the playlist, 1.0 reaches furthest from it.
    pub adventure: f64,
    /// Songs never to suggest, by key.
    pub exclude: &'a HashSet<String>,
    /// Artists with a song in the playlist, by key. The seeds can't tell: they may be a sample, and include liked songs.
    pub known_artists: &'a HashSet<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub song: Song,
    /// The seeds that led here, strongest first.
    pub because: Vec<String>,
    pub known_artist: bool,
}

struct Candidate {
    song: Song,
    artist: String,
    known: bool,
    votes: HashMap<usize, f64>,
    plays: Option<f64>,
}

pub fn rank(seeds: &[Seed], disliked: &[Seed], opts: &Options) -> Vec<Suggestion> {
    let adventure = opts.adventure.clamp(0.0, 1.0);
    let own: HashSet<String> = seeds.iter().chain(disliked).map(|s| s.song.key()).collect();

    let mut pool: HashMap<String, Candidate> = HashMap::new();
    for (i, seed) in seeds.iter().enumerate() {
        for n in &seed.neighbours {
            let key = n.song.key();
            if own.contains(&key) || opts.exclude.contains(&key) || !n.song.is_usable() {
                continue;
            }
            let c = pool.entry(key).or_insert_with(|| {
                let artist = artist_key(n.song.main_artist());
                Candidate {
                    song: n.song.clone(),
                    known: opts.known_artists.contains(&artist),
                    artist,
                    votes: HashMap::new(),
                    plays: None,
                }
            });
            if is_variant(&c.song.title) && !is_variant(&n.song.title) {
                c.song = n.song.clone();
            }
            let v = c.votes.entry(i).or_default();
            *v = v.max(n.closeness);
            c.plays = match (c.plays, n.plays) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
        }
    }

    // How strongly each candidate resembles something the user turned down.
    let mut dislike: HashMap<String, f64> = HashMap::new();
    for n in disliked.iter().flat_map(|d| &d.neighbours) {
        let d = dislike.entry(n.song.key()).or_default();
        *d = d.max(n.closeness);
    }

    let most = pool.values().filter_map(|c| c.plays).fold(0.0, f64::max).ln_1p();
    let mut list: Vec<(String, Candidate)> = pool.into_iter().collect();
    list.sort_by(|a, b| a.0.cmp(&b.0)); // the same input always gives the same list
    for (key, c) in &mut list {
        let fame = c.plays.map_or(0.5, |p| if most > 0.0 { p.ln_1p() / most } else { 0.5 });
        let mut factor = 1.0 - 0.7 * adventure * fame;
        if c.known {
            factor *= 1.0 + 0.5 * (1.0 - adventure);
        }
        factor *= 1.0 - 0.7 * dislike.get(key).copied().unwrap_or(0.0);
        if is_variant(&c.song.title) {
            factor *= 0.2;
        }
        // Staying close favours the nearest neighbours. Adventure flattens that, then takes a little off the
        // nearest ones, so that songs from the middle distance come first.
        let sharpness = 1.4 - 1.1 * adventure;
        c.votes
            .values_mut()
            .for_each(|v| *v = v.powf(sharpness) * (1.0 - 0.7 * adventure * *v) * factor);
    }

    let known_limit = (opts.count / 3).max(1);
    let mut known_used = 0;
    let mut per_artist: HashMap<String, usize> = HashMap::new();
    let mut given = vec![0.0; seeds.len()];
    let mut out = vec![];
    while out.len() < opts.count {
        let best = list
            .iter()
            .enumerate()
            .filter(|(_, (_, c))| per_artist.get(&c.artist).copied().unwrap_or(0) < PER_ARTIST && (!c.known || known_used < known_limit))
            .map(|(i, (_, c))| {
                let mut terms: Vec<f64> = c.votes.iter().map(|(&s, v)| v / (1.0 + given[s])).collect();
                terms.sort_by(f64::total_cmp); // summing in a fixed order keeps ties stable
                (i, terms.iter().sum::<f64>())
            })
            .fold(
                None,
                |best: Option<(usize, f64)>, x| if best.is_none_or(|b| x.1 > b.1) { Some(x) } else { best },
            );
        let Some((i, _)) = best else { break };
        let (_, c) = list.remove(i);
        let mut why: Vec<(usize, f64)> = c.votes.into_iter().collect();
        why.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        for (s, _) in &why {
            given[*s] += 1.0;
        }
        *per_artist.entry(c.artist).or_default() += 1;
        known_used += c.known as usize;
        out.push(Suggestion {
            song: c.song,
            because: why.iter().take(2).map(|(s, _)| seeds[*s].song.label()).collect(),
            known_artist: c.known,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(artist: &str, title: &str, closeness: f64, plays: f64) -> Neighbour {
        Neighbour {
            song: Song::new(artist, title),
            closeness,
            plays: Some(plays),
        }
    }

    fn pick(seeds: &[Seed], disliked: &[Seed], count: usize, adventure: f64) -> Vec<Suggestion> {
        let known_artists = seeds.iter().map(|s| artist_key(s.song.main_artist())).collect();
        rank(
            seeds,
            disliked,
            &Options {
                count,
                adventure,
                exclude: &HashSet::new(),
                known_artists: &known_artists,
            },
        )
    }

    /// `size` seeds whose neighbours overlap within the group.
    fn group(name: &str, size: usize) -> Vec<Seed> {
        (0..size)
            .map(|i| Seed {
                song: Song::new(&format!("{name}{i}"), "own"),
                neighbours: (0..30)
                    .map(|j| {
                        let k = (i * 3 + j) % 40;
                        n(&format!("{name} new{k}"), "song", 1.0 - j as f64 / 40.0, 100.0)
                    })
                    .collect(),
            })
            .collect()
    }

    #[test]
    fn keeps_the_playlists_proportions() {
        let mut seeds = group("metal", 20);
        seeds.extend(group("jazz", 5));
        let out = pick(&seeds, &[], 20, 0.0);
        let jazz = out.iter().filter(|s| s.song.main_artist().starts_with("jazz")).count();
        assert_eq!(out.len(), 20);
        assert!((3..=5).contains(&jazz), "expected about 4 jazz songs, got {jazz}");
    }

    #[test]
    fn never_repeats_the_input_and_limits_artists() {
        let mut neighbours: Vec<_> = (0..20).map(|i| n("Radiohead", &format!("R{i}"), 1.0, 100.0)).collect();
        neighbours.extend((0..20).map(|i| n("Blur", &format!("B{i}"), 0.5, 100.0)));
        neighbours.extend((0..20).map(|i| n(&format!("Other{i}"), "O", 0.4, 100.0)));
        neighbours.push(n("Radiohead", "Creep (Live)", 1.0, 100.0));
        let out = pick(
            &[Seed {
                song: Song::new("Radiohead", "Creep"),
                neighbours,
            }],
            &[],
            12,
            0.0,
        );
        let by = |a: &str| out.iter().filter(|s| s.song.main_artist() == a).count();
        assert_eq!((out.len(), by("Radiohead"), by("Blur")), (12, 3, 3));
        assert!(out.iter().all(|s| !s.song.title.starts_with("Creep")));
        assert_eq!(out[0].because, ["Creep by Radiohead"]);
    }

    #[test]
    fn known_artists_stay_under_a_third() {
        let seeds: Vec<Seed> = (0..10)
            .map(|i| Seed {
                song: Song::new(&format!("Band{i}"), "own"),
                neighbours: (0..3)
                    .map(|j| n(&format!("Band{i}"), &format!("more{j}"), 1.0, 1.0))
                    .chain((0..5).map(|j| n(&format!("New{i}{j}"), "x", 0.3, 1.0)))
                    .collect(),
            })
            .collect();
        let known = |out: Vec<Suggestion>| out.iter().filter(|s| s.known_artist).count();
        assert_eq!(known(pick(&seeds, &[], 15, 0.0)), 5);
    }

    #[test]
    fn adventure_moves_away_from_the_famous_and_familiar() {
        let neighbours = vec![
            n("Same", "hit", 1.0, 1e7),
            n("Famous", "hit", 0.9, 1e7),
            n("Unknown", "gem", 0.6, 50.0),
        ];
        let seeds = [Seed {
            song: Song::new("Same", "own"),
            neighbours,
        }];
        assert_eq!(pick(&seeds, &[], 1, 0.0)[0].song.main_artist(), "Same");
        assert_eq!(pick(&seeds, &[], 1, 1.0)[0].song.main_artist(), "Unknown");
    }

    #[test]
    fn dislikes_push_similar_songs_down() {
        let seeds = [Seed {
            song: Song::new("A", "a"),
            neighbours: vec![n("B", "b", 1.0, 1.0), n("C", "c", 0.8, 1.0), n("D", "d", 0.9, 1.0)],
        }];
        let no = [Seed {
            song: Song::new("D", "d"),
            neighbours: vec![n("B", "b", 1.0, 1.0)],
        }];
        let out = pick(&seeds, &no, 5, 0.0);
        assert_eq!(out.iter().map(|s| s.song.main_artist()).collect::<Vec<_>>(), ["C", "B"]);
    }
}
