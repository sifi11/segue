import "@fontsource-variable/bricolage-grotesque";
import "./style.css";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, type Change, type Changed, type Imported, type ListedSong, type Playlist, type Rating, type Song, type Suggestion } from "./api";
import { h, icon } from "./dom";
import { Player } from "./player";

const KEY_PAGE = "https://www.last.fm/api/account/create";
const app = document.querySelector<HTMLDivElement>("#app")!;

/** The playlists as last sent by the app. `take` swaps in newer ones, so hold on to ids, not to these objects. */
let playlists: Playlist[] = [];
let current: Playlist;
let hasKey = false;
/** What the app is doing right now. Belongs to one playlist, so switching away doesn't misplace the result. */
let busy: { on: number; what: "import" | "find"; text: string } | null = null;
let notes: { on: number; from: "import" | "find"; text: string }[] = [];
let draft = "";

const player = new Player((text) => note("find", text));

const artistsOf = (s: Song) => s.artists.join(", ");
const message = (e: unknown) => (typeof e === "string" ? e : "Something went wrong. Try again.");

function note(from: "import" | "find", text: string, on = current.id) {
  notes.push({ on, from, text });
  render();
}

/** Swaps in a changed playlist and keeps what there is to say about it. Draws nothing. */
function take(changed: Changed | null, from: "import" | "find") {
  if (!changed) return;
  const { playlist } = changed;
  playlists = playlists.map((p) => (p.id === playlist.id ? playlist : p));
  if (current.id === playlist.id) current = playlist;
  notes.push(...changed.notes.map((text) => ({ on: playlist.id, from, text })));
}

/* Actions */

/** Changes go one at a time, so that a search started right after one includes it. */
let settled: Promise<unknown> = Promise.resolve();

/** True when there is something new to say, which only a full `render` shows. */
function change(what: Change, on = current.id): Promise<boolean> {
  const done = settled.then(async () => {
    const before = notes.length;
    try {
      take(await api.changePlaylist(on, what), "import");
    } catch (e) {
      notes.push({ on, from: "import", text: message(e) });
    }
    return notes.length > before;
  });
  settled = done;
  return done;
}

const changeAndDraw = (what: Change) => change(what).then(render);

async function bringIn(read: (on: number, progress: (t: string) => void) => Promise<Imported | null>) {
  if (busy) return;
  const on = current.id;
  const job = (busy = { on, what: "import", text: "Reading" });
  notes = notes.filter((n) => n.on !== on);
  render();
  try {
    const got = await read(on, (t) => {
      job.text = t;
      showProgress();
    });
    take(got, "import");
  } catch (e) {
    notes.push({ on, from: "import", text: message(e) });
  } finally {
    busy = null;
    render();
  }
}

const addDraft = () => bringIn(async (id, on) => {
  const text = draft;
  const got = await api.addText(id, text, on);
  // Anything typed in the meantime hasn't been read yet, so it stays.
  if (got?.read && draft === text) draft = "";
  return got;
});

async function chooseFiles() {
  const picked = await open({ multiple: true, filters: [{ name: "Audio", extensions: ["mp3", "m4a", "flac", "ogg", "opus", "wav", "aac"] }] });
  if (picked?.length) await bringIn((id, on) => api.addFiles(id, picked, on));
}

async function find() {
  if (busy) return;
  const on = current.id;
  const job = (busy = { on, what: "find", text: "Starting" });
  notes = notes.filter((n) => n.on !== on || n.from === "import");
  player.stop();
  render();
  try {
    await settled;
    take(await api.findSongs(on, (t) => {
      job.text = t;
      showProgress();
    }), "find");
  } catch (e) {
    notes.push({ on, from: "find", text: message(e) });
  } finally {
    busy = null;
    render();
    document.querySelector(".results")?.scrollTo({ top: 0 });
  }
}

