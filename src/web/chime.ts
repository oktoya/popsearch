// Web only: the short "띠딩" chime, made with Web Audio.

const NOTES_HZ = [880, 1320];
const NOTE_S = 0.09;
const ATTACK_S = 0.015;
const PEAK_GAIN = 0.08;
// A chime that cannot start within this is dropped, so that it never comes late.
const START_LIMIT_MS = 300;
// The audio is let go this long after the last chime.
const IDLE_MS = 1200;
// The end chime is tried this long: just after a reading iOS may not give the audio back at once.
const END_LIMIT_MS = 3000;
const END_RETRY_MS = 150;
// "running" with a clock that stands still this long: the context is suspended once, to start over.
const STUCK_MS = 600;
// The audio session stays "playback" this long after the notes have started.
const SESSION_HOLD_MS = 400;

// Not in the TypeScript DOM types yet.
type AudioSessionNavigator = Navigator & { audioSession?: { type: string } };

let context: AudioContext | null = null;
let idleTimer = 0;
// The end chime under way: from its first try until the audio session is given back.
let endChime: { timer: number } | null = null;

function suspendLater(audio: AudioContext) {
  clearTimeout(idleTimer);
  idleTimer = window.setTimeout(() => {
    audio.suspend().catch(() => {});
  }, IDLE_MS);
}

// "playback" sounds in silent mode too; the mic cannot open while it is set.
function setSessionType(type: "auto" | "playback") {
  try {
    const session = (navigator as AudioSessionNavigator).audioSession;
    if (session) session.type = type;
  } catch {
    // Silent mode then mutes the chime.
  }
}

export function cancelEndChime() {
  if (!endChime) return;
  clearTimeout(endChime.timer);
  endChime = null;
  setSessionType("auto");
  if (context) suspendLater(context);
}

// Must be called synchronously in a user gesture, or while the microphone is in use:
// iOS plays no sound otherwise.
export function unlockChime() {
  cancelEndChime();
  try {
    context ??= new AudioContext();
    context.resume().catch(() => {});
    suspendLater(context);
  } catch {
    // The chime is optional.
  }
}

function playNotes(audio: AudioContext) {
  NOTES_HZ.forEach((frequency, i) => {
    const at = audio.currentTime + i * NOTE_S;
    const oscillator = audio.createOscillator();
    const gain = audio.createGain();
    oscillator.frequency.value = frequency;
    gain.gain.setValueAtTime(0, at);
    gain.gain.linearRampToValueAtTime(PEAK_GAIN, at + ATTACK_S);
    gain.gain.linearRampToValueAtTime(0, at + NOTE_S);
    oscillator.connect(gain).connect(audio.destination);
    oscillator.start(at);
    oscillator.stop(at + NOTE_S);
  });
}

export function playChime() {
  cancelEndChime();
  const audio = context;
  if (!audio) return;
  const askedAt = performance.now();
  try {
    // Also when it says "running": a suspension may still be on its way.
    audio
      .resume()
      .then(() => {
        if (audio.state !== "running" || performance.now() - askedAt > START_LIMIT_MS) return;
        playNotes(audio);
      })
      .catch(() => {});
    suspendLater(audio);
  } catch {
    // The chime is optional.
  }
}

// The chime at the end of a reading. Unlike the ready chime it is tried for a while.
// `report` is told once how it went, unless it is cancelled.
export function playEndChime(report: (text: string) => void) {
  const audio = context;
  if (!audio) {
    report("띠딩 점검: 못 냄 · 소리 장치 없음");
    return;
  }
  cancelEndChime();
  // Nothing may suspend the context while it tries.
  clearTimeout(idleTimer);
  setSessionType("playback");
  const current = { timer: 0 };
  endChime = current;
  // As a string: iOS also has "interrupted".
  const state = (): string => audio.state;
  const firstState = state();
  const startedAt = performance.now();
  // The clock at the previous check.
  let earlier: number | null = null;
  // Since when it has been "running" without the clock moving.
  let stillSince: number | null = null;
  let stuck = false;

  function release() {
    endChime = null;
    setSessionType("auto");
  }

  function finish(played: boolean) {
    suspendLater(audio!);
    if (played) current.timer = window.setTimeout(release, SESSION_HOLD_MS);
    else release();
    const elapsed = Math.round(performance.now() - startedAt);
    report(
      `띠딩 점검: ${played ? "소리 냄" : "못 냄"} · ${elapsed}ms · 처음 ${firstState} · 끝 ${state()}` +
        (stuck ? " · 시계 멈춤" : ""),
    );
  }

  function attempt() {
    const now = performance.now();
    if (now - startedAt >= END_LIMIT_MS) {
      finish(false);
      return;
    }
    const time = audio!.currentTime;
    const running = state() === "running";
    // "running" alone is not enough: iOS can say so while the clock stands still.
    if (running && earlier !== null && time > earlier) {
      try {
        playNotes(audio!);
      } catch {
        finish(false);
        return;
      }
      finish(true);
      return;
    }
    earlier = time;
    stillSince = running ? (stillSince ?? now) : null;
    // The promises are not waited for: on iOS they may stay pending.
    if (!stuck && stillSince !== null && now - stillSince >= STUCK_MS) {
      stuck = true;
      audio!.suspend().catch(() => {});
    } else {
      audio!.resume().catch(() => {});
    }
    current.timer = window.setTimeout(attempt, END_RETRY_MS);
  }

  attempt();
}

// Temporary: the end chime on iOS (orders/20261229-2300)
export function showChimeCheck(text: string) {
  let line = document.getElementById("chime-check");
  if (!line) {
    const created = document.createElement("div");
    created.id = "chime-check";
    created.style.cssText =
      "position:fixed;top:calc(env(safe-area-inset-top) + 4px);left:8px;right:8px;z-index:10;" +
      "padding:6px 10px;border-radius:6px;background:#333;color:#fff;font-size:13px;text-align:center";
    created.addEventListener("click", () => created.remove());
    document.body.appendChild(created);
    line = created;
  }
  line.textContent = text;
}
