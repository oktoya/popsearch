// Web only: the one Web Audio context of the chimes and of the cloud voice.

// The context is let go this long after its last use.
const IDLE_MS = 1200;

// Not in the TypeScript DOM types yet.
type AudioSessionNavigator = Navigator & { audioSession?: { type: string } };

let context: AudioContext | null = null;
let idleTimer = 0;
// While above zero the context must not be suspended: a voice is loading or playing.
let holds = 0;

export function audioContext(): AudioContext | null {
  return context;
}

export function cancelSuspend() {
  clearTimeout(idleTimer);
}

export function suspendLater() {
  cancelSuspend();
  const audio = context;
  if (!audio || holds > 0) return;
  idleTimer = window.setTimeout(() => {
    audio.suspend().catch(() => {});
  }, IDLE_MS);
}

// For whatever is not allowed to suspend the context while a voice uses it.
export function audioHeld(): boolean {
  return holds > 0;
}

// Keeps the context from being suspended until the returned function is called.
export function holdAudio(): () => void {
  holds++;
  cancelSuspend();
  let released = false;
  return () => {
    if (released) return;
    released = true;
    holds--;
    suspendLater();
  };
}

// Set while the audio is kept: the audio session stays "play-and-record" whatever is asked for.
let fixedSession = false;

// "playback" sounds in silent mode too; the mic cannot open while it is set.
export function setSessionType(type: "auto" | "playback") {
  try {
    const session = (navigator as AudioSessionNavigator).audioSession;
    if (session) session.type = fixedSession ? "play-and-record" : type;
  } catch {
    // Silent mode then mutes the sound.
  }
}

// Kept audio is let go after this long without another keepAudio.
const KEEP_IDLE_MS = 180000;
let kept: { source: OscillatorNode; release: () => void; timer: number } | null = null;

// Keeps the audio device on with a source that cannot be heard, and the session fixed; does
// nothing without a context. Because of WebKit bug 326069: an audio session that never ends
// never stops the capture unit, so the next recognition hears; "playback" would stop it.
export function keepAudio() {
  const audio = context;
  if (!audio) return;
  try {
    if (!kept) {
      const source = audio.createOscillator();
      const gain = audio.createGain();
      source.frequency.value = 30;
      gain.gain.value = 0.0001;
      source.connect(gain).connect(audio.destination);
      source.start();
      kept = { source, release: holdAudio(), timer: 0 };
    }
    fixedSession = true;
    setSessionType("auto");
    clearTimeout(kept.timer);
    kept.timer = window.setTimeout(letAudioGo, KEEP_IDLE_MS);
    audio.resume().catch(() => {});
  } catch {
    // Sound is optional.
  }
}

export function letAudioGo() {
  if (!kept) return;
  const { source, release, timer } = kept;
  kept = null;
  clearTimeout(timer);
  try {
    source.stop();
    source.disconnect();
  } catch {
    // Not playing.
  }
  release();
  fixedSession = false;
  setSessionType("auto");
}

// Must be called synchronously in a user gesture, or while the microphone is in use:
// iOS plays no sound otherwise.
export function unlockAudio() {
  try {
    context ??= new AudioContext();
    context.resume().catch(() => {});
    suspendLater();
  } catch {
    // Sound is optional.
  }
}
