// The paste button: puts what was copied in another app into the input and the attachments.
// iOS lets a page read the clipboard only on a tap, after its own confirmation.
import type { WebActions } from "./init";

const NOTHING_TO_PASTE = "붙여넣을 글이나 이미지가 없습니다.";
const PASTE_FAILED = "붙여넣지 못했습니다. 입력창을 길게 눌러 붙여넣으세요.";

const URL_ONLY = /^\s*(https?|file):\S+\s*$/i;

async function readText(item: ClipboardItem, type: string) {
  return (await item.getType(type)).text();
}

// Must be called directly from the click handler: nothing may run before read().
async function readClipboard() {
  const items = await navigator.clipboard.read();
  const files: File[] = [];
  const texts: string[] = [];
  let failure: unknown = null;
  // One failing part must not lose the others.
  const attempt = async (part: () => Promise<void>) => {
    try {
      await part();
    } catch (e) {
      failure = e;
    }
  };
  for (const item of items) {
    const image = item.types.find((type) => type.startsWith("image/"));
    if (image) {
      await attempt(async () => {
        const blob = await item.getType(image);
        const extension = image.slice("image/".length).split("+")[0];
        files.push(new File([blob], `붙여넣은 이미지.${extension}`, { type: image }));
      });
    }
    if (item.types.includes("text/plain")) {
      await attempt(async () => {
        const text = await readText(item, "text/plain");
        // iOS adds the address when an image is copied.
        if (text.trim() !== "" && !(image && URL_ONLY.test(text))) texts.push(text);
      });
    } else if (!image && item.types.includes("text/uri-list")) {
      await attempt(async () => {
        const lines = (await readText(item, "text/uri-list")).split(/\r?\n/);
        const uri = lines.find((line) => line.trim() !== "" && !line.startsWith("#"));
        if (uri) texts.push(uri);
      });
    }
  }
  return { files, text: texts.join("\n"), failure };
}

// The user dismissing the confirmation is a NotAllowedError too.
function report(actions: WebActions, error: unknown) {
  if ((error as { name?: string } | null)?.name !== "NotAllowedError") actions.showError(PASTE_FAILED);
}

export function initPaste(button: HTMLButtonElement, actions: WebActions, abortListening: () => void) {
  const input = document.getElementById("query") as HTMLTextAreaElement;
  let reading = false;

  function insert(text: string) {
    // A voice session started meanwhile would overwrite the text.
    abortListening();
    const before = input.value;
    const separator = before === "" || /\s$/.test(before) ? "" : " ";
    // Setting the value leaves the caret at the end; the input is not focused.
    input.value = before + separator + text;
    actions.autoGrow();
    input.scrollTop = input.scrollHeight;
  }

  async function paste() {
    reading = true;
    try {
      const { files, text, failure } = await readClipboard();
      if (files.length > 0) actions.addFiles(files);
      if (text !== "") insert(text);
      if (files.length === 0 && text === "") {
        if (failure) report(actions, failure);
        else actions.showError(NOTHING_TO_PASTE);
      }
    } catch (e) {
      report(actions, e);
    } finally {
      reading = false;
    }
  }

  // Keeps the focus (and the on-screen keyboard) as it is.
  button.addEventListener("mousedown", (e) => e.preventDefault());
  button.addEventListener("click", () => {
    if (reading || input.disabled) return;
    abortListening();
    void paste();
  });

  // Shown only while there is no text, so that typed text keeps the whole width.
  return function refresh() {
    const hidden = input.value.trim() !== "";
    if (button.hidden === hidden) return;
    button.hidden = hidden;
    // The input's width has changed, and with it the height its text needs.
    actions.autoGrow();
  };
}
