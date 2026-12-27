import { Channel, invoke } from "@tauri-apps/api/core";

export interface Song {
  title: string;
  artists: string[];
  origin: string;
  needsCheck: boolean;
}

export interface Suggestion {
  song: Song;
  because: string[];
  knownArtist: boolean;
  vote?: "up" | "down";
}

export interface Playlist {
  id: string;
  name: string;
  songs: Song[];
  suggestions: Suggestion[];
  /** Turned down before, kept so they never come back. */
  disliked: Song[];
  count: number;
  adventure: number;
}

export interface Import {
  songs: Song[];
  notes: string[];
}

export interface Outcome {
  suggestions: Suggestion[];
  obscure: string[];
  sampled: number | null;
}

export interface Preview {
  url: string;
  storeUrl: string;
}

function channel(onProgress: (text: string) => void) {
  const c = new Channel<string>();
  c.onmessage = onProgress;
  return c;
}

export const api = {
  readText: (text: string, on: (t: string) => void) => invoke<Import>("read_text", { text, progress: channel(on) }),
  readFiles: (paths: string[], on: (t: string) => void) => invoke<Import>("read_files", { paths, progress: channel(on) }),
  findSongs: (
    request: { songs: Song[]; liked: Song[]; disliked: Song[]; shown: Song[]; count: number; adventure: number },
    on: (t: string) => void,
  ) => invoke<Outcome>("find_songs", { request, progress: channel(on) }),
  preview: (song: Song) => invoke<Preview | null>("preview", { song }),
  spotifyPage: (song: Song) => invoke<string | null>("spotify_page", { song }),
  loadPlaylists: () => invoke<Playlist[]>("load_playlists"),
  savePlaylists: (playlists: Playlist[]) => invoke<void>("save_playlists", { playlists }),
  hasKey: () => invoke<boolean>("has_key"),
  setKey: (key: string) => invoke<void>("set_key", { key }),
};
