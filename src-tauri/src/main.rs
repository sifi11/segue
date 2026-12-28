#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod store;

use segue_core::catalog::{itunes, lastfm, listenbrainz};
use segue_core::http::Http;
use segue_core::import::{self, Import};
use segue_core::neighbours::Neighbours;
use segue_core::playlist::{Change, Id, Playlist, View};
use segue_core::suggest::suggest;
use segue_core::Song;
use serde::Serialize;
use std::path::PathBuf;
use store::{Changed, Listing, Store};
use tauri::ipc::Channel;
use tauri::{Manager, State};

type Reply<T> = Result<T, String>;

#[derive(Serialize)]
struct Imported {
    #[serde(flatten)]
    changed: Changed,
    /// How many songs were read, whether or not they were new.
    read: usize,
}

fn add(store: &Store, id: Id, import: Import) -> Option<Imported> {
    let read = import.songs.len();
    let changed = store.change(id, |p| p.add(import))?;
    Some(Imported { changed, read })
}

// Jobs answer with nothing when their playlist was deleted while they ran.

#[tauri::command]
async fn add_text(
    http: State<'_, Http>,
    store: State<'_, Store>,
    playlist: Id,
    text: String,
    progress: Channel<String>,
) -> Reply<Option<Imported>> {
    let import = import::read_text(&http, &text, |p| drop(progress.send(p))).await;
    Ok(add(&store, playlist, import))
}

#[tauri::command]
async fn add_files(
    http: State<'_, Http>,
    store: State<'_, Store>,
    playlist: Id,
    paths: Vec<PathBuf>,
    progress: Channel<String>,
) -> Reply<Option<Imported>> {
    let import = import::read_files(&http, paths, |p| drop(progress.send(p))).await;
    Ok(add(&store, playlist, import))
}

#[tauri::command]
async fn find_songs(
    neighbours: State<'_, Neighbours>,
    store: State<'_, Store>,
    playlist: Id,
    progress: Channel<String>,
) -> Reply<Option<Changed>> {
    let Some(request) = store.read(playlist, Playlist::request) else {
        return Ok(None);
    };
    let key = store.key();
    let outcome = suggest(&neighbours, key.as_deref(), request, |p| drop(progress.send(p)))
        .await
        .map_err(|e| e.to_string())?;
    Ok(store.change(playlist, |p| p.take(outcome)))
}

#[tauri::command]
fn playlists(store: State<'_, Store>) -> Vec<View> {
    store.views()
}

#[tauri::command]
fn blank_playlist(store: State<'_, Store>) -> View {
    store.blank()
}

#[tauri::command]
fn delete_playlist(store: State<'_, Store>, playlist: Id) -> Listing {
    store.delete(playlist)
}

#[tauri::command]
fn change_playlist(store: State<'_, Store>, playlist: Id, change: Change) -> Option<Changed> {
    store.change(playlist, |p| {
        p.change(change);
        vec![]
    })
}

#[tauri::command]
async fn preview(http: State<'_, Http>, song: Song) -> Reply<Option<itunes::Preview>> {
    itunes::preview(&http, &song).await.map_err(|e| e.to_string())
}

/// The song's own Spotify page, when ListenBrainz knows it.
#[tauri::command]
async fn spotify_page(http: State<'_, Http>, song: Song) -> Reply<Option<String>> {
    let id = listenbrainz::spotify_id(&http, &song).await.map_err(|e| e.to_string())?;
    Ok(id.map(|id| format!("https://open.spotify.com/track/{id}")))
}

#[tauri::command]
fn has_key(store: State<'_, Store>) -> bool {
    store.key().is_some()
}

/// Saves the Last.fm key after checking that Last.fm accepts it. An empty key removes it.
#[tauri::command]
async fn set_key(http: State<'_, Http>, store: State<'_, Store>, key: String) -> Reply<()> {
    let key = key.trim();
    if !key.is_empty() {
        lastfm::check_key(&http, key).await.map_err(|e| e.to_string())?;
    }
    store.set_key(key)
}

fn main() {
    let http = Http::default();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(Neighbours::new(http.clone()))
        .manage(http)
        .setup(|app| {
            app.manage(Store::open(app.path().app_data_dir()?)?);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            add_text,
            add_files,
            find_songs,
            playlists,
            blank_playlist,
            delete_playlist,
            change_playlist,
            preview,
            spotify_page,
            has_key,
            set_key
        ])
        .run(tauri::generate_context!())
        .expect("Segue couldn't start");
}
