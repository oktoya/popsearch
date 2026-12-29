// Web-only UI: bar layout and buttons, camera, voice input, pages and the "#q=" URL fragment.
import type { ModelKey } from "../provider_api";
import { unlockSpeech } from "../speak";
import { initCamera } from "./camera";
import { playChime, unlockChime } from "./chime";
import { initVoiceSetting, warmCloudSpeech } from "./cloud_speech";
import { initInbox } from "./inbox";
import { autoMicEnabled, initMicSignal, isTouchDevice, setAutoMicEnabled } from "./mic_signal";
import { initPaste } from "./paste";
import { endsWithReadRequest } from "./read_request";
import {
  abortSpeech,
  type SpeechCallbacks,
  speechSupported,
  startSpeech,
  stopSpeech,
} from "./speech";
import { initSwipe } from "./swipe";
import { initUpdate } from "./update";
import { initVoiceTrial, keepTalkAudio, logMic, trialMethod } from "./voice_trial";

export interface WebActions {
  settingsReady: Promise<unknown>;
  // Shows the conversation in progress; a send waits for it.
  resume: () => Promise<void>;
  newConversation: () => Promise<void>;
  submit: () => void;
  send: (text: string, model: ModelKey | null, web: boolean) => void;
  // Whether the next question searches the web, and the bar's switch for it.
  webSearch: () => boolean;
  toggleWebSearch: () => void;
  // The model of the next question, and the bar's button for the next one.
  modelName: () => string;
  cycleModel: () => void;
  hasAttachments: () => boolean;
  // Whether an answer is in progress; nothing can be sent meanwhile.
  answering: () => boolean;
  // Also stops the reading.
  stopAnswer: () => void;
  // Whether an answer is being read aloud.
  reading: () => boolean;
  stopReading: () => void;
  // Whether the conversation is a spoken one.
  voiceTalk: () => boolean;
  hasMicDevice: () => boolean;
  addFiles: (files: File[]) => void;
  autoGrow: () => void;
  showError: (message: string) => void;
  // Page changes; none of them focuses an input.
  showChat: () => void;
  showHistory: () => void;
  showSettings: () => void;
}

export interface WebBar {
  // Call whenever the input, the attachments, the mic device, web search, the model or
  // whether an answer is in progress or being read aloud may have changed.
  refresh: () => void;
  abortListening: () => void;
  // Whether the mic session is on (starting or hearing).
  isListening: () => boolean;
  // Turns the mic on after a reading, without a gesture; false when it is not to be done now.
  listenAgain: () => boolean;
  // Whether the input's text came from the mic; asked once, when it is sent.
  takeDictated: () => boolean;
}

const SPEECH_DENIED = "마이크 또는 음성 인식 권한이 필요합니다. Safari 설정에서 허용하세요.";
const SPEECH_ERRORS: Record<string, string> = {
  "not-allowed": SPEECH_DENIED,
  "service-not-allowed": SPEECH_DENIED,
  network: "음성 인식에 연결할 수 없습니다.",
  "audio-capture": "마이크를 사용할 수 없습니다.",
};

type Shape = [tag: string, attributes: Record<string, string>];

const SEND_SHAPES: Shape[] = [
  ["path", { d: "M19 5v6a3 3 0 0 1-3 3H6" }],
  ["path", { d: "M10 10l-4 4 4 4" }],
];
const STOP_SHAPES: Shape[] = [
  ["rect", { x: "6", y: "6", width: "12", height: "12", rx: "1", fill: "currentColor" }],
];
const CAMERA_SHAPES: Shape[] = [
  ["path", { d: "M3 9a2 2 0 0 1 2-2h2.5L9 4.5h6L16.5 7H19a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" }],
  ["circle", { cx: "12", cy: "13", r: "3.5" }],
];
const CLIPBOARD_SHAPES: Shape[] = [
  ["path", { d: "M9 4H7a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V6a2 2 0 0 0-2-2h-2" }],
  ["rect", { x: "9", y: "2", width: "6", height: "4", rx: "1" }],
];
const COMPOSE_SHAPES: Shape[] = [
  ["path", { d: "M11 4H6a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-5" }],
  ["path", { d: "M18 3a2.1 2.1 0 0 1 3 3l-9 9-4 1 1-4z" }],
];

