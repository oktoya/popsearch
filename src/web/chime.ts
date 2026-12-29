// Web only: the short "띠딩" chime, made with Web Audio.

const NOTES_HZ = [880, 1320];
const NOTE_S = 0.09;
const ATTACK_S = 0.015;
const PEAK_GAIN = 0.08;
// A chime that cannot start within this is dropped, so that it never comes late.
const START_LIMIT_MS = 300;
// The audio is let go this long after the last chime.
const IDLE_MS = 1200;

let context: AudioContext | null = null;
let idleTimer = 0;

function suspendLater(audio: AudioContext) {
  clearTimeout(idleTimer);
  idleTimer = window.setTimeout(() => {
    audio.suspend().catch(() => {});
  }, IDLE_MS);
}

// Must be called synchronously in a user gesture, or while the microphone is in use:
// iOS plays no sound otherwise.
export function unlockChime() {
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