async function startBlank() {
  try {
    const fresh = await api.blankPlaylist();
    if (!playlists.some((p) => p.id === fresh.id)) playlists.push(fresh);
    current = playlists.find((p) => p.id === fresh.id)!;
    draft = "";
    player.stop();
    render();
  } catch (e) {
    note("import", message(e));
  }
}

async function remove(gone: Playlist) {
  try {
    await settled;
    const left = await api.deletePlaylist(gone.id);
    playlists = left.playlists;
    current = playlists.find((p) => p.id === current.id) ?? playlists[0];
    notes.push(...left.notes.map((text) => ({ on: current.id, from: "import" as const, text })));
    player.stop();
    render();
  } catch (e) {
    note("import", message(e));
  }
}

function go(url: string) {
  openUrl(url).catch(() => note("find", "Your browser didn't open. Check your default browser and try again."));
}

async function openOn(service: "Spotify" | "Pandora" | "YouTube", song: Song) {
  const words = encodeURIComponent(`${song.artists[0] ?? ""} ${song.title}`);
  if (service === "YouTube") return go(`https://www.youtube.com/results?search_query=${words}`);
  if (service === "Pandora") return go(`https://www.pandora.com/search/${words}/all`);
  const page = await Promise.race([api.spotifyPage(song).catch(() => null), new Promise<null>((r) => setTimeout(r, 4000, null))]);
  go(page ?? `https://open.spotify.com/search/${words}`);
}

/* Views */

function sidebar() {
  const list = h("ul", { className: "playlists" });
  for (const p of playlists) {
    const pick = h("button", { className: "pick", onclick: () => ((current = p), (draft = ""), player.stop(), render()) }, p.name || "Untitled playlist");
    if (p === current) pick.setAttribute("aria-current", "true");
    list.append(h("li", {}, pick, h("span", { className: "tally" }, String(p.songs.length))));
  }
  return h(
    "nav",
    { className: "sidebar", aria: { label: "Playlists" } },
    h("div", { className: "brand" }, "Segue"),
    list,
    h("button", { className: "quiet", onclick: startBlank }, "New playlist"),
    h("div", { className: "grow" }),
    h("button", { className: "quiet", onclick: settings }, hasKey ? "Last.fm key" : "Last.fm key (optional)"),
  );
}

function notices(from: "import" | "find") {
  const mine = notes.filter((n) => n.on === current.id && n.from === from);
  if (!mine.length) return null;
  return h("ul", { className: "notes", aria: { live: "polite" } }, ...mine.map((n) =>
    h("li", {}, h("span", {}, n.text), h("button", { className: "bare", title: "Dismiss", aria: { label: "Dismiss" }, onclick: () => ((notes = notes.filter((x) => x !== n)), render()) }, icon("close")))));
}

function progress(what: "import" | "find") {
  if (busy?.on !== current.id || busy.what !== what) return null;
  return h("p", { className: "progress", aria: { live: "polite" } }, busy.text);
}

function showProgress() {
  const el = document.querySelector(".progress");
  if (el && busy?.on === current.id) el.textContent = busy.text;
}

function songRow(s: ListedSong) {
  const row = h("li", { className: "song" });
  const show = () => {
    row.classList.toggle("unsure", s.needsCheck || !s.usable);
    row.replaceChildren(
      h("button", { className: "words", title: "Edit", onclick: edit },
        h("strong", {}, s.title || "No title"),
        h("span", {}, artistsOf(s) || "No artist yet"),
        (!s.usable || s.needsCheck) && h("em", {}, s.usable ? "Couldn't confirm this one. Select to fix it." : "Couldn't match. Select to add the artist.")),
      h("button", { className: "bare", title: "Remove", aria: { label: `Remove ${s.title}` }, onclick: () => changeAndDraw({ kind: "removeSong", id: s.id }) }, icon("close")),
    );
  };
  const edit = () => {
    const title = h("input", { value: s.title, placeholder: "Title", aria: { label: "Title" } });
    const artist = h("input", { value: artistsOf(s), placeholder: "Artist", aria: { label: "Artist" } });
    const form = h("form", {
      onsubmit: (e: SubmitEvent) => {
        e.preventDefault();
        changeAndDraw({ kind: "editSong", id: s.id, title: title.value, artist: artist.value });
      },
      onkeydown: (e: KeyboardEvent) => e.key === "Escape" && show(),
    }, title, artist, h("button", { type: "submit" }, "Save"), h("button", { type: "button", className: "quiet", onclick: show }, "Cancel"));
    row.replaceChildren(form);
    (s.artists.length ? title : artist).focus();
  };
  show();
  return row;
}

