// Web only: reading aloud with the server's cloud voice (POST /api/tts), played as it arrives,
// and the reading settings (voice and speed).
import { CLIENT_HEADER, CLIENT_ID } from "../platform";
import { speak, speechOutputSupported, stopSpeaking, unlockSpeech } from "../speak";
import { audioContext, holdAudio, setSessionType, unlockAudio } from "./audio";
import { unlockChime } from "./chime";
import { invoke } from "./core";

// What the server sends: 16-bit little-endian mono PCM.
const SAMPLE_RATE = 24000;
// This much is collected before the sound starts.
const START_SAMPLES = SAMPLE_RATE * 0.12;
// Without sound within this, the system voice reads instead.
const START_LIMIT_MS = 2500;
// A piece is scheduled this far ahead at the start and after an underrun.
const LEAD_S = 0.05;
const TICK_MS = 50;

const VOICE_KEY = "popsearch.voice";
const SYSTEM = "system";
// What was stored before the voices had ids.
const OLD_VOICES: Record<string, string> = { female: "azure-soonbok", male: "azure-hyunsu" };
const PREVIEW_TEXT =
  "안녕하세요. 팝써치가 답을 읽어 드릴게요. 오늘 서울은 맑고, 낮 기온은 십오 도까지 오릅니다.";

// As the command "tts_voices" gives them.
interface CloudVoice {
  id: string;
  name: string;
  service: "Azure" | "Google";
  gender: "female" | "male";
}
const RATE_KEY = "popsearch.voice-rate";
const RATES = [1.0, 1.1, 1.2, 1.3, 1.5, 1.7];
const DEFAULT_RATE = 1.2;

// Used without storage.
let choice = SYSTEM;
let rate = DEFAULT_RATE;
// The cloud voices the server offers.
let offered: CloudVoice[] = [];

function voiceChoice(): string {
  try {
    const saved = localStorage.getItem(VOICE_KEY);
    if (saved !== null) choice = OLD_VOICES[saved] ?? saved;
  } catch {
    // No storage: this page's own memory.
  }
  return choice;
}

function setVoiceChoice(value: string) {
  choice = value;
  try {
    localStorage.setItem(VOICE_KEY, value);
  } catch {
    // As above.
  }
}

function rateChoice(): number {
  try {
    const saved = localStorage.getItem(RATE_KEY);
    if (saved !== null) rate = RATES.includes(Number(saved)) ? Number(saved) : DEFAULT_RATE;
  } catch {
    // No storage: this page's own memory.
  }
  return rate;
}

function setRateChoice(value: number) {
  rate = value;
  try {
    localStorage.setItem(RATE_KEY, String(value));
  } catch {
    // As above.
  }
}

// The voice the next reading uses, or null for the system voice. A stored voice that is not
// offered now is kept stored.
function cloudVoiceChoice(): string | null {
  const value = voiceChoice();
  return offered.some((voice) => voice.id === value) ? value : null;
}

export function cloudVoiceChosen(): boolean {
  return cloudVoiceChoice() !== null;
}

function voiceOption(voice: CloudVoice): HTMLOptionElement {
  return new Option(`${voice.name} (${voice.service})`, voice.id);
}

// Ends the preview, when one is being read.
let previewStop: (() => void) | null = null;

export function stopVoicePreview() {
  previewStop?.();
}

// The preview button of the voice row and the note under the row.
function initPreview(stopReading: () => void, changed: () => void) {
  const button = document.createElement("button");
  button.id = "web-voice-preview";
  button.type = "button";
  button.textContent = "미리 듣기";
  const result = document.createElement("div");
  result.className = "setting-msg setting-note web-hidden";

  function show(message: string) {
    result.textContent = message;
    result.classList.toggle("web-hidden", message === "");
  }

  button.addEventListener("click", () => {
    if (previewStop) {
      previewStop();
      return;
    }
    // Before unlockSpeech: stopping would cancel its utterance as well.
    stopReading();
    if (cloudVoiceChosen()) {
      // Still inside the tap: the sound may come later, from either voice.
      unlockSpeech();
      unlockChime();
    }
    show("");
    // Set by the cloud voice only: the time to its first sound, or null after a fallback.
    let firstSound: number | null | undefined;
    previewStop = stopCloudSpeech;
    button.textContent = "그만";
    speakCloud(
      PREVIEW_TEXT,
      (started) => {
        previewStop = null;
        button.textContent = "미리 듣기";
        if (typeof firstSound === "number") show(`첫 소리 ${firstSound}ms`);
        else if (firstSound === null && started) show("시스템 음성으로 읽었습니다");
        changed();
      },
      (ms) => {
        firstSound = ms;
      },
    );
    changed();
  });

  return { button, result, clear: () => show("") };
}