const GLOBE_SHAPES: Shape[] = [
  ["circle", { cx: "12", cy: "12", r: "9" }],
  ["path", { d: "M3 12h18" }],
  ["path", { d: "M12 3a14 14 0 0 1 0 18a14 14 0 0 1 0-18z" }],
];

const MAX_QUESTION_CHARS = 8000;
// Just after an answer ends, a tap meant to stop it must not send.
const ANSWER_END_GUARD_MS = 500;
// A dictated question that is to be sent by itself goes after this long without new text.
const AUTO_SEND_MS = 1500;
// In a voice conversation it then waits for an answer in progress, looking this often.
const ANSWER_WAIT_MS = 300;
// Trial method 3: the pause between the end of a reading and the mic.
const LISTEN_AGAIN_MS = 1000;
const FRAGMENT_MODELS: Record<string, ModelKey> = { h: "haiku", s: "sonnet", o: "opus" };

// Decodes what it can; malformed sequences stay as they are, "+" stays "+".
function safeDecode(s: string): string {
  return s.replace(/(%[0-9a-f]{2})+/gi, (run) => {
    try {
      return decodeURIComponent(run);
    } catch {
      return run;
    }
  });
}

function parseFragment(hash: string) {
  if (!hash.startsWith("#q=")) return null;
  const [query, ...rest] = hash.slice(3).split("&");
  const params = new Map(rest.map((p) => p.split("=", 2) as [string, string]));
  return {
    text: Array.from(safeDecode(query).trim()).slice(0, MAX_QUESTION_CHARS).join(""),
    model: FRAGMENT_MODELS[params.get("m") ?? ""] ?? null,
    web: params.get("web") === "1",
  };
}

function hideRow(controlId: string, withNote: boolean) {
  const row = document.getElementById(controlId)?.closest(".setting-row");
  row?.classList.add("web-hidden");
  if (withNote) row?.nextElementSibling?.classList.add("web-hidden");
}

// A line icon in the style of the mic icon in index.html.
function lineIcon(className: string, shapes: Shape[]) {
  const SVG = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(SVG, "svg");
  const attributes = {
    class: className,
    viewBox: "0 0 24 24",
    width: "20",
    height: "20",
    fill: "none",
    stroke: "currentColor",
    "stroke-width": "2",
    "stroke-linecap": "round",
    "stroke-linejoin": "round",
    "aria-hidden": "true",
  };
  for (const [name, value] of Object.entries(attributes)) svg.setAttribute(name, value);
  for (const [tag, shapeAttributes] of shapes) {
    const shape = document.createElementNS(SVG, tag);
    for (const [name, value] of Object.entries(shapeAttributes)) shape.setAttribute(name, value);
    svg.appendChild(shape);
  }
  return svg;
}

function barButton(id: string, content: string | Node, title: string, onClick: () => void) {
  const button = document.createElement("button");
  button.id = id;
  button.type = "button";
  button.append(content);
  button.title = title;
  button.setAttribute("aria-label", title);
  button.addEventListener("click", onClick);
  document.getElementById("bar")!.appendChild(button);
  return button;
}

// The settings rows of the mic that the shortcut turns on; only where its signal can be used.
function initAutoMicSetting() {
  if (!isTouchDevice() || !speechSupported()) return;
  const row = document.createElement("div");
  row.className = "setting-row";
  const label = document.createElement("label");
  const box = document.createElement("input");
  box.id = "web-auto-mic";
  box.type = "checkbox";
  box.checked = autoMicEnabled();
  box.addEventListener("change", () => setAutoMicEnabled(box.checked));
  label.append(box, " 동작 버튼으로 열 때 마이크 저절로 켜기");
  row.append(label);
  const note = document.createElement("div");
  note.className = "setting-msg setting-note";
  note.textContent = "단축어에 마이크 신호를 넣었을 때만 동작합니다";
  document.getElementById("settings")!.append(row, note);
}

