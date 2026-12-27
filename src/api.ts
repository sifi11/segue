import { Channel, invoke } from "@tauri-apps/api/core";

export interface Song {
  title: string;
  artists: string[];
  origin: string;
  needsCheck: boolean;
}

export type Rating = "up" | "down";

export interface ListedSong extends Song {
  id: number;
  /** Has both a title and an artist, so a search can use it. */
  usable: boolean;
}

export interface Suggestion {
  id: number;
  song: Song;
  because: string[];
  rating: Rating | null;
}

/** A playlist as it stood at the last change. The app holds the real one: to change it, send a `Change`. */
export interface Playlist {
  id: number;
  name: string;
  songs: ListedSong[];
  suggestions: Suggestion[];
  count: number;
  adventure: number;
}

export type Change =
  | { kind: "name"; name: string }
  | { kind: "count"; count: number }
  | { kind: "adventure"; adventure: number }
  | { kind: "editSong"; id: number; title: string; artist: string }
  | { kind: "removeSong"; id: number }
  /** Giving the same rating again takes it back. */
  | { kind: "rate"; id: number; rating: Rating };

export interface Changed {
  playlist: Playlist;
  /** Things the user should know, ready to show. */
  notes: string[];
}

export interface Imported extends Changed {
  /** How many songs were read, whether or not they were new. */
  read: number;
}

export interface Preview {
  url: string;
  storeUrl: string;
}

function channel(onProgress: OnProgress) {
  const c = new Channel<string>();
  c.onmessage = onProgress;
  return c;
}

type OnProgress = (text: string) => void;

/** Jobs and changes answer null when their playlist has been deleted. */
export const api = {
  addText: (playlist: number, text: string, on: OnProgress) => invoke<Imported | null>("add_text", { playlist, text, progress: channel(on) }),
  addFiles: (playlist: number, paths: string[], on: OnProgress) => invoke<Imported | null>("add_files", { playlist, paths, progress: channel(on) }),
  findSongs: (playlist: number, on: OnProgress) => invoke<Changed | null>("find_songs", { playlist, progress: channel(on) }),
  playlists: () => invoke<Playlist[]>("playlists"),
  blankPlaylist: () => invoke<Playlist>("blank_playlist"),
  deletePlaylist: (playlist: number) => invoke<{ playlists: Playlist[]; notes: string[] }>("delete_playlist", { playlist }),
  changePlaylist: (playlist: number, change: Change) => invoke<Changed | null>("change_playlist", { playlist, change }),
  preview: (song: Song) => invoke<Preview | null>("preview", { song }),
  spotifyPage: (song: Song) => invoke<string | null>("spotify_page", { song }),
  hasKey: () => invoke<boolean>("has_key"),
  setKey: (key: string) => invoke<void>("set_key", { key }),
};
