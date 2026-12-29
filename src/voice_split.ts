// Separates the first <popsearch-voice>…</popsearch-voice> from an answer's text deltas
// (the same rules as the splitter in provider_cli.rs).

const OPEN = "<popsearch-voice>";
const CLOSE = "</popsearch-voice>";
// A first sentence shorter than this waits for the next one.
const SHORT_CHARS = 12;

export interface VoiceSplit {
  // Text to show.
  visible: string;
  // The spoken version, returned once.
  voice: string | null;
  // Sentences of it finished since the last part, while its block is still coming.
  part: string | null;
}

// How much of the end of `text` may be the beginning of the opening tag.
function partialOpen(text: string): number {
  for (let n = Math.min(text.length, OPEN.length - 1); n > 0; n--) {
    if (text.endsWith(OPEN.slice(0, n))) return n;
  }
  return 0;
}

// The end of the last finished sentence of `text` (as sentences() in speak.ts) after its
// first `given` characters, which have been passed on; `given` if there is none to pass on.
function finishedEnd(text: string, given: number): number {
  let end = 0;
  let count = 0;
  for (const mark of text.matchAll(/\n|(?<=[.!?。…])\s/g)) {
    const cut = text.slice(0, mark.index).trimEnd().length;
    if (cut > end) {
      end = cut;
      count++;
    }
  }
  if (given === 0 && count === 1 && [...text.slice(0, end)].length < SHORT_CHARS) return 0;
  return Math.max(end, given);
}

// State is per turn. To stop a turn, just drop the splitter: held text goes with it.
export class VoiceSplitter {
  // Outside a voice block: text not passed on yet. Inside one: its content so far.
  private buffer = "";
  private inVoice = false;
  // The first voice block has been closed; later ones are removed.
  private closed = false;
  private voice = "";
  // How much of the first block, without its leading whitespace, has been given as parts.
  private given = 0;
  // Something visible has been passed on.
  private shown = false;
  // Right after a closing tag.
  private dropSpace = false;

  push(delta: string): VoiceSplit {
    const out: VoiceSplit = { visible: "", voice: null, part: null };
    this.buffer += delta;
    for (;;) {
      if (this.inVoice) {
        const end = this.buffer.indexOf(CLOSE);
        if (end < 0) {
          if (!this.closed) out.part = this.takePart();
          return out;
        }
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

  private takePart(): string | null {
    const text = this.buffer.trimStart();
    const end = finishedEnd(text, this.given);
    if (end === this.given) return null;
    const part = text.slice(this.given, end);
    this.given = end;
    return part;
  }

  // The answer ended normally.
  finish(): VoiceSplit {
    const out: VoiceSplit = { visible: "", voice: null, part: null };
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
