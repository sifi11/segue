//! Reads the links or audio files given as arguments and prints suggestions:
//! cargo run -p segue-core --example try -- <link or file>...
use segue_core::{http::Http, import, suggest::*};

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
    let key = std::env::var("LASTFM_KEY").ok();
    let cache = Cache::default();
    for adventure in [0.0, 1.0] {
        let req = Request {
            songs: got.songs.clone(),
            liked: vec![],
            disliked: vec![],
            shown: vec![],
            count: 12,
            adventure,
        };
        match suggest(&http, &cache, key.as_deref(), req, |_| {}).await {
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
