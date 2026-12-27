<p align="center"><img src="assets/icon.svg" width="96" height="96" alt=""></p>
<h1 align="center">Segue</h1>
<p align="center">Give it a playlist. It finds songs that fit.</p>

![Segue with a playlist on the left and suggestions on the right](assets/screenshot.png)

Segue is a desktop app for Linux, Windows and macOS. Paste links from Spotify, YouTube or Pandora, or drop in MP3s, in any mix. Choose how many songs you want and how adventurous to be, and it suggests more. You don't log in to anything, and your playlists stay on your computer.

## Install

Download Segue from the [latest release](https://github.com/sifi11/segue/releases/latest).

| System | File | First time you open it |
| --- | --- | --- |
| Windows | `.exe` or `.msi` | Choose **More info**, then **Run anyway** |
| macOS | `.dmg` | Open it once, then go to **System Settings → Privacy & Security** and choose **Open Anyway** |
| Linux | `.AppImage`, `.deb` or `.rpm` | For the AppImage, run `chmod +x` on it first |

Windows and macOS show a warning because the app isn't signed.

## Use

1. Paste links, one per line, and press **Add songs**. You can also type `Artist - Title`, or drop audio files or a folder on the window.
2. Fix any song marked in orange. Segue couldn't confirm its name.
3. Set the slider and the number of songs, then press **Find songs**.
4. Play a preview, or open the song on Spotify, Pandora or YouTube.
5. Rate songs up or down and press **Find more**. Ratings only affect the playlist they were made in.

### Last.fm key (optional)

You don't need a key. Segue gets its listening data from [ListenBrainz](https://listenbrainz.org), which is free.

If you pay for [Last.fm Pro](https://www.last.fm/pro), you can also add a [Last.fm API key](https://www.last.fm/api/account/create) at the bottom left, and Segue will use both. Since December 2026, [Last.fm's terms](https://www.last.fm/api/tos) require an active Pro account for this.

## How it picks

Segue looks up which songs are played by people who play yours. Each of your songs votes for its neighbours, and its vote counts for less once it has supported a pick. A playlist that is 80% metal and 20% jazz gets suggestions in about the same proportion.

Artists you already have get a boost that fades as you move the slider towards adventurous. They fill at most a third of the list, and no artist gets more than three songs in one search.

## Limits

- Spotify shows only the first 100 songs of a playlist. Segue tells you when that happens.
- Links must be public. Pandora only works in the US, and its stations have no song list to read.
- Segue reads the public pages of these services. If one changes its page, that service's links stop working until Segue is updated.
- Songs with few logged plays lead to few suggestions.
- Some songs have no preview. On Linux, previews need the `gst-libav` package (`gstreamer1.0-libav` on Debian and Ubuntu).

## What it sends

Song titles and artists go to ListenBrainz, to Last.fm if you added a key, and to Apple when you play a preview. Links go to the service they belong to. Audio files are never uploaded: only their tags and file names are read.

## Build

You need [Rust](https://rustup.rs), Node 22 or later, and the [Tauri prerequisites](https://tauri.app/start/prerequisites/) for your system.

```sh
npm install
npm run tauri dev      # run it
npm run tauri build    # make an installer
cargo test --workspace # run the tests
```

To try suggestions from a terminal:

```sh
cargo run -p segue-core --example try -- "https://open.spotify.com/playlist/..."
```

The code that reads links, changes playlists and picks songs is in `crates/segue-core`. The app around it is in `src-tauri`, which holds and saves the playlists, and `src`, which draws them. [GLOSSARY.md](GLOSSARY.md) explains the terms used in the code, and [docs/adr](docs/adr) records the main decisions.

## Credits

Listening data comes from [ListenBrainz](https://listenbrainz.org) and [Last.fm](https://www.last.fm). Previews are provided courtesy of iTunes. Segue isn't affiliated with any of the services it works with.

[MIT licence](LICENSE)
