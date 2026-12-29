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

// "playback" sounds in silent mode too; the mic cannot open while it is set.
export function setSessionType(type: "auto" | "playback") {
  try {
    const session = (navigator as AudioSessionNavigator).audioSession;
    if (session) session.type = type;
  } catch {
    // Silent mode then mutes the sound.
  }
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