// The mic and the send button at the right end of the first bar row.
function initVoiceSlot(
  actions: WebActions,
  sendButton: HTMLButtonElement,
): WebBar & { startBySignal: () => void } {
  const input = document.getElementById("query") as HTMLTextAreaElement;
  const micButton = document.getElementById("mic-btn") as HTMLButtonElement;
  const supported = speechSupported();
  let listening = false;
  // Whether the listening session hears already.
  let ready = false;
  // The label of the stop button that the send button is now, or null.
  let stopLabel: string | null = null;
  // What was going on at the last refresh, and when an answer or a reading last ended.
  let wasAnswering = false;
  let wasReading = false;
  let answerEndedAt = -Infinity;
  const justAnswered = () => performance.now() - answerEndedAt < ANSWER_END_GUARD_MS;
  // Whether the input's text came from the mic.
  let dictated = false;
  // Set while a dictated question is about to be sent by itself.
  let autoSendTimer = 0;
  // The listening was stopped by a tap: its last words send nothing.
  let stoppedByTap = false;

  function refresh() {
    if (input.value === "") dictated = false;
    const hasContent = input.value.trim() !== "" || actions.hasAttachments();
    micButton.hidden = !(listening || (supported && actions.hasMicDevice()));
    const answering = actions.answering();
    const reading = actions.reading();
    if ((wasAnswering && !answering) || (wasReading && !reading)) {
      answerEndedAt = performance.now();
    }
    wasAnswering = answering;
    wasReading = reading;
    // While reading, only with nothing to send: otherwise it sends.
    const label = answering ? "답변 중지" : reading && !hasContent ? "읽기 중지" : null;
    if (label !== stopLabel) {
      stopLabel = label;
      markSendButton();
    }
    // Disabled, not hidden: nothing appears under a finger about to tap the mic.
    sendButton.disabled = stopLabel === null && !hasContent;
  }

  function markSendButton() {
    const label = stopLabel ?? "보내기";
    sendButton.title = label;
    sendButton.setAttribute("aria-label", label);
    sendButton.replaceChildren(lineIcon("web-send-icon", stopLabel ? STOP_SHAPES : SEND_SHAPES));
  }

  // Stopping keeps the focus (and the on-screen keyboard) as it is.
  sendButton.addEventListener("mousedown", (e) => {
    if (stopLabel || justAnswered()) e.preventDefault();
  });
  sendButton.addEventListener("click", () => {
    unlockChime();
    if (stopLabel) actions.stopAnswer();
    else if (!justAnswered() && !input.disabled) actions.submit();
  });

  function setListening(on: boolean) {
    listening = on;
    ready = false;
    markButton();
    refresh();
  }

  function markButton() {
    const label = !listening ? "음성 입력" : ready ? "듣기 중지" : "마이크 켜는 중 (눌러서 취소)";
    micButton.title = label;
    micButton.setAttribute("aria-label", label);
    micButton.setAttribute("aria-pressed", String(listening));
    micButton.classList.toggle("starting", listening && !ready);
    micButton.classList.toggle("listening", listening && ready);
  }

  function markReady() {
    if (!listening || ready) return;
    ready = true;
    markButton();
    // Without a gesture iOS allows the sound only while the microphone is in use.
    unlockChime();
    playChime();
    if (actions.voiceTalk()) keepTalkAudio();
  }

  function cancelAutoSend() {
    clearTimeout(autoSendTimer);
  }

  // Each new text starts the wait again; it goes on after the recognition has ended.
  function scheduleAutoSend() {
    cancelAutoSend();
    const text = input.value;
    if (stoppedByTap || text.trim() === "") return;
    if (!endsWithReadRequest(text) && !actions.voiceTalk()) return;
    let waited = false;
    const send = () => {
      if (actions.answering() && actions.voiceTalk()) {
        waited = true;
        autoSendTimer = window.setTimeout(send, ANSWER_WAIT_MS);
        return;
      }
      if (input.value !== text || input.disabled || actions.answering()) return;
      // The voice conversation was ended meanwhile.
      if (!actions.voiceTalk() && (waited || !endsWithReadRequest(text))) return;
      actions.submit();
    };
    autoSendTimer = window.setTimeout(send, AUTO_SEND_MS);
  }

  // Trial method 3: the start that is waiting.
  let pendingStart = 0;
  function cancelPendingStart() {
    clearTimeout(pendingStart);
  }

  function abortListening() {
    cancelPendingStart();
    // Also after the recognition has ended: a send may still be waiting.
    cancelAutoSend();
    if (!listening) return;
    abortSpeech();
    setListening(false);
  }

  // byTap: false when there is no gesture (the shortcut's signal).
  function startListening(byTap = true) {
    cancelPendingStart();
    cancelAutoSend();
    stoppedByTap = false;
    actions.stopReading();
    warmCloudSpeech();
    // Still inside the tap: the answer may be sent and read without another one.
    if (byTap) unlockSpeech();
    if (byTap) unlockChime();
    const before = input.value;
    const separator = before === "" || /\s$/.test(before) ? "" : " ";
    const callbacks: SpeechCallbacks = {
      onReady: markReady,
      onText: (text) => {
        // For a browser that never reports the start of the sound.
        markReady();
        const heard = text.trimStart();
        const next = heard === "" ? before : before + separator + heard;
        const changed = next !== input.value;
        input.value = next;
        if (heard !== "") dictated = true;
        actions.autoGrow();
        input.scrollTop = input.scrollHeight;
        if (changed) scheduleAutoSend();
      },
      onEnd: () => setListening(false),
      onError: (code) => {
        cancelAutoSend();
        setListening(false);
        if (SPEECH_ERRORS[code]) actions.showError(SPEECH_ERRORS[code]);
      },
    };
    if (startSpeech(callbacks, byTap)) setListening(true);
  }

  function otherPageShown() {
    return ["history", "history-view", "settings"].some(
      (id) => !document.getElementById(id)!.hidden,
    );
  }

  // The mic asked for from outside the page: as a tap on it, but never a stop.
  function startBySignal() {
    if (listening || !supported || input.disabled) return;
    // Closing a page does not abort the listening; only showing one does.
    if (otherPageShown()) actions.showChat();
    startListening(false);
  }

  // Why the mic is not to be turned on after a reading, or null.
  function whyNotAgain() {
    if (listening) return "듣는 중";
    if (!supported) return "인식 미지원";
    if (!actions.hasMicDevice()) return "마이크 없음";
    if (input.disabled) return "입력창 비활성";
    if (input.value.trim() !== "") return "입력창에 글";
    if (document.hidden) return "가려짐";
    if (otherPageShown()) return "다른 화면";
    return null;
  }

  function startAgain() {
    startListening(false);
    if (!listening) logMic("안 켬: 시작 실패");
    return listening;
  }

  // The mic after a reading of a voice conversation: it does not get in the way of anything.
  function listenAgain() {
    const why = whyNotAgain();
    if (why) {
      logMic(`안 켬: ${why}`);
      return false;
    }
    if (trialMethod() !== 3) return startAgain();
    cancelPendingStart();
    pendingStart = window.setTimeout(() => {
      const later = actions.voiceTalk() ? whyNotAgain() : "음성 대화 끝";
      if (later) logMic(`안 켬: ${later}`);
      else startAgain();
    }, LISTEN_AGAIN_MS);
    return true;
  }

  // Keeps the focus (and the on-screen keyboard) as it is.
  micButton.addEventListener("mousedown", (e) => e.preventDefault());
  micButton.addEventListener("click", () => {
    if (listening) {
      stoppedByTap = true;
      cancelAutoSend();
      stopSpeech();
    } else if (!input.disabled) startListening();
  });

  // Fired by the user's typing only: what they typed stays.
  input.addEventListener("input", abortListening);

  const panels = new MutationObserver((records) => {
    if (records.some((r) => !(r.target as HTMLElement).hidden)) abortListening();
  });
  for (const id of ["history", "history-view", "settings"]) {
    panels.observe(document.getElementById(id)!, { attributeFilter: ["hidden"] });
  }
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) abortListening();
  });
  window.addEventListener("pagehide", abortListening);

  setListening(false);
  function takeDictated() {
    const was = dictated;
    dictated = false;
    return was;
  }
  return {
    refresh,
    abortListening,
    isListening: () => listening,
    takeDictated,
    listenAgain,
    startBySignal,
  };
}

