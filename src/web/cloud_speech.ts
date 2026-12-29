// Web only: reading aloud with the server's cloud voice (POST /api/tts), played as it arrives.
import { CLIENT_HEADER, CLIENT_ID } from "../platform";
import { speak, stopSpeaking } from "../speak";
import { audioContext, holdAudio, setSessionType, unlockAudio } from "./audio";
// Temporary: voice timing (orders/20261229-2330)
import { showChimeCheck } from "./chime";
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
type VoiceChoice = "system" | "female" | "male";

// Used without storage.
let choice: VoiceChoice = "system";
// Whether the server offers the cloud voice.
let offered = false;

function voiceChoice(): VoiceChoice {
  try {
    const saved = localStorage.getItem(VOICE_KEY);
    if (saved === "system" || saved === "female" || saved === "male") choice = saved;
  } catch {
    // No storage: this page's own memory.
  }
  return choice;
}

function setVoiceChoice(value: VoiceChoice) {
  choice = value;
  try {
    localStorage.setItem(VOICE_KEY, value);
  } catch {
    // As above.
  }
}

// The voice the next reading uses, or null for the system voice.
function cloudVoiceChoice(): "female" | "male" | null {
  const value = voiceChoice();
  return offered && value !== "system" ? value : null;
}

export function cloudVoiceChosen(): boolean {
  return cloudVoiceChoice() !== null;
}

// The settings row; shown once the server says it offers the voice.
export function initVoiceSetting() {
  const row = document.createElement("div");
  row.className = "setting-row web-hidden";
  const label = document.createElement("label");
  label.className = "setting-label";
  label.htmlFor = "web-voice";
  label.textContent = "읽어 주는 목소리";
  const select = document.createElement("select");
  select.id = "web-voice";
  for (const [value, name] of [["system", "시스템"], ["female", "여자"], ["male", "남자"]]) {
    select.add(new Option(name, value));
  }
  select.value = voiceChoice();
  select.addEventListener("change", () => setVoiceChoice(select.value as VoiceChoice));
  row.append(label, select);
  const note = document.createElement("div");
  note.className = "setting-msg setting-note web-hidden";
  note.textContent = "시스템이 아니면 읽을 글이 Microsoft Azure로 전송됩니다";
  document.getElementById("settings")!.append(row, note);

  invoke<boolean>("tts_available")
    .then((available) => {
      offered = available === true;
      row.classList.toggle("web-hidden", !offered);
      note.classList.toggle("web-hidden", !offered);
    })
    .catch(() => {});

  window.addEventListener("pagehide", stopCloudSpeech);
}

// Lets the server open its connection to the voice service ahead of the text.
export function warmCloudSpeech() {
  if (!cloudVoiceChosen()) return;
  fetch("/api/tts/warm", {
    method: "POST",
    headers: { [CLIENT_HEADER]: CLIENT_ID },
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

// The contract of `speak`: onEnd is called exactly once, also on a stop, and is told
// whether any sound really started.
export function speakCloud(text: string, onEnd: (started: boolean) => void) {
  stopCloudSpeech();
  const voice = cloudVoiceChoice();
  if (!voice) {
    speak(text, onEnd);
    return;
  }
  const calledAt = performance.now();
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
  // Nothing more will arrive.
  let complete = false;
  // When the scheduled sound ends, on the context's clock.
  let nextTime = 0;
  const clockAtCall = audio?.currentTime ?? 0;
  let responseMs: number | null = null;

  const elapsed = () => Math.round(performance.now() - calledAt);

  function fallBack(reason: string) {
    if (session !== current || current.started) return;
    close(current);
    // Temporary: voice timing (orders/20261229-2330)
    showChimeCheck(`음성 점검: 시스템 음성으로 바꿈 · ${reason}`);
    speak(text, onEnd);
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
    if (session !== current || !audio) return;
    // "running" alone is not enough: iOS can say so while the clock stands still.
    const running = (audio.state as string) === "running";
    if (!current.started) {
      if (pendingSamples === 0 || (pendingSamples < START_SAMPLES && !complete)) return;
      if (!running || audio.currentTime <= clockAtCall) return;
    }
    try {
      for (const samples of pending) schedule(audio, samples);
    } catch {
      if (current.started) end();
      else fallBack("재생 오류");
      return;
    }
    pending = [];
    pendingSamples = 0;
    if (!current.started) {
      current.started = true;
      // Temporary: voice timing (orders/20261229-2330)
      const firstSound = elapsed() + Math.round(LEAD_S * 1000);
      showChimeCheck(`음성 점검: 첫 소리 ${firstSound}ms (서버 응답 ${responseMs}ms)`);
    }
    if (complete && audio.currentTime >= nextTime) end();
  }

  async function load() {
    const response = await fetch("/api/tts", {
      method: "POST",
      headers: { "Content-Type": "application/json", [CLIENT_HEADER]: CLIENT_ID },
      body: JSON.stringify({ text, voice }),
      redirect: "manual",
      signal: current.abort.signal,
    });
    responseMs = elapsed();
    if (!response.ok || !response.body) {
      fallBack(`서버 응답 ${response.status}`);
      return;
    }
    const reader = response.body.getReader();
    // The first byte of a sample cut in two.
    let odd: number | null = null;
    for (;;) {
      const { done, value } = await reader.read();
      if (session !== current) return;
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
      pump();
    }
    complete = true;
    if (!current.started && pendingSamples === 0) fallBack("데이터 없음");
    else pump();
  }

  if (!audio) {
    fallBack("소리 장치 없음");
    return;
  }
  current.timer = window.setInterval(() => {
    if (!current.started && performance.now() - calledAt >= START_LIMIT_MS) {
      fallBack(`시간 초과 · 소리 장치 ${audio.state}`);
      return;
    }
    // The promise is not waited for: on iOS it may stay pending.
    if ((audio.state as string) !== "running") audio.resume().catch(() => {});
    pump();
  }, TICK_MS);
  load().catch(() => {
    if (session !== current) return;
    if (!current.started) {
      fallBack("요청 실패");
      return;
    }
    // Sound has started: what is buffered is still read.
    complete = true;
    pump();
  });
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
