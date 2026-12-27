import { api, type Song } from "./api";

export type PlayState = "idle" | "loading" | "playing";

const FAILED = "That preview wouldn't play. Use one of the links instead.";
const NO_CODEC = "Previews need an audio codec this computer doesn't have. On Arch, install gst-libav. On Debian or Ubuntu, install gstreamer1.0-libav. Then restart Segue.";

/** Plays one 30-second preview at a time. Previews are streamed from Apple and never saved. */
export class Player {
  private audio = new Audio();
  private current: { id: string; set: (s: PlayState) => void } | null = null;

  /** Linux leaves AAC, which Apple's previews use, to a separate package. */
  private get problem() {
    return this.audio.canPlayType('audio/mp4; codecs="mp4a.40.2"') ? FAILED : NO_CODEC;
  }

  constructor(private onError: (text: string) => void) {
    this.audio.addEventListener("ended", () => this.stop());
    this.audio.addEventListener("error", () => {
      if (!this.current) return;
      this.stop();
      this.onError(this.problem);
    });
  }

  isPlaying(id: string) {
    return this.current?.id === id;
  }

  stop() {
    const was = this.current;
    this.current = null;
    this.audio.pause();
    was?.set("idle");
  }

  /** Starts or stops a song. `onStore` gets the Apple page that must be credited beside a preview. */
  async toggle(id: string, song: Song, set: (s: PlayState) => void, onStore: (url: string | null) => void) {
    const again = this.isPlaying(id);
    this.stop();
    if (again) return;
    const mine = (this.current = { id, set });
    set("loading");
    try {
      const found = await api.preview(song);
      if (this.current !== mine) return;
      onStore(found?.storeUrl ?? null);
      if (!found) return this.stop();
      this.audio.src = found.url;
      await this.audio.play();
      if (this.current === mine) set("playing");
    } catch (e) {
      if (this.current !== mine) return;
      this.stop();
      this.onError(typeof e === "string" ? e : this.problem);
    }
  }
}
