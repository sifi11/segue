//! Reads the links or audio files given as arguments and prints suggestions:
//! cargo run -p segue-core --example try -- <link or file>...
use segue_core::playlist::{Change, Playlist};
use segue_core::{http::Http, import, neighbours::Neighbours, suggest::suggest};

#[tokio::main]
async fn main() {
    let http = Http::default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let got = if args.iter().all(|a| std::path::Path::new(a).exists()) {
        import::read_files(&http, args.iter().map(Into::into).collect(), |p| eprintln!("{p}")).await
    } else {
        import::read_text(&http, &args.join("\n"), |p| eprintln!("{p}")).await
    };
    println!(
        "{} songs, {} unsure, notes: {:?}",
        got.songs.len(),
        got.songs.iter().filter(|s| s.needs_check).count(),
        got.notes
    );
    got.songs
        .iter()
        .filter(|s| s.needs_check)
        .take(8)
        .for_each(|s| println!("  ? {}", s.label()));
    let mut playlist = Playlist::default();
    playlist.add(got);
    playlist.change(Change::Count { count: 12 });
    let key = std::env::var("LASTFM_KEY").ok();
    let neighbours = Neighbours::new(http);
    for adventure in [0.0, 1.0] {
        playlist.change(Change::Adventure { adventure });
        match suggest(&neighbours, key.as_deref(), playlist.request(), |_| {}).await {
            Ok(o) => {
                println!("adventure {adventure}: {} obscure", o.obscure.len());
                o.suggestions.iter().for_each(|s| {
                    println!(
                        "  {:<50} {}{}",
                        s.song.label(),
                        if s.known_artist { "* " } else { "" },
                        s.because.join(" + ")
                    )
                });
            }
            Err(e) => println!("error: {e}"),
        }
    }
}
