// Separates the first <popsearch-voice>…</popsearch-voice> from an answer's text deltas
// (the same rules as the splitter in provider_cli.rs).

const OPEN = "<popsearch-voice>";
const CLOSE = "</popsearch-voice>";

export interface VoiceSplit {
  // Text to show.
  visible: string;
  // The spoken version, returned once.
  voice: string | null;
}

// How much of the end of `text` may be the beginning of the opening tag.
function partialOpen(text: string): number {
  for (let n = Math.min(text.length, OPEN.length - 1); n > 0; n--) {
    if (text.endsWith(OPEN.slice(0, n))) return n;
  }
  return 0;
}

// State is per turn. To stop a turn, just drop the splitter: held text goes with it.
export class VoiceSplitter {
  // Outside a voice block: text not passed on yet. Inside one: its content so far.
  private buffer = "";
  private inVoice = false;
  // The first voice block has been closed; later ones are removed.
  private closed = false;
  private voice = "";
  // Something visible has been passed on.
  private shown = false;
  // Right after a closing tag.
  private dropSpace = false;

  push(delta: string): VoiceSplit {
    const out: VoiceSplit = { visible: "", voice: null };
    this.buffer += delta;
    for (;;) {
      if (this.inVoice) {
        const end = this.buffer.indexOf(CLOSE);
        if (end < 0) return out;
        const content = this.buffer.slice(0, end);
        this.buffer = this.buffer.slice(end + CLOSE.length);
        this.inVoice = false;
        this.dropSpace = true;
        if (!this.closed) {
          this.closed = true;
          this.voice = content.trim();
          out.voice = this.voice || null;
        }
        continue;
      }
      if (this.dropSpace) {
        this.buffer = this.buffer.trimStart();
        if (this.buffer === "") return out;
        this.dropSpace = false;
      }
      const start = this.buffer.indexOf(OPEN);
      const end = start >= 0 ? start : this.buffer.length - partialOpen(this.buffer);
      const before = this.buffer.slice(0, end);
      // Leading whitespace waits: it goes away if the tag comes next.
      const blank = !this.shown && before.trim() === "";
      if (!blank) {
        out.visible += before;
        if (before !== "") this.shown = true;
      }
      if (start >= 0) {
        this.buffer = this.buffer.slice(start + OPEN.length);
        this.inVoice = true;
        continue;
      }
      if (!blank) this.buffer = this.buffer.slice(end);
      return out;
    }
  }

  // The answer ended normally.
  finish(): VoiceSplit {
    const out: VoiceSplit = { visible: "", voice: null };
    if (!this.inVoice) {
      out.visible = this.buffer;
    } else if (!this.closed) {
      this.closed = true;
      this.voice = this.buffer.trim();
      out.voice = this.voice || null;
    }
    this.buffer = "";
    this.inVoice = false;
    if (out.visible.trim() !== "") this.shown = true;
    // An answer that is only the spoken version is shown as well.
    if (!this.shown && this.voice !== "") {
      out.visible = this.voice;
      this.shown = true;
    }
    return out;
  }
}