// The web search switch at the right end of the thin line.
function initWebSearchToggle(actions: WebActions, line: HTMLElement) {
  const button = document.createElement("button");
  button.id = "web-search-btn";
  button.type = "button";
  button.title = "웹 검색";
  button.setAttribute("aria-label", "웹 검색");
  button.append(lineIcon("web-search-icon", GLOBE_SHAPES), "웹 검색");
  // Keeps the focus (and the on-screen keyboard) as it is.
  button.addEventListener("mousedown", (e) => e.preventDefault());
  button.addEventListener("click", () => actions.toggleWebSearch());
  line.appendChild(button);
  const mark = () => button.setAttribute("aria-pressed", String(actions.webSearch()));
  mark();
  return mark;
}

// The model pill at the left end of the thin line, in a button that moves to the next model.
function initModelButton(actions: WebActions, line: HTMLElement) {
  const button = document.createElement("button");
  button.id = "web-model-btn";
  button.type = "button";
  button.append(document.getElementById("model-pill")!);
  // Keeps the focus (and the on-screen keyboard) as it is.
  button.addEventListener("mousedown", (e) => e.preventDefault());
  button.addEventListener("click", () => actions.cycleModel());
  line.appendChild(button);
  const mark = () => button.setAttribute("aria-label", `모델 바꾸기 (지금 ${actions.modelName()})`);
  mark();
  return mark;
}