function input() {
  const reading = busy?.on === current.id && busy.what === "import";
  const box = h("textarea", {
    id: "links",
    rows: 3,
    value: draft,
    placeholder: "Spotify, YouTube or Pandora links, or Artist - Title",
    oninput: () => ((draft = box.value), (add.disabled = !draft.trim() || !!busy)),
    onkeydown: (e: KeyboardEvent) => {
      if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && draft.trim()) {
        e.preventDefault();
        addDraft();
      }
    },
  });
  const add = h("button", { disabled: !draft.trim() || !!busy, onclick: addDraft }, reading ? "Adding…" : "Add songs");
  const name = h("input", { className: "name", value: current.name, placeholder: "Untitled playlist", aria: { label: "Playlist name" }, onchange: () => changeAndDraw({ kind: "name", name: name.value }) });
  const unsure = current.songs.filter((s) => s.needsCheck || !s.usable);
  const sorted = [...unsure, ...current.songs.filter((s) => !unsure.includes(s))];
  return h("section", { className: "input", aria: { label: "Your songs" } },
    h("div", { className: "title" }, name,
      playlists.length > 1 && h("button", { className: "quiet small", onclick: confirmRemove }, "Delete")),
    h("label", { htmlFor: "links" }, "Paste links, one per line"),
    box,
    h("div", { className: "row" }, add, h("button", { className: "quiet", disabled: !!busy, onclick: chooseFiles }, "Choose audio files")),
    progress("import"),
    notices("import"),
    current.songs.length > 0
      ? h("h2", {}, `${current.songs.length} ${current.songs.length === 1 ? "song" : "songs"}`, unsure.length > 0 && h("small", {}, `${unsure.length} to check`))
      : h("p", { className: "hint" }, "You can also drop MP3s or a music folder anywhere in this window."),
    h("ul", { className: "songs" }, ...sorted.map(songRow)));
}

function confirmRemove() {
  const gone = current;
  const dialog = h("dialog", { onclose: () => dialog.remove() },
    h("h2", {}, `Delete ${gone.name || "this playlist"}?`),
    h("p", {}, "Its songs, suggestions and ratings will be removed from this computer."),
    h("div", { className: "row" },
      h("button", {
        onclick: () => {
          dialog.close();
          remove(gone);
        },
      }, "Delete playlist"),
      h("button", { className: "quiet", onclick: () => dialog.close() }, "Keep it")));
  document.body.append(dialog);
  dialog.showModal();
}

/** The adventure slider, drawn as a crossfade between what you know and what you don't. */
function crossfader() {
  const slider = h("input", {
    type: "range", id: "adventure", min: "0", max: "100", value: String(Math.round(current.adventure * 100)),
    oninput: () => ((current.adventure = Number(slider.value) / 100), paint()),
    onchange: () => change({ kind: "adventure", adventure: Number(slider.value) / 100 }).then((news) => news && render()),
  });
  const wrap = h("div", { className: "fader" }, h("label", { htmlFor: "adventure" }, "Familiar"), h("div", { className: "track" }, slider), h("label", { htmlFor: "adventure" }, "Adventurous"));
  const paint = () => {
    wrap.style.setProperty("--mix", String(current.adventure));
    slider.setAttribute("aria-valuetext", `${slider.value}% adventurous`);
  };
  paint();
  return wrap;
}

