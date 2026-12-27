//! Services Segue asks about songs.

pub mod itunes;
pub mod lastfm;
pub mod listenbrainz;

use crate::Song;

/// A song people also play, as reported for one seed.
#[derive(Debug, Clone)]
pub struct Neighbour {
    pub song: Song,
    /// 1.0 for the closest song reported, falling towards 0.
    pub closeness: f64,
    /// Listens, when the service reports them.
    pub plays: Option<f64>,
}

/// Rescales so that the closest neighbour is 1.0, which makes services and seeds comparable.
pub(crate) fn rescale(mut list: Vec<Neighbour>, top: f64) -> Vec<Neighbour> {
    let max = list.iter().map(|n| n.closeness).fold(0.0, f64::max);
    if max > 0.0 {
        list.iter_mut().for_each(|n| n.closeness = n.closeness / max * top);
    }
    list
}
