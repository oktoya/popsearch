// Web replacement for "@tauri-apps/api/event": one shared EventSource.
import { CLIENT_ID } from "../platform";

interface WebEvent<T> {
  event: string;
  id: number;
  payload: T;
}

type Callback = (e: WebEvent<any>) => void;

const listeners = new Map<string, Set<Callback>>();
let source: EventSource | null = null;
let lastId = 0;
let boot: string | null = null;
let askWaiting = false;
let retryTimer = 0;
let retryDelay = 1000;

export function setAskWaiting(waiting: boolean) {
  askWaiting = waiting;
}

function dispatch(event: string, id: number, payload: unknown) {
  if (event === "popsearch://done" || event === "popsearch://error") askWaiting = false;
  listeners.get(event)?.forEach((cb) => cb({ event, id, payload }));
}

function onMessage(e: MessageEvent) {
  const data = JSON.parse(e.data) as { event: string; payload: any };
  // "hello" has no id of its own, so it is handled before the id check.
  if (data.event === "hello") {
    const restarted = boot !== null && boot !== data.payload.boot;
    boot = data.payload.boot;
    if (restarted && askWaiting) {
      dispatch("popsearch://error", 0, { message: "서버가 다시 시작되었습니다. 다시 질문하세요." });
    }
    return;
  }
  const id = Number(e.lastEventId);
  if (id <= lastId) return;
  lastId = id;
  dispatch(data.event, id, data.payload);
}

function connect() {
  clearTimeout(retryTimer);
  source?.close();
  const last = lastId > 0 ? `&last=${lastId}` : "";
  const next = new EventSource(`/api/events?client=${encodeURIComponent(CLIENT_ID)}${last}`);
  next.onopen = () => {
    retryDelay = 1000;
  };
  next.onmessage = onMessage;
  next.onerror = () => {
    // While CONNECTING the browser retries by itself.
    if (next !== source || next.readyState !== EventSource.CLOSED) return;
    clearTimeout(retryTimer);
    retryTimer = window.setTimeout(connect, retryDelay);
    retryDelay = Math.min(retryDelay * 2, 10_000);
  };
  source = next;
}

export async function listen<T>(
  name: string,
  cb: (e: WebEvent<T>) => void,
): Promise<() => void> {
  let set = listeners.get(name);
  if (!set) listeners.set(name, (set = new Set()));
  set.add(cb);
  if (!source) {
    connect();
    document.addEventListener("visibilitychange", () => {
      if (document.visibilityState === "visible") connect();
    });
  }
  return () => {
    set.delete(cb);
  };
}
