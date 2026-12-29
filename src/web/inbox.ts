// Takes what was shared from outside the page (the iPhone share sheet) from the server's
// inbox, into the attachments and the input. Nothing is sent.
import { invoke } from "./core";
import { listen } from "./event";
import type { WebActions } from "./init";

type InboxItem =
  | { kind: "file"; name: string; mediaType: string; data: string }
  | { kind: "text"; text: string };

// The image types that can be attached as they are.
const ATTACHABLE_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"];
// iOS Safari cannot draw a larger canvas; attachments are shrunk further anyway.
const MAX_CANVAS_SIDE = 4096;

function toFile(item: Extract<InboxItem, { kind: "file" }>): File {
  const bin = atob(item.data);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  return new File([bytes], item.name, { type: item.mediaType });
}

// HEIC and AVIF are not attachment types, but Safari can decode them. A file that
// cannot be converted stays as it is, so that the usual message shows.
async function toJpeg(file: File): Promise<File> {
  if (!file.type.startsWith("image/") || ATTACHABLE_TYPES.includes(file.type)) return file;
  const url = URL.createObjectURL(file);
  try {
    const img = new Image();
    img.src = url;
    await img.decode();
    const scale = Math.min(1, MAX_CANVAS_SIDE / Math.max(img.naturalWidth, img.naturalHeight));
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.round(img.naturalWidth * scale));
    canvas.height = Math.max(1, Math.round(img.naturalHeight * scale));
    canvas.getContext("2d")?.drawImage(img, 0, 0, canvas.width, canvas.height);
    const blob = await new Promise<Blob | null>((resolve) =>
      canvas.toBlob(resolve, "image/jpeg", 0.9),
    );
    if (!blob) return file;
    const name = file.name.replace(/\.[a-z0-9]+$/i, "") + ".jpg";
    return new File([blob], name, { type: "image/jpeg" });
  } catch {
    return file;
  } finally {
    URL.revokeObjectURL(url);
  }
}

// ready: the page has shown its first conversation; a new one would clear what was taken.
export function initInbox(actions: WebActions, abortListening: () => void, ready: Promise<unknown>) {
  const input = document.getElementById("query") as HTMLTextAreaElement;
  let started = false;
  let taking = false;
  // Asked for while a take was in flight: it may have missed the newest item.
  let again = false;

  function showChatPage() {
    const away = ["history", "history-view", "settings"].some(
      (id) => !document.getElementById(id)!.hidden,
    );
    if (away) actions.showChat();
  }

  function insert(text: string) {
    // A voice session would overwrite the text.
    abortListening();
    const before = input.value;
    const separator = before === "" || /\s$/.test(before) ? "" : " ";
    input.value = before + separator + text;
    actions.autoGrow();
    input.scrollTop = input.scrollHeight;
  }

  async function apply(items: InboxItem[]) {
    if (items.length === 0) return;
    showChatPage();
    const files: File[] = [];
    const texts: string[] = [];
    for (const item of items) {
      if (item.kind === "file") files.push(await toJpeg(toFile(item)));
      else texts.push(item.text);
    }
    if (files.length > 0) actions.addFiles(files);
    if (texts.length > 0) insert(texts.join("\n"));
  }

  async function check() {
    // A hidden page must not take what the user is about to look for in another one.
    if (!started || document.visibilityState !== "visible") return;
    if (taking) {
      again = true;
      return;
    }
    taking = true;
    try {
      await apply(await invoke<InboxItem[]>("inbox_take"));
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
  void listen("inbox", trigger);
  void ready
    .catch(() => {})
    .then(() => {
      started = true;
      trigger();
    });
}