const PAGE_NAMES = ["대화", "기록", "설정"];

// Chat, history and settings side by side; an opened conversation is a step inside history.
function initPages(actions: WebActions, dots: HTMLElement) {
  const byId = (id: string) => document.getElementById(id)!;
  const results = byId("results");
  const list = byId("history");
  const view = byId("history-view");
  const settings = byId("settings");
  const current = () => (!settings.hidden ? 2 : !list.hidden || !view.hidden ? 1 : 0);
  const shows = [actions.showChat, actions.showHistory, actions.showSettings];

  function goTo(page: number) {
    if (page !== current() || !view.hidden) shows[page]();
  }

  const buttons = PAGE_NAMES.map((name, page) => {
    const button = document.createElement("button");
    button.type = "button";
    button.setAttribute("aria-label", name);
    button.addEventListener("click", () => goTo(page));
    dots.appendChild(button);
    return button;
  });

  function mark() {
    const page = current();
    buttons.forEach((button, i) => {
      if (i === page) button.setAttribute("aria-current", "page");
      else button.removeAttribute("aria-current");
    });
  }

  const backToList = (step: 1 | -1) => step === -1 && !view.hidden;
  const drop = initSwipe({
    element: () => [settings, view, list].find((el) => !el.hidden) ?? results,
    canMove: (step) => backToList(step) || (current() + step >= 0 && current() + step <= 2),
    move: (step) => goTo(backToList(step) ? 1 : current() + step),
  });

  const observer = new MutationObserver(() => {
    drop();
    mark();
  });
  for (const el of [list, view, settings]) observer.observe(el, { attributeFilter: ["hidden"] });
  mark();
}

