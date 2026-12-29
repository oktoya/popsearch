// Web only, temporary: a trial of ways to keep the next recognition from hearing silence (WebKit
// bug 326069), and a log of each mic session. To be removed once one way is chosen.
import { audioContext, keepAudio, letAudioGo } from "./audio";

type Method = 1 | 2 | 3;

const METHOD_KEY = "popsearch.voice-trial";
const METHOD_NAMES = ["1 소리 장치 유지", "2 유지 + 세션 고정", "3 1초 쉬고 켜기"];
const LOG_LINES = 30;
const COPIED_MS = 1500;

// This page's own choice; it stands in when the storage fails.
let chosen: Method | null = null;

export function trialMethod(): Method {
  if (chosen !== null) return chosen;
  try {
    const saved = localStorage.getItem(METHOD_KEY);
    return saved === "2" ? 2 : saved === "3" ? 3 : 1;
  } catch {
    return 1;
  }
}

function setTrialMethod(method: Method) {
  chosen = method;
  try {
    localStorage.setItem(METHOD_KEY, String(method));
  } catch {
    // No storage: this page's own memory.
  }
}

// Methods 1 and 2 keep the audio on during a voice conversation.
export function keepTalkAudio() {
  const method = trialMethod();
  if (method !== 3) keepAudio(method === 2);
}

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
  // The echoCancellation asked for.
  asked: (echo: boolean) => void;
  // Writes the line.
  finish: (how: string, chars: number) => void;
}

let sessions = 0;

// The line of one mic session, started now.
export function traceMic(byTap: boolean): MicTrace {
  const number = ++sessions;
  const startedAt = performance.now();
  const since = () => Math.round(performance.now() - startedAt);
  const method = trialMethod();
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
  let ec = "-";
  let got = "-";
  let rate = "-";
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
        got = String(settings.echoCancellation ?? "-");
        rate = String(settings.sampleRate ?? "-");
      } catch {
        // Left as "-".
      }
    },
    asked: (echo) => {
      ec = String(echo);
    },
    finish: (how, chars) => {
      logMic(
        `#${number} ${byTap ? "탭" : "자동"} 방식${method} 읽기후 ${afterReading} ` +
          `ec ${ec}/${got} ${rate} muted=${muted} ` +
          `열림 ${at("open")} 시작 ${at("start")} 소리 ${at("sound")} 글자 ${at("text")} ` +
          `끝 ${since()} ${chars}자 ${how} ctx=${context} ses=${sessionType}`,
      );
    },
  };
}

// The settings rows. reading says whether an answer is being read aloud.
export function initVoiceTrial(reading: () => boolean, supported: boolean) {
  // A hidden or left page does not keep the audio, unless it is still reading.
  const letGo = () => {
    if (!reading()) letAudioGo();
  };
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) letGo();
  });
  window.addEventListener("pagehide", letGo);
  if (!supported) return;

  const row = document.createElement("div");
  row.className = "setting-row web-reading-row";
  const label = document.createElement("label");
  label.className = "setting-label";
  label.htmlFor = "web-voice-trial";
  label.textContent = "이어 듣기 방식 (시험)";
  const select = document.createElement("select");
  select.id = "web-voice-trial";
  METHOD_NAMES.forEach((name, i) => select.add(new Option(name, String(i + 1))));
  select.value = String(trialMethod());
  // As #web-voice-rate in styles.css.
  Object.assign(select.style, {
    fontFamily: "inherit",
    fontSize: "16px",
    color: "inherit",
    background: "var(--q-bg)",
    border: "1px solid var(--border)",
    borderRadius: "4px",
    padding: "3px 4px",
    cursor: "pointer",
    maxWidth: "100%",
  });
  select.addEventListener("change", () => {
    setTrialMethod(Number(select.value) as Method);
    // The new method applies from the next event.
    letAudioGo();
  });
  row.append(label, select);

  const logRow = document.createElement("div");
  logRow.className = "setting-row web-reading-row";
  const logLabel = document.createElement("span");
  logLabel.className = "setting-label";
  logLabel.textContent = "음성 점검 기록";
  const copy = document.createElement("button");
  copy.type = "button";
  copy.textContent = "복사";
  copy.style.minWidth = "6em";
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

  document.getElementById("settings")!.append(row, logRow, view);
}
