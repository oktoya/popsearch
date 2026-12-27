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
  onaudiostart: (() => void) | null;
}

type RecognitionConstructor = new () => Recognition;

export interface SpeechCallbacks {
  // Everything recognised in this session so far (final and interim).
  onText: (text: string) => void;
  onEnd: () => void;
  onError: (code: string) => void;
  // The microphone delivers sound: what is said from now on is heard.
  onReady: () => void;
}

// iOS / iPadOS.
const IS_IOS =
  /iPhone|iPad|iPod/.test(navigator.userAgent) ||
  (navigator.userAgent.includes("Mac") && navigator.maxTouchPoints > 1);

// The echoCancellation of the last microphone opened here, kept for the next tab too.
const ECHO_KEY = "popsearch.mic-echo-cancellation";
let lastEcho: boolean | null = null;

function nextEchoCancellation(): boolean {
  try {
    const saved = localStorage.getItem(ECHO_KEY);
    if (saved !== null) lastEcho = saved === "true";
  } catch {
    // No storage: this page's own memory alternates.
  }
  lastEcho = lastEcho === null ? false : !lastEcho;
  try {
    localStorage.setItem(ECHO_KEY, String(lastEcho));
  } catch {
    // As above.
  }
  return lastEcho;
}

function recognitionConstructor(): RecognitionConstructor | undefined {
  const w = window as unknown as {
    SpeechRecognition?: RecognitionConstructor;
    webkitSpeechRecognition?: RecognitionConstructor;
  };
  return w.SpeechRecognition ?? w.webkitSpeechRecognition;
}

// The one live session; events of any other session are ignored.
let current: Recognition | null = null;
// The session that is still waiting for its microphone.
let pending: { onEnd: () => void } | null = null;
// The microphone held open until recognition has its own sound.
let microphone: MediaStream | null = null;

function stopTracks(stream: MediaStream) {
  for (const track of stream.getTracks()) track.stop();
}

function releaseMicrophone() {
  if (microphone) stopTracks(microphone);
  microphone = null;
}

export function speechSupported(): boolean {
  return recognitionConstructor() !== undefined;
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
    recognition.onaudiostart = () => {
      if (current !== recognition) return;
      releaseMicrophone();
      callbacks.onReady();
    };
    recognition.onresult = (e) => {
      if (current !== recognition) return;
      callbacks.onText(Array.from(e.results, (r) => r[0].transcript).join(""));
    };
    recognition.onerror = (e) => {
      if (current !== recognition) return;
      current = null;
      releaseMicrophone();
      callbacks.onError(e.error);
    };
    recognition.onend = () => {
      if (current !== recognition) return;
      current = null;
      releaseMicrophone();
      callbacks.onEnd();
    };
    const begin = () => {
      try {
        current = recognition;
        recognition.start();
        return true;
      } catch {
        current = null;
        releaseMicrophone();
        return false;
      }
    };
    if (!IS_IOS || !navigator.mediaDevices?.getUserMedia) return begin();

    // iOS 27 leaves its capture unit marked as running after a recognition although it was
    // stopped, and the next recognition hears silence (WebKit bug 326069); opening the
    // microphone with other settings makes WebKit rebuild the unit.
    const request = { onEnd: callbacks.onEnd };
    pending = request;
    // start() returned true already, so a later failure to start is reported as an end.
    const beginLater = () => {
      if (!begin()) callbacks.onEnd();
    };
    navigator.mediaDevices
      .getUserMedia({ audio: { echoCancellation: nextEchoCancellation(), sampleRate: 44100 } })
      .then(
        (stream) => {
          // Stopped or aborted meanwhile.
          if (pending !== request) return stopTracks(stream);
          pending = null;
          microphone = stream;
          beginLater();
        },
        (error: DOMException) => {
          if (pending !== request) return;
          pending = null;
          if (error.name === "NotAllowedError") callbacks.onError("not-allowed");
          else if (error.name === "NotFoundError") callbacks.onError("audio-capture");
          else beginLater();
        },
      );
    return true;
  } catch {
    current = null;
    pending = null;
    return false;
  }
}

// Stops listening; a last result may still arrive before onEnd.
export function stopSpeech() {
  const request = pending;
  if (request) {
    pending = null;
    request.onEnd();
    return;
  }
  releaseMicrophone();
  current?.stop();
}

// Ends the session at once: none of its callbacks run afterwards.
export function abortSpeech() {
  pending = null;
  releaseMicrophone();
  const recognition = current;
  current = null;
  recognition?.abort();
}