export function initWeb(actions: WebActions): WebBar {
  const input = document.getElementById("query") as HTMLTextAreaElement;
  document.documentElement.classList.add("web");
  hideRow("hotkey", false);
  hideRow("capture-selection", true);
  hideRow("autostart", true);
  // Above the server update row.
  initAutoMicSetting();
  // The bar exists by the time the preview is tapped.
  initVoiceSetting(actions.stopReading, () => bar.refresh());
  initVoiceTrial(actions.reading, speechSupported());
  initUpdate();

  const picker = document.createElement("input");
  picker.id = "web-camera-input";
  picker.type = "file";
  // Without "capture", iOS offers the library, the camera and files; it converts HEIC to JPEG.
  picker.accept = "image/jpeg,image/png,image/gif,image/webp";
  picker.multiple = true;
  picker.hidden = true;
  picker.addEventListener("change", () => {
    const files = Array.from(picker.files ?? []);
    // So that the same photo can be chosen again.
    picker.value = "";
    actions.addFiles(files);
  });
  document.body.appendChild(picker);

  // Its click handler is added by initCamera.
  const cameraButton = barButton(
    "web-camera-btn",
    lineIcon("web-icon", CAMERA_SHAPES),
    "사진 넣기",
    () => {},
  );
  initCamera(cameraButton, actions, () => picker.click());
  // Its click handler is added by initPaste.
  const pasteButton = typeof navigator.clipboard?.read === "function"
    ? barButton("web-paste-btn", lineIcon("web-icon", CLIPBOARD_SHAPES), "붙여넣기", () => {})
    : null;
  const newButton = barButton("web-new-btn", lineIcon("web-icon", COMPOSE_SHAPES), "새 대화", () => {
    actions.newConversation().then(() => input.focus());
  });
  // Its click handler is added by initVoiceSlot.
  const sendButton = barButton("web-send-btn", lineIcon("web-send-icon", SEND_SHAPES), "보내기", () => {});

  // History and settings are reached by swiping and by the page dots.
  const byId = (id: string) => document.getElementById(id)!;
  byId("history-btn").hidden = true;
  byId("settings-btn").hidden = true;

  // Row 1 and a thin line under it. The DOM order is the visual order, which is also the tab order.
  const line = document.createElement("div");
  line.className = "web-bar-line";
  const dots = document.createElement("div");
  dots.id = "web-dots";
  const markModel = initModelButton(actions, line);
  line.append(dots);
  byId("bar").append(cameraButton, input);
  if (pasteButton) byId("bar").append(pasteButton);
  byId("bar").append(newButton, byId("mic-btn"), sendButton, line);
  const markWebSearch = initWebSearchToggle(actions, line);
  initPages(actions, dots);
  const voice = initVoiceSlot(actions, sendButton);
  const refreshPaste = pasteButton && initPaste(pasteButton, actions, voice.abortListening);
  const bar: WebBar = {
    refresh: () => {
      refreshPaste?.();
      voice.refresh();
      markWebSearch();
      markModel();
    },
    abortListening: voice.abortListening,
    isListening: voice.isListening,
    takeDictated: voice.takeDictated,
    listenAgain: voice.listenAgain,
  };

  // A newer fragment replaces one that is still starting its conversation.
  let sequence = 0;
  async function handleFragment() {
    const hash = location.hash;
    if (!parseFragment(hash)) return;
    await actions.settingsReady;
    // Read again: another call may have taken the fragment meanwhile.
    const request = parseFragment(location.hash);
    if (!request) return;
    history.replaceState(null, "", location.pathname + location.search);
    const mine = ++sequence;
    if (request.text === "") {
      input.focus();
      return;
    }
    await actions.newConversation();
    if (mine !== sequence) return;
    actions.send(request.text, request.model, request.web);
  }

  window.addEventListener("hashchange", () => {
    handleFragment().catch(() => {});
  });
  // A link with a question starts its own conversation.
  const ready = parseFragment(location.hash)
    ? handleFragment().catch(() => {})
    : actions.resume();
  initInbox(actions, voice.abortListening, ready);
  initMicSignal(voice.startBySignal, ready);
  return bar;
}