// The settings rows. The voice is shown once the server says it offers it, the speed
// whenever reading aloud is possible. stopReading stops an answer being read; changed is
// called when the preview starts or ends.
export function initVoiceSetting(stopReading: () => void, changed: () => void) {
  const row = document.createElement("div");
  row.className = "setting-row web-reading-row web-voice-row web-hidden";
  const label = document.createElement("label");
  label.className = "setting-label";
  label.htmlFor = "web-voice";
  label.textContent = "읽어 주는 목소리";
  const select = document.createElement("select");
  select.id = "web-voice";
  select.add(new Option("시스템", SYSTEM));
  const preview = initPreview(stopReading, changed);
  select.addEventListener("change", () => {
    setVoiceChoice(select.value);
    markNote();
    preview.clear();
    warmCloudSpeech();
  });
  // The button wraps under the select, not under the label.
  const controls = document.createElement("div");
  controls.className = "web-voice-controls";
  controls.append(select, preview.button);
  row.append(label, controls);
  const note = document.createElement("div");
  note.className = "setting-msg setting-note web-hidden";
  // Where the text goes, shown only while a cloud voice is in use.
  function markNote() {
    const voice = offered.find((own) => own.id === voiceChoice());
    const company = voice?.service === "Azure" ? "Microsoft" : "Google";
    note.textContent = voice ? `음성 생성을 위해 글이 ${company}로 전송됩니다` : "";
    note.classList.toggle("web-hidden", !voice);
  }
  const rateRow = document.createElement("div");
  rateRow.className = "setting-row web-reading-row";
  rateRow.classList.toggle("web-hidden", !speechOutputSupported());
  const rateLabel = document.createElement("label");
  rateLabel.className = "setting-label";
  rateLabel.htmlFor = "web-voice-rate";
  rateLabel.textContent = "읽는 속도";
  const rateSelect = document.createElement("select");
  rateSelect.id = "web-voice-rate";
  for (const value of RATES) {
    rateSelect.add(new Option(`${value.toFixed(1)}배`, String(value)));
  }
  rateSelect.value = String(rateChoice());
  rateSelect.addEventListener("change", () => setRateChoice(Number(rateSelect.value)));
  rateRow.append(rateLabel, rateSelect);
  const settings = document.getElementById("settings")!;
  settings.append(row, preview.result, note, rateRow);

  invoke<CloudVoice[]>("tts_voices")
    .then((voices) => {
      offered = Array.isArray(voices) ? voices : [];
      for (const service of ["Azure", "Google"]) {
        const own = offered.filter((voice) => voice.service === service);
        if (own.length === 0) continue;
        const group = document.createElement("optgroup");
        group.label = service;
        group.append(...own.map(voiceOption));
        select.append(group);
      }
      select.value = cloudVoiceChoice() ?? SYSTEM;
      const none = offered.length === 0;
      row.classList.toggle("web-hidden", none);
      markNote();
      rateRow.classList.toggle("web-hidden", none && !speechOutputSupported());
    })
    .catch(() => {});

  // Opening the page warms the voice; leaving it stops the preview.
  new MutationObserver(() => {
    if (settings.hidden) stopVoicePreview();
    else warmCloudSpeech();
  }).observe(settings, { attributeFilter: ["hidden"] });
  window.addEventListener("pagehide", stopCloudSpeech);
}

