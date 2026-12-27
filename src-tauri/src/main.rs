#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod store;

use segue_core::catalog::{itunes, lastfm, listenbrainz};
use segue_core::http::Http;
use segue_core::import::{self, Import};
use segue_core::suggest::{suggest, Cache, Outcome, Request};
use segue_core::Song;
use std::path::PathBuf;
use store::Store;
use tauri::ipc::Channel;
use tauri::{Manager, State};

type Reply<T> = Result<T, String>;

#[tauri::command]
async fn read_text(http: State<'_, Http>, text: String, progress: Channel<String>) -> Reply<Import> {
    Ok(import::read_text(&http, &text, |p| drop(progress.send(p))).await)
}

#[tauri::command]
async fn read_files(http: State<'_, Http>, paths: Vec<PathBuf>, progress: Channel<String>) -> Reply<Import> {
    Ok(import::read_files(&http, paths, |p| drop(progress.send(p))).await)
}

#[tauri::command]
async fn find_songs(
    http: State<'_, Http>,
    cache: State<'_, Cache>,
    store: State<'_, Store>,
    request: Request,
    progress: Channel<String>,
) -> Reply<Outcome> {
    let key = store.key();
    suggest(&http, &cache, key.as_deref(), request, |p| drop(progress.send(p)))
        .await
        .map_err(|e| e.to_string())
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
fn load_playlists(store: State<'_, Store>) -> Reply<serde_json::Value> {
    store.playlists()
}

#[tauri::command]
fn save_playlists(store: State<'_, Store>, playlists: serde_json::Value) -> Reply<()> {
    store.save_playlists(&playlists)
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
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(Http::default())
        .manage(Cache::default())
        .setup(|app| {
            app.manage(Store::open(app.path().app_data_dir()?)?);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            read_text,
            read_files,
            find_songs,
            preview,
            spotify_page,
            load_playlists,
            save_playlists,
            has_key,
            set_key
        ])
        .run(tauri::generate_context!())
        .expect("Segue couldn't start");
}
