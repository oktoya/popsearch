// Web only: a small wrapper around the browser's speech recognition.
import { type MicTrace, traceMic } from "./voice_trial";

interface RecognitionResultEvent {
  results: ArrayLike<ArrayLike<{ transcript: string }> & { isFinal: boolean }>;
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
  onsoundstart: (() => void) | null;
  onspeechstart: (() => void) | null;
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

// A session ends by itself after this long without new text.
const SILENCE_MS = 8000;
// How long a stopped recognition may take to report its end (Safari may never do).
const STOP_TIMEOUT_MS = 1500;

// What one tap on the mic starts: one recognition that goes on through pauses.
interface Session {
  callbacks: SpeechCallbacks;
  // Null while the microphone is still opening.
  recognition: Recognition | null;
  text: string;
  stopping: boolean;
  silenceTimer: number;
  stopTimer: number;
  // Its line in the trial log.
  trace: MicTrace;
}

// The one live session; events of any other session are ignored.
let session: Session | null = null;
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

// All results in order, with a space after a finished phrase where there is none.
function transcript(results: RecognitionResultEvent["results"]): string {
  let text = "";
  let afterFinal = false;
  for (const result of Array.from(results)) {
    const next = result[0].transcript;
    if (next === "") continue;
    const space = afterFinal && !/\s$/.test(text) && !/^\s/.test(next);
    text += space ? " " + next : next;
    afterFinal = result.isFinal;
  }
  return text;
}

// Forgets the session without any callback; returns its running recognition. how goes to the log.
function discard(how: string): Recognition | null {
  const ended = session;
  session = null;
  releaseMicrophone();
  if (!ended) return null;
  clearTimeout(ended.silenceTimer);
  clearTimeout(ended.stopTimer);
  ended.trace.finish(how, Array.from(ended.text).length);
  return ended.recognition;
}

function endSession(how = session?.stopping ? "stop" : "end") {
  const callbacks = session?.callbacks;
  discard(how);
  callbacks?.onEnd();
}

function restartSilenceTimer(s: Session) {
  if (s.stopping) return;
  clearTimeout(s.silenceTimer);
  s.silenceTimer = window.setTimeout(() => {
    if (session === s) stopSpeech();
  }, SILENCE_MS);
}

// Must be called synchronously from a tap. False if recognition did not start.
export function startSpeech(callbacks: SpeechCallbacks, byTap = true): boolean {
  const Constructor = recognitionConstructor();
  if (!Constructor) return false;
  abortSpeech();
  const s: Session = {
    callbacks,
    recognition: null,
    text: "",
    stopping: false,
    silenceTimer: 0,
    stopTimer: 0,
    trace: traceMic(byTap),
  };
  session = s;
  try {
    const recognition = new Constructor();
    const language = navigator.language;
    recognition.continuous = true;
    recognition.interimResults = true;
    recognition.lang = !language || language.startsWith("ko") ? "ko-KR" : language;
    recognition.onaudiostart = () => {
      if (session !== s) return;
      s.trace.mark("start");
      releaseMicrophone();
      if (!s.silenceTimer) restartSilenceTimer(s);
      callbacks.onReady();
    };
    recognition.onsoundstart = recognition.onspeechstart = () => {
      if (session === s) s.trace.mark("sound");
    };
    recognition.onresult = (e) => {
      if (session !== s) return;
      const text = transcript(e.results);
      // Also starts the count for a browser that never reports the start of the sound.
      if (text !== s.text) restartSilenceTimer(s);
      s.text = text;
      if (text !== "") s.trace.mark("text");
      callbacks.onText(text);
    };
    recognition.onerror = (e) => {
      if (session !== s) return;
      discard(`error:${e.error}`);
      callbacks.onError(e.error);
    };
    recognition.onend = () => {
      if (session === s) endSession();
    };
    const begin = (failed = "error:start") => {
      try {
        s.recognition = recognition;
        recognition.start();
        return true;
      } catch {
        discard(failed);
        return false;
      }
    };
    if (!IS_IOS || !navigator.mediaDevices?.getUserMedia) return begin();

    // iOS 27 leaves its capture unit marked as running after a recognition although it was
    // stopped, and the next recognition hears silence (WebKit bug 326069); opening the
    // microphone with other settings makes WebKit rebuild the unit.
    // True was returned already, so a later failure to start is reported as an end.
    const beginLater = (failed?: string) => {
      if (!begin(failed)) callbacks.onEnd();
    };
    const echoCancellation = nextEchoCancellation();
    s.trace.asked(echoCancellation);
    navigator.mediaDevices
      .getUserMedia({ audio: { echoCancellation, sampleRate: 44100 } })
      .then(
        (stream) => {
          // Stopped or aborted meanwhile.
          if (session !== s) return stopTracks(stream);
          microphone = stream;
          s.trace.opened(stream);
          beginLater();
        },
        (error: DOMException) => {
          if (session !== s) return;
          if (error.name === "NotAllowedError") {
            discard(`getUserMedia:${error.name}`);
            callbacks.onError("not-allowed");
          } else if (error.name === "NotFoundError") {
            discard(`getUserMedia:${error.name}`);
            callbacks.onError("audio-capture");
          } else beginLater(`getUserMedia:${error.name}`);
        },
      );
    return true;
  } catch {
    discard("error:start");
    return false;
  }
}

// Stops listening; a last result may still arrive before onEnd.
export function stopSpeech() {
  const s = session;
  if (!s) return;
  // Still waiting for the microphone: nothing to wait for.
  if (!s.recognition) return endSession("stop");
  s.stopping = true;
  clearTimeout(s.silenceTimer);
  releaseMicrophone();
  s.recognition.stop();
  // Without an end event the recognition is dropped; the text so far stays.
  s.stopTimer ||= window.setTimeout(() => {
    if (session !== s) return;
    discard("stop")?.abort();
    s.callbacks.onEnd();
  }, STOP_TIMEOUT_MS);
}

// Ends the session at once: none of its callbacks run afterwards.
export function abortSpeech() {
  discard("abort")?.abort();
}