// Lets the server open its connection to the voice service ahead of the text.
export function warmCloudSpeech() {
  const voice = cloudVoiceChoice();
  if (!voice) return;
  fetch("/api/tts/warm", {
    method: "POST",
    headers: { "Content-Type": "application/json", [CLIENT_HEADER]: CLIENT_ID },
    body: JSON.stringify({ voice }),
    redirect: "manual",
  }).catch(() => {});
}

interface Session {
  onEnd: (started: boolean) => void;
  abort: AbortController;
  // Scheduled and not finished yet.
  sources: Set<AudioBufferSourceNode>;
  timer: number;
  release: () => void;
  // Whether any sound has been scheduled.
  started: boolean;
}

let session: Session | null = null;

export function isCloudSpeaking(): boolean {
  return session !== null;
}

// Silences the session and gives the audio back; it reports nothing.
function close(ended: Session) {
  session = null;
  clearInterval(ended.timer);
  ended.abort.abort();
  for (const source of ended.sources) {
    try {
      source.stop();
    } catch {
      // not playing
    }
    source.disconnect();
  }
  ended.sources.clear();
  // Before anything else: the mic cannot open while it is "playback".
  setSessionType("auto");
  ended.release();
}

// A reading whose text comes bit by bit; after its end or a stop both calls do nothing.
export interface CloudReading {
  add(text: string): void;
  // No more text will come.
  finish(): void;
}

// The contract of `speak`: onEnd is called exactly once, also on a stop, and is told
// whether any sound really started. With a cloud voice, report gets the time to its first
// sound, or null when the system voice takes over.
export function speakCloud(
  text: string,
  onEnd: (started: boolean) => void,
  report?: (firstSoundMs: number | null) => void,
) {
  const reading = openCloudSpeech(onEnd, report);
  if (!reading) {
    speak(text, onEnd, rateChoice());
    return;
  }
  reading.add(text);
  reading.finish();
}

