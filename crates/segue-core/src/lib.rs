//! Reads songs from links and files, and suggests songs that fit alongside them.
//! See GLOSSARY.md for the vocabulary used here.

pub mod catalog;
mod confirm;
pub mod http;
pub mod import;
pub mod neighbours;
pub mod playlist;
pub mod rank;
pub mod song;
pub mod sources;
pub mod suggest;

pub use song::Song;
