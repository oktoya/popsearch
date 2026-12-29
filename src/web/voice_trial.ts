// Web only, temporary: a log of each mic session. To be removed once checked on the device.
import { audioContext } from "./audio";

const LOG_LINES = 30;
const COPIED_MS = 1500;

// Never holds any recognised text.
const lines: string[] = [];
let shown: (() => void) | null = null;

export function logMic(line: string) {
  const now = new Date();
  const time = [now.getHours(), now.getMinutes(), now.getSeconds()]
    .map((n) => String(n).padStart(2, "0"))
    .join(":");
  lines.push(`${time} ${line}`);
  if (lines.length > LOG_LINES) lines.shift();
  try {
    shown?.();
  } catch {
    // The view is optional.
  }
}

let readingEndedAt: number | null = null;

export function markReadingEnd() {
  readingEndedAt = performance.now();
}

// The times in a session's line.
export type MicMark = "open" | "start" | "sound" | "text";

export interface MicTrace {
  // Only the first of each is kept.
  mark: (name: MicMark) => void;
  // The microphone has opened: what its track says it got.
  opened: (stream: MediaStream) => void;
  // The sample rate asked for.
  asked: (rate: number) => void;
  // Writes the line.
  finish: (how: string, chars: number) => void;
}

let sessions = 0;

// The line of one mic session, started now.
export function traceMic(byTap: boolean): MicTrace {
  const number = ++sessions;
  const startedAt = performance.now();
  const since = () => Math.round(performance.now() - startedAt);
  const afterReading = readingEndedAt === null ? "-" : Math.round(startedAt - readingEndedAt);
  let context = "-";
  let sessionType = "-";
  try {
    context = audioContext()?.state ?? "-";
  } catch {
    // Left as "-".
  }
  try {
    const session = (navigator as Navigator & { audioSession?: { type: string } }).audioSession;
    sessionType = session?.type ?? "-";
  } catch {
    // As above.
  }
  let asked = "-";
  let rate = "-";
  let ec = "-";
  let muted = "-";
  const marks: Partial<Record<MicMark, number>> = {};
  const at = (name: MicMark) => marks[name] ?? "-";

  return {
    mark: (name) => {
      marks[name] ??= since();
    },
    opened: (stream) => {
      marks.open ??= since();
      try {
        const track = stream.getAudioTracks()[0];
        muted = String(track.muted);
        const settings = track.getSettings();
        ec = String(settings.echoCancellation ?? "-");
        rate = String(settings.sampleRate ?? "-");
      } catch {
        // Left as "-".
      }
    },
    asked: (value) => {
      asked = String(value);
    },
    finish: (how, chars) => {
      logMic(
        `#${number} ${byTap ? "탭" : "자동"} 읽기후 ${afterReading} ` +
          `sr ${asked}/${rate} ec=${ec} muted=${muted} ` +
          `열림 ${at("open")} 시작 ${at("start")} 소리 ${at("sound")} 글자 ${at("text")} ` +
          `끝 ${since()} ${chars}자 ${how} ctx=${context} ses=${sessionType}`,
      );
    },
  };
}

// The settings rows of the log.
export function initVoiceTrial(supported: boolean) {
  if (!supported) return;

  const logRow = document.createElement("div");
  logRow.className = "setting-row web-reading-row";
  const logLabel = document.createElement("span");
  logLabel.className = "setting-label";
  logLabel.textContent = "음성 점검 기록";
  const copy = document.createElement("button");
  copy.id = "web-voice-log-copy";
  copy.type = "button";
  copy.textContent = "복사";
  let copiedTimer = 0;
  copy.addEventListener("click", () => {
    navigator.clipboard
      ?.writeText(lines.join("\n"))
      .then(() => {
        copy.textContent = "복사됨";
        clearTimeout(copiedTimer);
        copiedTimer = window.setTimeout(() => {
          copy.textContent = "복사";
        }, COPIED_MS);
      })
      .catch(() => {});
  });
  logRow.append(logLabel, copy);

  const view = document.createElement("div");
  view.className = "setting-msg setting-note";
  Object.assign(view.style, {
    whiteSpace: "pre-wrap",
    overflowWrap: "anywhere",
    userSelect: "text",
    webkitUserSelect: "text",
  });
  shown = () => {
    view.textContent = lines.length ? lines.join("\n") : "기록 없음";
  };
  shown();

  document.getElementById("settings")!.append(logRow, view);
}
