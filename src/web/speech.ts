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
    recognition.onresult = (e) => {
      if (current !== recognition) return;
      callbacks.onText(Array.from(e.results, (r) => r[0].transcript).join(""));
    };
    recognition.onerror = (e) => {
      if (current !== recognition) return;
      current = null;
      callbacks.onError(e.error);
    };
    recognition.onend = () => {
      if (current !== recognition) return;
      current = null;
      callbacks.onEnd();
    };
    current = recognition;
    recognition.start();
    return true;
  } catch {
    current = null;
    return false;
  }
}

// Stops listening; a last result may still arrive before onEnd.
export function stopSpeech() {
  current?.stop();
}

// Ends the session at once: none of its callbacks run afterwards.
export function abortSpeech() {
  const recognition = current;
  current = null;
  recognition?.abort();
}
