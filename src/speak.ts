// Reading text aloud with the browser's speech synthesis (desktop and web).

const POLL_MS = 500;
// How long the first utterance event may take to come.
const START_TIMEOUT_MS = 5000;

interface Session {
  // Kept until they end: browsers garbage-collect queued utterances.
  utterances: SpeechSynthesisUtterance[];
  timer: number;
  onEnd: (started: boolean) => void;
  // Only an utterance event counts: a blocked queue may stay "pending" for good.
  started: boolean;
}

let session: Session | null = null;
let unlockUtterance: SpeechSynthesisUtterance | null = null;

export function speechOutputSupported(): boolean {
  return "speechSynthesis" in window && typeof window.SpeechSynthesisUtterance === "function";
}

export function isSpeaking(): boolean {
  return session !== null;
}

function language(text: string): string {
  if (/\p{Script=Hangul}/u.test(text)) return "ko-KR";
  if (/[\p{Script=Hiragana}\p{Script=Katakana}]/u.test(text)) return "ja-JP";
  return "en-US";
}

function sentences(text: string): string[] {
  return text
    .replace(/([.!?。…])\s+/g, "$1\n")
    .split("\n")
    .map((s) => s.trim())
    .filter((s) => s !== "");
}

// Reports the end of `ended` once; nothing for a session that is over already.
function end(ended: Session, cancel: boolean) {
  if (session !== ended) return;
  session = null;
  clearInterval(ended.timer);
  if (cancel) {
    try {
      window.speechSynthesis.cancel();
    } catch {
      // nothing to cancel
    }
  }
  ended.onEnd(ended.started);
}

// onEnd is told whether any utterance really started.
export function speak(text: string, onEnd: (started: boolean) => void, rate = 1) {
  stopSpeaking();
  const parts = sentences(text);
  if (!speechOutputSupported() || parts.length === 0) {
    onEnd(false);
    return;
  }
  const current: Session = { utterances: [], timer: 0, onEnd, started: false };
  session = current;
  const synth = window.speechSynthesis;
  const startedAt = performance.now();
  let idle = 0;
  const markStarted = () => {
    current.started = true;
  };
  try {
    const lang = language(text);
    for (const part of parts) {
      const utterance = new SpeechSynthesisUtterance(part);
      utterance.lang = lang;
      utterance.rate = rate;
      utterance.onstart = markStarted;
      utterance.onboundary = markStarted;
      utterance.onend = markStarted;
      utterance.onerror = () => end(current, true);
      current.utterances.push(utterance);
    }
    current.utterances[current.utterances.length - 1].onend = () => {
      markStarted();
      end(current, false);
    };
    for (const utterance of current.utterances) synth.speak(utterance);
  } catch {
    end(current, true);
    return;
  }
  // "onend" may never come (Safari).
  current.timer = window.setInterval(() => {
    if (!current.started && performance.now() - startedAt >= START_TIMEOUT_MS) {
      end(current, true);
    } else if (synth.speaking || synth.pending) {
      idle = 0;
    } else if (current.started) {
      if (++idle >= 2) end(current, false);
    }
  }, POLL_MS);
}

export function stopSpeaking() {
  if (session) end(session, true);
}

// The queue outlives the page unless it is cancelled.
window.addEventListener("pagehide", stopSpeaking);

// Must be called synchronously in a user gesture: iOS plays no sound from a page
// that has not spoken in one.
export function unlockSpeech() {
  if (unlockUtterance) return;
  // Without a gesture (an automatic send) it would not count, and the one unlock is kept.
  if (navigator.userActivation?.isActive === false) return;
  try {
    if (!speechOutputSupported()) return;
    const utterance = new SpeechSynthesisUtterance(" ");
    utterance.volume = 0;
    window.speechSynthesis.speak(utterance);
    unlockUtterance = utterance;
  } catch {
    // Reading aloud is optional.
  }
}
