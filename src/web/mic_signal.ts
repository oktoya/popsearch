// Turns the mic on when the iPhone shortcut has left a signal on the server.
import { invoke } from "./core";
import { listen } from "./event";

// Whether the signal turns the mic on, kept on this device.
const AUTO_MIC_KEY = "popsearch.auto-mic";
// Used without storage.
let enabled = true;

export function autoMicEnabled(): boolean {
  try {
    const saved = localStorage.getItem(AUTO_MIC_KEY);
    if (saved !== null) enabled = saved !== "false";
  } catch {
    // No storage: this page's own memory.
  }
  return enabled;
}

export function setAutoMicEnabled(on: boolean) {
  enabled = on;
  try {
    localStorage.setItem(AUTO_MIC_KEY, String(on));
  } catch {
    // As above.
  }
}

// Touch devices only: a page left open on a PC must not turn its mic on.
export function isTouchDevice(): boolean {
  return matchMedia("(pointer: coarse)").matches;
}

// ready: the page has shown its first conversation; a new one would end the listening.
export function initMicSignal(startListening: () => void, ready: Promise<unknown>) {
  if (!isTouchDevice()) return;
  let started = false;
  let taking = false;
  // Asked for while a take was in flight: it may have missed the newest signal.
  let again = false;

  async function check() {
    // A hidden page must not take what is meant for the one the user is about to see.
    if (!started || document.visibilityState !== "visible") return;
    // Turned off in the settings: the signal is left alone.
    if (!autoMicEnabled()) return;
    if (taking) {
      again = true;
      return;
    }
    taking = true;
    try {
      const asked = await invoke<boolean>("mic_take");
      // Hidden meanwhile: the mic stays off.
      if (asked && document.visibilityState === "visible") startListening();
    } catch {
      // Silent: the next trigger tries again.
    } finally {
      taking = false;
      if (again) {
        again = false;
        void check();
      }
    }
  }

  const trigger = () => void check();
  document.addEventListener("visibilitychange", trigger);
  window.addEventListener("pageshow", trigger);
  window.addEventListener("focus", trigger);
  void listen("mic", trigger);
  void ready
    .catch(() => {})
    .then(() => {
      started = true;
      trigger();
    });
}