function controls() {
  const ready = current.songs.some((s) => s.usable);
  const count = h("input", {
    type: "number", id: "count", min: "1", max: "100", value: String(current.count),
    onchange: () => {
      const wanted = Math.min(100, Math.max(1, Math.round(Number(count.value)) || 20));
      count.value = String(wanted);
      change({ kind: "count", count: wanted }).then((news) => news && render());
    },
  });
  const finding = busy?.on === current.id && busy.what === "find";
  return h("div", { className: "controls" },
    crossfader(),
    h("div", { className: "row" },
      h("label", { htmlFor: "count" }, "How many"), count,
      h("button", { className: "primary", disabled: !ready || !!busy, onclick: () => { count.blur(); find(); } }, finding ? "Finding songs…" : current.suggestions.length ? "Find more" : "Find songs")));
}

function suggestionRow(s: Suggestion) {
  const id = `${s.song.artists[0]}|${s.song.title}`;
  const store = h("span", { className: "store" });
  const play = h("button", {
    className: "play",
    onclick: () => player.toggle(id, s.song, (state) => {
      play.replaceChildren(icon(state === "idle" ? "play" : "pause"));
      play.dataset.state = state;
      play.setAttribute("aria-label", `${state === "idle" ? "Preview" : "Stop"} ${s.song.title}`);
      play.title = state === "idle" ? "Preview" : "Stop";
    }, (url) => {
      // Apple asks for this credit and store link next to its previews.
      store.replaceChildren(url
        ? h("button", { className: "link", onclick: () => go(url) }, "Preview provided courtesy of iTunes. Get it on iTunes")
        : "No preview for this one. Try a link.");
    }),
    title: "Preview",
    aria: { label: `Preview ${s.song.title}` },
  }, icon("play"));
  // Rating updates this row in place, so a preview keeps playing while you rate it.
  const rate = async (rating: Rating) => {
    const on = current.id;
    const news = await change({ kind: "rate", id: s.id, rating }, on);
    if (current.id !== on) return;
    const now = current.suggestions.find((x) => x.id === s.id);
    if (news || !now || !row.isConnected) return render();
    row.className = `suggestion ${now.rating ?? ""}`;
    thumbs.forEach((t, i) => t.setAttribute("aria-pressed", String(now.rating === (i ? "down" : "up"))));
    document.querySelector<HTMLElement>(".rated")!.hidden = !current.suggestions.some((x) => x.rating);
  };
  const thumbs = (["up", "down"] as const).map((way) => h("button", {
    className: `thumb ${way}`,
    onclick: () => rate(way),
    title: way === "up" ? "More like this" : "Less like this",
    aria: { label: `${way === "up" ? "More" : "Less"} like ${s.song.title}`, pressed: String(s.rating === way) },
  }, icon("up")));
  const row = h("li", { className: `suggestion ${s.rating ?? ""}` },
    play,
    h("div", { className: "words" },
      h("strong", {}, s.song.title),
      h("span", {}, artistsOf(s.song)),
      h("small", {}, `Because you have ${s.because.join(" and ")}`),
      store),
    h("div", { className: "actions" },
      h("div", { className: "links" }, ...(["Spotify", "Pandora", "YouTube"] as const).map((name) =>
        h("button", { className: "service", aria: { label: `Open ${s.song.title} on ${name}` }, onclick: () => openOn(name, s.song) }, name))),
      ...thumbs));
  row.dataset.key = `${current.id}/${s.id}`; // ids are only unique within a playlist
  return row;
}

