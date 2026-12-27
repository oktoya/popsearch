// Web only: a small wrapper around the browser's speech recognition.

interface RecognitionResultEvent {
  results: ArrayLike<ArrayLike<{ transcript: string }>>;
}

interface Recognition {
  continuous: boolean;
  interimResults: boolean;
  lang: string;
  onresult: ((e: RecognitionResultEvent) => void) | null;
  onerror: ((e: { error: string }) => void) | null;
  onend: (() => void) | null;
  start(): void;
  stop(): void;
  abort(): void;
}

type RecognitionConstructor = new () => Recognition;

export interface SpeechCallbacks {
  // Everything recognised in this session so far (final and interim).
  onText: (text: string) => void;
  onEnd: () => void;
  onError: (code: string) => void;
  // Instead of onEnd / onError: iOS gave this session no sound.
  onDeaf: () => void;
}

// WebKit bug 326069: in iOS 27, recognitions after the first one in a tab may receive
// silence, without a result, an error or an end.
const IS_IOS =
  /iPhone|iPad|iPod/.test(navigator.userAgent) ||
  (navigator.userAgent.includes("Mac") && navigator.maxTouchPoints > 1);
// How long such a later session may go without any text.
const DEAF_TIMEOUT_MS = 5000;
// A stop by the user this soon after the start says nothing about what was heard.
const QUICK_STOP_MS = 2000;
// Errors with a cause of their own.
const OWN_ERRORS = ["not-allowed", "service-not-allowed", "network", "audio-capture"];
// Whether this page has started a session, and whether a later one was deaf.
let startedBefore = false;
let deaf = false;

function recognitionConstructor(): RecognitionConstructor | undefined {
  const w = window as unknown as {
    SpeechRecognition?: RecognitionConstructor;
    webkitSpeechRecognition?: RecognitionConstructor;
  };
  return w.SpeechRecognition ?? w.webkitSpeechRecognition;
}

// The one live session; events of any other session are ignored.
let current: Recognition | null = null;
// Ends the live session without waiting for the browser to report it.
let giveUp: (() => void) | null = null;
// Tells the live session that the user is stopping it.
let noteStop: (() => void) | null = null;

export function speechSupported(): boolean {
  return recognitionConstructor() !== undefined;
}

export function speechDeaf(): boolean {
  return deaf;
}

// Must be called synchronously from a tap. False if recognition did not start.
export function startSpeech(callbacks: SpeechCallbacks): boolean {
  const Constructor = recognitionConstructor();
  if (!Constructor) return false;
  abortSpeech();
  try {
    const recognition = new Constructor();
    const language = navigator.language;
    recognition.continuous = false;
    recognition.interimResults = true;
    recognition.lang = !language || language.startsWith("ko") ? "ko-KR" : language;
    const watched = IS_IOS && startedBefore;
    let heard = false;
    let startedAt = 0;
    let quickStop = false;
    // A watched session that ends without text was deaf, unless the page was left or
    // the user stopped it at once.
    const finish = (report: () => void) => {
      if (current !== recognition) return;
      current = null;
      if (watched && !heard && !quickStop && !document.hidden) {
        deaf = true;
        callbacks.onDeaf();
      } else report();
    };
    const drop = () => {
      if (current !== recognition) return;
      finish(callbacks.onEnd);
      recognition.abort();
    };
    recognition.onresult = (e) => {
      if (current !== recognition) return;
      const text = Array.from(e.results, (r) => r[0].transcript).join("");
      if (text.trim() !== "") heard = true;
      callbacks.onText(text);
    };
    recognition.onerror = (e) => {
      if (current !== recognition) return;
      const report = () => callbacks.onError(e.error);
      if (OWN_ERRORS.includes(e.error)) {
        current = null;
        report();
      } else finish(report);
    };
    recognition.onend = () => finish(callbacks.onEnd);
    current = recognition;
    giveUp = drop;
    noteStop = () => {
      if (performance.now() - startedAt < QUICK_STOP_MS) quickStop = true;
    };
    startedAt = performance.now();
    recognition.start();
    startedBefore = true;
    if (watched) {
      window.setTimeout(() => {
        if (!heard) drop();
      }, DEAF_TIMEOUT_MS);
    }
    return true;
  } catch {
    current = null;
    return false;
  }
}

// Stops listening; a last result may still arrive before onEnd.
export function stopSpeech() {
  noteStop?.();
  current?.stop();
}

// For a session that does not report its end after stopSpeech: ends it and reports it.
export function giveUpSpeech() {
  giveUp?.();
}

// Ends the session at once: none of its callbacks run afterwards.
export function abortSpeech() {
  const recognition = current;
  current = null;
  recognition?.abort();
}