// Stops any reading before it. Null when the system voice is chosen.
export function openCloudSpeech(
  onEnd: (started: boolean) => void,
  report?: (firstSoundMs: number | null) => void,
): CloudReading | null {
  stopCloudSpeech();
  const voice = cloudVoiceChoice();
  const rate = rateChoice();
  if (!voice) return null;
  setSessionType("playback");
  unlockAudio();
  const audio = audioContext();
  const current: Session = {
    onEnd,
    abort: new AbortController(),
    sources: new Set(),
    timer: 0,
    release: holdAudio(),
    started: false,
  };
  session = current;

  // Received and not scheduled yet.
  let pending: Float32Array<ArrayBuffer>[] = [];
  let pendingSamples = 0;
  // All the text so far, and the part of it not requested yet.
  let full = "";
  let queued = "";
  // When the first text came.
  let firstAt: number | null = null;
  let finished = false;
  let requesting = false;
  // At least one answer has been received in full.
  let answered = false;
  // A later request has failed: only what is buffered is read.
  let failed = false;
  // The system voice takes over once all the text is here.
  let fellBack = false;
  // When the scheduled sound ends, on the context's clock.
  let nextTime = 0;
  const clockAtCall = audio?.currentTime ?? 0;

  // Nothing more will arrive.
  function complete(): boolean {
    return failed || (finished && !requesting && queued.trim() === "");
  }

  function readWithSystem() {
    close(current);
    report?.(null);
    speak(full, onEnd, rate);
  }

  function fallBack() {
    if (session !== current || current.started || fellBack) return;
    if (finished) {
      readWithSystem();
      return;
    }
    fellBack = true;
    clearInterval(current.timer);
    current.abort.abort();
    pending = [];
    pendingSamples = 0;
    setSessionType("auto");
    current.release();
  }

  // A request has failed.
  function fail() {
    if (session !== current || fellBack) return;
    if (!current.started) {
      fallBack();
      return;
    }
    // Sound has started: what is buffered is still read.
    failed = true;
    requesting = false;
    pump();
  }

  function end() {
    if (session !== current) return;
    close(current);
    onEnd(current.started);
  }

  function schedule(context: AudioContext, samples: Float32Array<ArrayBuffer>) {
    const buffer = context.createBuffer(1, samples.length, SAMPLE_RATE);
    buffer.copyToChannel(samples, 0);
    const source = context.createBufferSource();
    source.buffer = buffer;
    source.connect(context.destination);
    source.onended = () => {
      source.disconnect();
      current.sources.delete(source);
    };
    // Right after the one before it; after an underrun a little ahead of now.
    if (nextTime < context.currentTime) nextTime = context.currentTime + LEAD_S;
    source.start(nextTime);
    nextTime += buffer.duration;
    current.sources.add(source);
  }

  // Schedules what has arrived, and ends the reading when it has all been heard.
  function pump() {
    if (session !== current || !audio || fellBack) return;
    // "running" alone is not enough: iOS can say so while the clock stands still.
    const running = (audio.state as string) === "running";
    if (!current.started) {
      if (pendingSamples === 0 || (pendingSamples < START_SAMPLES && !answered && !complete())) return;
      if (!running || audio.currentTime <= clockAtCall) return;
    }
    try {
      for (const samples of pending) schedule(audio, samples);
    } catch {
      if (current.started) end();
      else fallBack();
      return;
    }
    pending = [];
    pendingSamples = 0;
    if (!current.started) report?.(Math.round(performance.now() - firstAt!));
    current.started = true;
    if (complete() && audio.currentTime >= nextTime) end();
  }

  async function load(text: string) {
    const response = await fetch("/api/tts", {
      method: "POST",
      headers: { "Content-Type": "application/json", [CLIENT_HEADER]: CLIENT_ID },
      body: JSON.stringify({ text, voice, rate }),
      redirect: "manual",
      signal: current.abort.signal,
    });
    if (!response.ok || !response.body) {
      fail();
      return;
    }
    const reader = response.body.getReader();
    // The first byte of a sample cut in two.
    let odd: number | null = null;
    let received = 0;
    for (;;) {
      const { done, value } = await reader.read();
      if (session !== current || fellBack) return;
      if (done) break;
      let bytes = value;
      if (odd !== null) {
        bytes = new Uint8Array(value.length + 1);
        bytes[0] = odd;
        bytes.set(value, 1);
      }
      odd = bytes.length % 2 ? bytes[bytes.length - 1] : null;
      const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
      const samples = new Float32Array(Math.floor(bytes.length / 2));
      if (samples.length === 0) continue;
      for (let i = 0; i < samples.length; i++) samples[i] = view.getInt16(i * 2, true) / 32768;
      pending.push(samples);
      pendingSamples += samples.length;
      received += samples.length;
      pump();
    }
    if (received === 0) {
      fail();
      return;
    }
    requesting = false;
    answered = true;
    request();
    pump();
  }

  // Requests what has been collected, one request at a time.
  function request() {
    if (session !== current || requesting || failed || fellBack) return;
    const text = queued.trim();
    if (text === "") return;
    queued = "";
    requesting = true;
    load(text).catch(fail);
  }

  function add(text: string) {
    if (session !== current || finished) return;
    full += text;
    queued += text;
    if (full.trim() === "") return;
    firstAt ??= performance.now();
    if (!audio) fallBack();
    else request();
  }

  function finish() {
    if (session !== current || finished) return;
    finished = true;
    if (fellBack) readWithSystem();
    else if (full.trim() === "") end();
    else pump();
  }

  current.timer = window.setInterval(() => {
    if (!audio) return;
    if (!current.started && firstAt !== null && performance.now() - firstAt >= START_LIMIT_MS) {
      fallBack();
      return;
    }
    // The promise is not waited for: on iOS it may stay pending.
    if ((audio.state as string) !== "running") audio.resume().catch(() => {});
    pump();
  }, TICK_MS);
  return { add, finish };
}

// Also stops the system voice that a fallback started.
export function stopCloudSpeech() {
  const ended = session;
  if (ended) {
    close(ended);
    ended.onEnd(ended.started);
  }
  stopSpeaking();
}