function output() {
  const list = current.suggestions;
  return h("section", { className: "output", aria: { label: "Suggestions" } },
    controls(),
    progress("find"),
    notices("find"),
    h("div", { className: "results" },
      list.length
        ? h("ul", {}, ...list.map(suggestionRow))
        : h("p", { className: "hint" }, current.songs.length ? "Set the slider and how many songs you want, then find songs." : "Add some songs first, then find more that fit."),
      h("p", { className: "hint rated", hidden: !list.some((s) => s.rating) }, "Your ratings shape the next search. Press Find more to use them.")));
}

function settings() {
  const key = h("input", { id: "key", autocomplete: "off", spellcheck: false, placeholder: hasKey ? "Saved. Paste a new key to replace it" : "32 letters and numbers" });
  const problem = h("p", { className: "problem", aria: { live: "polite" } });
  const store = async (value: string) => {
    saveKey.disabled = true;
    problem.textContent = "";
    try {
      await api.setKey(value);
      hasKey = !!value;
      dialog.close();
      render();
    } catch (e) {
      problem.textContent = message(e);
    } finally {
      saveKey.disabled = false;
    }
  };
  const saveKey = h("button", { type: "submit" }, "Save key");
  const dialog = h("dialog", { onclose: () => dialog.remove() },
    h("form", { onsubmit: (e: SubmitEvent) => { e.preventDefault(); if (key.value.trim()) store(key.value.trim()); } },
      h("h2", {}, "Last.fm key (optional)"),
      h("p", {}, "Last.fm knows which songs the same people play, which improves suggestions. You don't need this: Segue already uses ListenBrainz, which is free. Last.fm only allows it with a paid Last.fm Pro account. If you have one, you can add your key here. It stays on this computer."),
      h("button", { type: "button", className: "link", onclick: () => go(KEY_PAGE) }, "Get a key from Last.fm (needs Pro)"),
      h("p", { className: "hint" }, "Fill in a name and your email there, and leave the rest empty. Copy the line called API key."),
      h("label", { htmlFor: "key" }, "API key"), key, problem,
      h("div", { className: "row" }, saveKey,
        h("button", { type: "button" as const, className: "quiet", onclick: () => dialog.close() }, hasKey ? "Close" : "Not now"),
        hasKey && h("button", { type: "button" as const, className: "quiet", onclick: () => store("") }, "Remove key"))));
  document.body.append(dialog);
  dialog.showModal();
}

function render() {
  // Rebuilding the page would otherwise lose the reader's place.
  const at = [".results", ".songs"].map((q) => document.querySelector(q)?.scrollTop ?? 0);
  const focus = document.activeElement?.getAttribute("aria-label") ?? document.activeElement?.id;
  const kept = new Map([...document.querySelectorAll<HTMLElement>(".suggestion .store")].map((e) => [e.closest<HTMLElement>(".suggestion")!.dataset.key, [...e.childNodes]]));
  player.stop();
  app.replaceChildren(sidebar(), input(), output());
  for (const row of document.querySelectorAll<HTMLElement>(".suggestion")) {
    row.querySelector(".store")!.append(...(kept.get(row.dataset.key) ?? []));
  }
  [".results", ".songs"].forEach((q, i) => document.querySelector(q)?.scrollTo({ top: at[i] }));
  if (focus) {
    const back = [...document.querySelectorAll<HTMLElement>("[aria-label], [id]")].find((e) => e.getAttribute("aria-label") === focus || e.id === focus);
    if (back && back !== app) back.focus({ preventScroll: true });
  }
}

async function start() {
  [playlists, hasKey] = await Promise.all([api.playlists(), api.hasKey()]);
  current = playlists[0];
  render();
  await getCurrentWebview().onDragDropEvent(({ payload }) => {
    document.body.classList.toggle("dropping", payload.type === "enter" || payload.type === "over");
    if (payload.type === "drop" && payload.paths.length) bringIn((id, on) => api.addFiles(id, payload.paths, on));
  });
}

start().catch((e) => app.replaceChildren(h("p", { className: "hint" }, message(e))));
