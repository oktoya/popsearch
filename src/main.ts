import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { renderMarkdown, linkifyToNodes } from "./render";
import { copyAnswer, copyBlock, copyCodeBlock, flashCopied } from "./copy";
import { askApi, resetConversation, stopApi, type ModelKey, type Source } from "./provider_api";
import { fileToAttachment, rawImageToAttachment, MAX_ATTACHMENTS, type Attachment } from "./images";
import { initSettingsPanel, loadSettings, capturingHotkey, type Settings } from "./settings";
import { normalizeFences, modelDisplayName } from "./export";
import { initHistoryPanel, type ConversationDetail } from "./history";
import { IS_WEB } from "./platform";
import { initWeb, type WebBar } from "./web/init";
import { cancelEndChime, playEndChime, unlockChime } from "./web/chime";
import { letAudioGo } from "./web/audio";
import { keepTalkAudio, logMic, markReadingEnd } from "./web/voice_trial";
import {
  cloudVoiceChosen,
  isCloudSpeaking,
  openCloudSpeech,
  speakCloud,
  type CloudReading,
  stopCloudSpeech,
  stopVoicePreview,
  warmCloudSpeech,
} from "./web/cloud_speech";
import { speak, stopSpeaking, isSpeaking, speechOutputSupported, unlockSpeech } from "./speak";

const IS_MAC = navigator.userAgent.includes("Mac");
// Web build only; set by initWeb at the end of this file.
let webBar: WebBar | null = null;
if (IS_MAC) document.getElementById("history-btn")?.setAttribute("title", "기록 (Cmd+H)");
const input = document.getElementById("query") as HTMLTextAreaElement;
const micBtn = document.getElementById("mic-btn") as HTMLButtonElement;
const results = document.getElementById("results") as HTMLDivElement;

const chips = document.getElementById("chips") as HTMLDivElement;
let attachments: Attachment[] = [];

const attachError = document.createElement("div");
attachError.id = "attach-error";
attachError.hidden = true;
chips.after(attachError);
let attachErrorTimer = 0;

function showAttachError(msg: string) {
  attachError.textContent = msg;
  attachError.hidden = false;
  clearTimeout(attachErrorTimer);
  attachErrorTimer = window.setTimeout(() => {
    attachError.hidden = true;
  }, 4000);
}

function truncateName(name: string): string {
  const chars = Array.from(name);
  return chars.length > 24 ? chars.slice(0, 24).join("") + "…" : name;
}

function renderChips() {
  chips.textContent = "";
  attachments.forEach((att, i) => {
    const chip = document.createElement("div");
    chip.className = "chip";
    if (att.kind === "image") {
      const img = document.createElement("img");
      img.src = att.thumb;
      chip.appendChild(img);
    } else {
      chip.classList.add("file-chip");
      const label = document.createElement("span");
      label.className = "chip-name";
      label.textContent = "📄 " + truncateName(att.name);
      chip.appendChild(label);
    }
    const rm = document.createElement("button");
    rm.type = "button";
    rm.className = "chip-remove";
    rm.textContent = "\u2715";
    rm.addEventListener("click", () => {
      attachments.splice(i, 1);
      renderChips();
      input.focus();
    });
    chip.appendChild(rm);
    chips.appendChild(chip);
  });
  chips.hidden = attachments.length === 0;
  updateModelPill();
}

function clearAttachments() {
  attachments = [];
  renderChips();
}

async function addFiles(files: File[]) {
  for (const file of files) {
    if (attachments.length >= MAX_ATTACHMENTS) break;
    try {
      const res = await fileToAttachment(file);
      if ("error" in res) {
        showAttachError(res.error);
      } else if (attachments.length < MAX_ATTACHMENTS) {
        attachments.push(res.att);
        renderChips();
      }
    } catch (_) {
      showAttachError(`지원하지 않는 형식입니다: ${file.name}`);
    }
  }
}

input.addEventListener("paste", (e) => {
  const items = Array.from(e.clipboardData?.items ?? []);
  const files = items
    .filter((it) => it.kind === "file")
    .map((it) => it.getAsFile())
    .filter((f): f is File => f !== null);
  if (files.length === 0) return;
  e.preventDefault();
  addFiles(files);
});

window.addEventListener("dragover", (e) => e.preventDefault());
window.addEventListener("drop", (e) => {
  e.preventDefault();
  const files = Array.from(e.dataTransfer?.files ?? []);
  if (files.length > 0) addFiles(files);
});

let currentAnswer: HTMLDivElement | null = null;
let currentRaw = "";
let renderQueued = false;
let renderFrame = 0;
let settings: Settings = {
  provider: "cli",
  web_search: false,
  hotkey: "CommandOrControl+Shift+Space",
  capture_selection: true,
  default_model: "haiku",
};
// Web search state of the conversation (its last question's); null follows the setting.
let webOverride: boolean | null = null;
// webOverride of the conversation in progress while a history conversation is viewed.
let savedWeb: { value: boolean | null } | null = null;

function webSearchOn() {
  return webOverride ?? settings.web_search;
}

function setWebOverride(value: boolean | null) {
  webOverride = value;
  // Also refreshes the web bar.
  updateModelPill();
}

let conversationId: number | null = null;
let convEpoch = 0;
let pendingSave: {
  text: string;
  thumbs: string[];
  provider: string;
  model: ModelKey;
  web: boolean;
  imageCount: number;
  fileNames: string[];
  ctxKey: string;
  // Web only: taken over from another page, so finishing must not focus the input.
  resumed?: boolean;
  // A stop has been asked for.
  stopping?: boolean;
  // Web CLI only: the "ask" request, which a stop must not overtake.
  asked?: Promise<void>;
  // Web only: asked by voice, so the end of its reading is told with a chime.
  spoken?: boolean;
} | null = null;

// An answer is in progress: the input stays usable, only sending waits.
let answering = false;

function setAnswering(on: boolean) {
  answering = on;
  // The web's send button follows it.
  webBar?.refresh();
}

// Just after an answer ends, an Escape meant to stop it is ignored.
const ANSWER_END_GUARD_MS = 500;
let answerEndedAt = -Infinity;

// The spoken version of one turn's answer, and the button that reads it.
interface Voice {
  text: string;
  button?: HTMLButtonElement;
}
// Of the turn being answered.
let currentVoice: Voice | null = null;
// The one being read now.
let readingVoice: Voice | null = null;
// Web only: the automatic reading of a spoken turn; after its natural end the mic opens again in a
// voice conversation, or a chime tells the end.
let chimeVoice: Voice | null = null;
// Web only: the turn's spoken version arrives in parts. Null before the first part and after
// the whole text; reading is null when the first part was not read.
let partReading: { voice: Voice; reading: CloudReading | null } | null = null;
// Web only: a voice conversation, in which every answer is read.
let voiceTalk = false;
const VOICE_TALK_KEY = "popsearch.voice-talk";

// The stored id lets a reloaded page go on with it.
function setVoiceTalk(on: boolean) {
  voiceTalk = on;
  if (!IS_WEB) return;
  if (on) keepTalkAudio();
  else letAudioGo();
  try {
    if (!on) localStorage.removeItem(VOICE_TALK_KEY);
    else if (conversationId !== null) {
      localStorage.setItem(VOICE_TALK_KEY, String(conversationId));
    }
  } catch {
    // No storage: this page's own memory.
  }
}

function storedVoiceTalk(): string | null {
  try {
    return localStorage.getItem(VOICE_TALK_KEY);
  } catch {
    return null;
  }
}

// At the first voice event of a turn: a spoken question makes this a voice conversation.
function startVoiceTalk() {
  if (!IS_WEB || !pendingSave?.spoken || pendingSave.resumed || pendingSave.stopping) return;
  if (canReadAloud()) setVoiceTalk(true);
}

function markListenButton(voice: Voice) {
  if (voice.button) voice.button.textContent = voice === readingVoice ? "■ 그만" : "🔊 듣기";
}

function stopReading() {
  // Also when nothing is being read any more: its end chime may still be trying.
  cancelEndChime();
  // The settings page's preview is a reading too.
  if (IS_WEB) stopVoicePreview();
  const voice = readingVoice;
  if (!voice) return;
  // Cleared first: this end is not one "by itself".
  readingVoice = null;
  // A stopped reading has no chime.
  chimeVoice = null;
  if (IS_WEB) markReadingEnd();
  // The web's stop ends both voices.
  if (IS_WEB) stopCloudSpeech();
  else stopSpeaking();
  markListenButton(voice);
  webBar?.refresh();
}

// Web only: a cloud voice is chosen in the settings and the server offers it.
function useCloudVoice(): boolean {
  return IS_WEB && cloudVoiceChosen();
}

function canReadAloud(): boolean {
  return useCloudVoice() || speechOutputSupported();
}

function isReading(): boolean {
  return isSpeaking() || (IS_WEB && isCloudSpeaking());
}

function readVoice(voice: Voice) {
  if (!canReadAloud()) return;
  stopReading();
  readingVoice = voice;
  markListenButton(voice);
  // On the web speakCloud also reads with the system voice, at the chosen speed.
  const read = IS_WEB ? speakCloud : speak;
  read(voice.text, (started) => readingEnded(voice, started));
  // After read: the cloud voice may just have made the audio context.
  if (voiceTalk) keepTalkAudio();
  webBar?.refresh();
}

function readingEnded(voice: Voice, started: boolean) {
  if (readingVoice !== voice) return;
  readingVoice = null;
  // As after an answer: an Escape meant to stop the reading is ignored.
  answerEndedAt = performance.now();
  if (IS_WEB) markReadingEnd();
  markListenButton(voice);
  webBar?.refresh();
  if (chimeVoice === voice) {
    chimeVoice = null;
    chimeAfterReading(started);
  } else if (voiceTalk) logMic("안 켬: 말로 물은 답의 자동 읽기가 아님");
}

// In a voice conversation the mic is turned on instead, and its ready chime is the one heard.
// Dropped, not postponed, while the mic listens: it would mix into it.
function chimeAfterReading(started: boolean) {
  if (!started || webBar?.isListening()) {
    if (voiceTalk) logMic(`안 켬: ${started ? "듣는 중" : "읽기 소리 없음"}`);
    return;
  }
  if (voiceTalk && webBar?.listenAgain()) return;
  playEndChime();
}

function addListenButton(actions: HTMLElement, voice: Voice) {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "listen-btn";
  button.addEventListener("click", () => {
    if (voice === readingVoice) {
      setVoiceTalk(false);
      stopReading();
      return;
    }
    if (IS_WEB && useCloudVoice()) {
      // Before unlockSpeech: stopping would cancel its utterance as well.
      stopReading();
      // Still inside the tap: the sound may come later, from either voice.
      unlockSpeech();
      unlockChime();
    }
    readVoice(voice);
  });
  voice.button = button;
  markListenButton(voice);
  actions.appendChild(button);
}

// The first part of a turn starts a cloud reading; the later ones are added to it.
function onVoicePart(text: string) {
  if (!pendingSave) return;
  if (partReading) {
    if (!partReading.reading) return;
    partReading.voice.text += text;
    partReading.reading.add(text);
    return;
  }
  const voice: Voice = { text };
  partReading = { voice, reading: null };
  startVoiceTalk();
  if (!useCloudVoice()) return;
  if (pendingSave.resumed || pendingSave.stopping || webBar?.isListening()) return;
  stopReading();
  const reading = openCloudSpeech((started) => readingEnded(voice, started));
  if (!reading) return;
  currentVoice = voice;
  readingVoice = voice;
  partReading.reading = reading;
  if (voiceTalk) keepTalkAudio();
  if (pendingSave.spoken) chimeVoice = voice;
  reading.add(text);
  webBar?.refresh();
}

// A turn that ends without the whole spoken version: its reading is finished with what it has.
function endPartReading() {
  const open = partReading;
  partReading = null;
  if (!open?.reading) return;
  open.reading.finish();
  currentVoice = null;
}

function onVoice(text: string) {
  if (!pendingSave) return;
  if (partReading?.reading) {
    // Read already, or stopped by the user: the rest is added, nothing is started again.
    const { voice, reading } = partReading;
    partReading = null;
    const rest = text.slice(voice.text.length);
    voice.text = text;
    reading.add(rest);
    reading.finish();
    return;
  }
  if (!partReading) startVoiceTalk();
  currentVoice = { text };
  // Not into the web mic while it listens.
  if (!pendingSave.resumed && !pendingSave.stopping && !webBar?.isListening()) {
    readVoice(currentVoice);
    // After readVoice, which stops any reading before it.
    if (pendingSave.spoken) chimeVoice = readingVoice;
  }
}

async function stopAnswer() {
  // A settings preview alone does not end the voice conversation.
  if (answering || readingVoice) setVoiceTalk(false);
  stopReading();
  const save = pendingSave;
  if (!answering || !save || save.stopping) return;
  save.stopping = true;
  if (save.provider === "api") {
    stopApi();
    return;
  }
  try {
    if (save.asked) await save.asked;
    // The turn may have ended meanwhile.
    if (pendingSave !== save) return;
    await invoke("stop_answer");
  } catch (e) {
    save.stopping = false;
    showAttachError(String(e));
  }
}

// A touch device, where focusing the input opens the on-screen keyboard.
function coarsePointer() {
  return matchMedia("(pointer: coarse)").matches;
}

interface Turn {
  question: string;
  answer: string;
  model: string;
  imageCount: number;
  fileNames: string[];
}
// Finished turns of the live conversation, and how many of them each context
// (API: "api"; CLI: one per model key) has already seen.
let transcript: Turn[] = [];
let seenCounts: Record<string, number> = {};

const PREFIX_KEYS: Record<string, ModelKey> = {
  h: "haiku",
  "ㅗ": "haiku",
  s: "sonnet",
  "ㄴ": "sonnet",
  o: "opus",
  "ㅐ": "opus",
};

// Web only: the model chosen with the bar's model button; null follows the setting.
let modelPick: ModelKey | null = null;

function defaultModel(): ModelKey {
  if (IS_WEB && modelPick) return modelPick;
  const m = settings.default_model;
  return m === "sonnet" || m === "opus" ? m : "haiku";
}

const CODE_KEYS: Record<string, ModelKey> = {
  KeyH: "haiku",
  KeyS: "sonnet",
  KeyO: "opus",
};

// Pure decision part: which model a leading "/x " prefix selects, or null.
function decidePrefix(
  text: string,
  hasImages: boolean,
  prefixCode: string | null,
): { model: ModelKey; text: string } | null {
  if (text.length < 2 || text[0] !== "/") return null;
  let rest: string | null = null;
  if (text.length >= 3 && text[2] === " ") rest = text.slice(3);
  else if (hasImages && text.length === 2) rest = "";
  if (rest === null) return null;
  const ch = text[1].toLowerCase();
  const latin = ch === "h" || ch === "s" || ch === "o" ? PREFIX_KEYS[ch] : undefined;
  const model =
    latin ??
    (prefixCode ? CODE_KEYS[prefixCode] : undefined) ??
    PREFIX_KEYS[ch];
  if (!model) return null;
  return { model, text: rest };
}

// Physical key used for the prefix letter (works on any keyboard layout).
let prefixCode: string | null = null;

function parseModel(
  text: string,
  hasImages: boolean,
): { model: ModelKey; text: string; prefixed: boolean } {
  const d = decidePrefix(text, hasImages, prefixCode);
  if (d) return { model: d.model, text: d.text, prefixed: true };
  if (modelOverride) return { model: modelOverride, text, prefixed: true };
  return { model: defaultModel(), text, prefixed: false };
}

// One-question model override set with Alt+Up / Alt+Down (null = none).
let modelOverride: ModelKey | null = null;
const MODEL_ORDER: ModelKey[] = ["haiku", "sonnet", "opus"];

function stepModel(dir: 1 | -1) {
  const cur = parseModel(input.value, attachments.length > 0).model;
  const idx = MODEL_ORDER.indexOf(cur) + dir;
  if (idx < 0 || idx >= MODEL_ORDER.length) return;
  modelOverride = MODEL_ORDER[idx];
  updateModelPill();
}

const MODEL_NAMES: Record<ModelKey, string> = { haiku: "Haiku", sonnet: "Sonnet", opus: "Opus" };

// Web only: the next model after the one shown, for the rest of the conversation.
function cycleModel() {
  const shown = parseModel(input.value, attachments.length > 0).model;
  modelOverride = null;
  modelPick = MODEL_ORDER[(MODEL_ORDER.indexOf(shown) + 1) % MODEL_ORDER.length];
  updateModelPill();
}

const modelPill = document.getElementById("model-pill") as HTMLSpanElement;

function updateModelPill() {
  const parsed = parseModel(input.value, attachments.length > 0);
  modelPill.textContent = MODEL_NAMES[parsed.model] + (parsed.prefixed ? " (이번만)" : "");
  modelPill.classList.toggle("once", parsed.prefixed);
  if (!IS_WEB) {
    const web = webSearchOn();
    const key = IS_MAC ? "Cmd+Enter" : "Alt+Enter";
    if (web) modelPill.textContent += " · 🌐";
    modelPill.classList.toggle("web", web);
    modelPill.title = web ? `웹 검색 켬 (${key}로 끄고 보내기)` : `${key}로 웹 검색 켜고 보내기`;
  }
  // Runs after every change of the input or the attachments.
  if (IS_WEB) webBar?.refresh();
}

function transcriptToContextText(turns: Turn[]): string {
  const parts: string[] = [];
  for (const t of turns) {
    parts.push("## 질문");
    if (t.question.trim() !== "") parts.push(t.question);
    for (let i = 0; i < t.imageCount; i++) parts.push("(이미지 첨부됨)");
    for (const n of t.fileNames) parts.push(`(파일 첨부됨: ${n})`);
    parts.push("## 답변");
    parts.push(normalizeFences(t.answer));
  }
  return parts.join("\n\n") + "\n";
}

function buildProviderText(text: string, ctxKey: string): string {
  const unseen = transcript.slice(seenCounts[ctxKey] ?? 0);
  // For the model only: never in the question shown or saved.
  const marker = voiceTalk ? "\n\n<popsearch-spoken/>" : "";
  if (unseen.length === 0) return text + marker;
  return (
    "다음은 이전 대화 기록입니다. 이 맥락을 이어서 마지막 질문에 답하세요.\n\n" +
    "<previous_conversation>\n" +
    transcriptToContextText(unseen) +
    "\n</previous_conversation>\n\n" +
    "질문: " +
    text +
    marker
  );
}

// Live (question) screen is visible again: put the caret in the question input.
function focusQuery() {
  if (historyPanel.isOpen() || panel.isOpen()) return;
  // On the web this would open the on-screen keyboard.
  if (IS_WEB) {
    autoGrow();
    return;
  }
  input.focus();
  const n = input.value.length;
  input.setSelectionRange(n, n);
  autoGrow();
}

const panel = initSettingsPanel(
  (s) => {
    if (s.web_search !== settings.web_search) webOverride = null;
    if (s.default_model !== settings.default_model) modelPick = null;
    settings = s;
    updateModelPill();
  },
  () => focusQuery(),
  () => {
    for (const k of Object.keys(seenCounts)) {
      if (k !== "api") seenCounts[k] = 0;
    }
  },
);
const settingsReady = loadSettings().then((s) => {
  settings = s;
  updateModelPill();
});

function buildQuestion(
  text: string,
  thumbs: string[],
  fileNames: string[] = [],
): HTMLDivElement {
  const q = document.createElement("div");
  q.className = "question";
  if (thumbs.length > 0 || fileNames.length > 0) {
    const row = document.createElement("div");
    row.className = "question-images";
    thumbs.forEach((src) => {
      const img = document.createElement("img");
      img.src = src;
      row.appendChild(img);
    });
    fileNames.forEach((n) => {
      const f = document.createElement("span");
      f.className = "file-chip-static";
      f.textContent = "📄 " + truncateName(n);
      row.appendChild(f);
    });
    q.appendChild(row);
  }
  const label = document.createElement("div");
  linkifyToNodes(text).forEach((n) => label.appendChild(n));
  q.appendChild(label);
  return q;
}

function answerMetaText(model: string, web: boolean, modelId?: string | null): string {
  return modelDisplayName(model, modelId) + (web ? " · 🌐 웹 검색" : "");
}

function buildAnswerMeta(model: string, web: boolean, modelId?: string | null): HTMLDivElement {
  const el = document.createElement("div");
  el.className = "answer-meta";
  el.textContent = answerMetaText(model, web, modelId);
  return el;
}

const DEFAULT_PLACEHOLDER = "무엇이든 물어보세요";

// Sticky question: one zero-height sticky overlay per scroll container shows the
// question of the turn currently being read. Questions themselves never move.
const stickyUpdaters = new Map<HTMLElement, () => void>();

function initStickyQuestion(container: HTMLElement) {
  const overlay = document.createElement("div");
  overlay.className = "sticky-q";
  const box = document.createElement("div");
  box.className = "sticky-q-box";
  box.hidden = true;
  overlay.appendChild(box);
  let curTurn: Element | null = null;
  let raf = 0;
  let animRaf = 0;

  function ensureOverlay() {
    if (container.firstElementChild !== overlay) container.prepend(overlay);
  }

  function update() {
    ensureOverlay();
    const refTop = overlay.getBoundingClientRect().top;
    const turns = Array.from(container.querySelectorAll(":scope > .turn"));
    let cur: Element | null = null;
    let next: Element | null = null;
    for (let i = 0; i < turns.length; i++) {
      const q = turns[i].firstElementChild as HTMLElement | null;
      if (q && q.getBoundingClientRect().top < refTop - 1) {
        cur = turns[i];
        next = turns[i + 1] ?? null;
      } else {
        break;
      }
    }
    if (!cur || cur.getBoundingClientRect().bottom < refTop) {
      box.hidden = true;
      curTurn = null;
      return;
    }
    if (cur !== curTurn || box.hidden) {
      const q = cur.firstElementChild as HTMLElement;
      const label = q.lastElementChild as HTMLElement | null;
      const text = (label?.textContent ?? "").trim();
      box.textContent = text === "" ? "(이미지·파일 첨부)" : text;
      curTurn = cur;
    }
    box.hidden = false;
    const boxHeight = box.offsetHeight;
    let shift = 0;
    if (next) {
      const nextTop = next.getBoundingClientRect().top;
      if (nextTop - refTop < boxHeight) shift = boxHeight - (nextTop - refTop);
    }
    box.style.transform = shift > 0 ? `translateY(-${shift}px)` : "translateY(0)";
  }

  function schedule() {
    if (raf) return;
    raf = requestAnimationFrame(() => {
      raf = 0;
      update();
    });
  }

  function cancelAnim() {
    if (animRaf) {
      cancelAnimationFrame(animRaf);
      animRaf = 0;
    }
  }

  box.addEventListener("click", (e) => {
    e.stopPropagation();
    if (!curTurn) return;
    const q = curTurn.firstElementChild as HTMLElement | null;
    if (!q) return;
    cancelAnim();
    const start = container.scrollTop;
    const target = Math.max(
      0,
      start + (q.getBoundingClientRect().top - overlay.getBoundingClientRect().top),
    );
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      container.scrollTop = target;
      return;
    }
    const t0 = performance.now();
    const step = (now: number) => {
      const p = Math.min(1, (now - t0) / 200);
      const eased = 1 - Math.pow(1 - p, 3);
      container.scrollTop = start + (target - start) * eased;
      animRaf = p < 1 ? requestAnimationFrame(step) : 0;
    };
    animRaf = requestAnimationFrame(step);
  });

  container.addEventListener("scroll", schedule, { passive: true });
  container.addEventListener("wheel", cancelAnim, { passive: true });
  container.addEventListener("touchstart", cancelAnim, { passive: true });
  window.addEventListener("resize", schedule);
  stickyUpdaters.set(container, schedule);
}

function refreshSticky(container: HTMLElement) {
  stickyUpdaters.get(container)?.();
}

function renderMessages(body: HTMLElement, conv: ConversationDetail) {
  conv.messages.forEach((m) => {
    const a = document.createElement("div");
    a.className = "answer";
    a.innerHTML = renderMarkdown(m.answer);
    const turn = document.createElement("div");
    turn.className = "turn";
    turn.appendChild(buildQuestion(m.question, m.images));
    turn.appendChild(buildAnswerMeta(m.model, m.web, m.model_id));
    turn.appendChild(a);
    body.appendChild(turn);
    addCopyButtons(a);
    addPreviews(a);
    addSources(a, m.sources ?? []);
  });
  refreshSticky(body);
}

// The turn that is being answered, at the end of the live conversation.
function appendTurn(question: HTMLElement, model: string, web: boolean) {
  const a = document.createElement("div");
  a.className = "answer";
  const turn = document.createElement("div");
  turn.className = "turn";
  turn.appendChild(question);
  turn.appendChild(buildAnswerMeta(model, web));
  turn.appendChild(a);
  results.appendChild(turn);
  refreshSticky(results);
  currentAnswer = a;
  currentRaw = "";
  currentVoice = null;
  partReading = null;
}

function conversationTurns(conv: ConversationDetail): Turn[] {
  return conv.messages.map((m) => ({
    question: m.question,
    answer: m.answer,
    model: m.model,
    imageCount: m.images.length,
    fileNames: [],
  }));
}

const historyPanel = initHistoryPanel({
  renderConversation: renderMessages,
  onOpen: () => panel.close(true),
  onClose: () => focusQuery(),
  onViewChange: (conv) => {
    if (!conv) {
      // Left without continuing: back to the conversation in progress.
      if (savedWeb) {
        const { value } = savedWeb;
        savedWeb = null;
        setWebOverride(value);
      }
      input.placeholder = DEFAULT_PLACEHOLDER;
      return;
    }
    // Set here, not in continueFrom: the web bar toggle may change it while viewing.
    savedWeb ??= { value: webOverride };
    const last = conv.messages[conv.messages.length - 1];
    if (last) setWebOverride(last.web);
    const t = conv.title.length > 30 ? conv.title.slice(0, 30) + "…" : conv.title;
    input.placeholder = `「${t}」에 이어서 질문`;
    input.focus();
    const n = input.value.length;
    input.setSelectionRange(n, n);
  },
  onDeleted: (id) => {
    if (conversationId === id) {
      conversationId = null;
      setVoiceTalk(false);
    }
  },
});
document.getElementById("settings-btn")!.addEventListener("click", () => {
  historyPanel.close(true);
});

invoke<string | null>("get_hotkey_error").then(async (err) => {
  if (!err) return;
  historyPanel.close(true);
  await panel.open();
  const stored = await loadSettings();
  panel.showHotkeyMessage(
    `단축키(${stored.hotkey})를 등록하지 못했습니다. 다른 단축키를 지정하세요.`,
  );
});

function renderCurrent() {
  renderQueued = false;
  if (!currentAnswer) return;
  syncFollow();
  const top = results.scrollTop;
  currentAnswer.innerHTML = renderMarkdown(currentRaw);
  if (follow) {
    followScroll();
  } else if (results.scrollTop !== top) {
    results.scrollTop = top;
    lastScrollTop = results.scrollTop;
  }
}

function scheduleRender() {
  if (renderQueued) return;
  renderQueued = true;
  renderFrame = requestAnimationFrame(renderCurrent);
}

function cancelPendingRender() {
  if (renderQueued) cancelAnimationFrame(renderFrame);
  renderQueued = false;
}

// Web only: a table scrolls sideways by itself, not with the page.
function scrollingTable(table: Element) {
  const scroll = document.createElement("div");
  scroll.className = "table-scroll";
  table.replaceWith(scroll);
  scroll.appendChild(table);
  return scroll;
}

// What is copied: the element without the web's table wrappers.
function withoutTableWraps(el: HTMLElement): HTMLElement {
  if (el.classList.contains("table-wrap")) return el.querySelector("table")!;
  const clone = el.cloneNode(true) as HTMLElement;
  clone.querySelectorAll(".table-wrap, .table-scroll").forEach((wrap) => {
    const table = wrap.querySelector("table");
    if (table) wrap.replaceWith(table);
  });
  return clone;
}

// Returns the row of buttons under the answer.
function addCopyButtons(answer: HTMLDivElement) {
  Array.from(answer.children).forEach((child) => {
    if (!(child instanceof HTMLElement)) return;
    if (IS_WEB && child.tagName === "TABLE") {
      // The button stays outside the part that scrolls.
      const wrap = document.createElement("div");
      wrap.className = "table-wrap";
      child.classList.add("has-copy");
      child.replaceWith(wrap);
      wrap.appendChild(child);
      scrollingTable(child);
      child = wrap;
    }
    if (child.tagName === "HR") return;
    if (child.classList.contains("code-block")) return;
    child.classList.add("has-copy");
    const btn = document.createElement("button");
    btn.className = "copy-btn block-copy";
    btn.textContent = "복사";
    child.appendChild(btn);
  });
  // Tables inside quotes and lists.
  if (IS_WEB) {
    answer.querySelectorAll("table").forEach((table) => {
      if (!table.parentElement!.classList.contains("table-scroll")) scrollingTable(table);
    });
  }
  const actions = document.createElement("div");
  actions.className = "answer-actions";
  const all = document.createElement("button");
  all.className = "copy-all";
  all.textContent = "전체 복사";
  actions.appendChild(all);
  answer.after(actions);
  return actions;
}

type LinkKind = { kind: "youtube"; id: string } | { kind: "image" } | null;

function classifyLink(href: string): LinkKind {
  let u: URL;
  try {
    u = new URL(href);
  } catch (_) {
    return null;
  }
  if (u.protocol !== "http:" && u.protocol !== "https:") return null;
  const host = u.hostname.toLowerCase().replace(/^(www|m)\./, "");
  const idOk = (s: string | null | undefined) => (s && /^[A-Za-z0-9_-]{6,20}$/.test(s) ? s : null);
  if (host === "youtube.com") {
    if (u.pathname === "/watch") {
      const id = idOk(u.searchParams.get("v"));
      if (id) return { kind: "youtube", id };
    }
    const m = u.pathname.match(/^\/shorts\/([^/]+)/);
    const id = idOk(m && m[1]);
    if (id) return { kind: "youtube", id };
  } else if (host === "youtu.be") {
    const id = idOk(u.pathname.slice(1).split("/")[0]);
    if (id) return { kind: "youtube", id };
  }
  if (/\.(png|jpe?g|gif|webp)$/i.test(u.pathname)) return { kind: "image" };
  return null;
}

// Previews for links in a finished answer. Placed right after the answer element
// (before its answer-actions); never part of the copied answer.
function addPreviews(answer: HTMLElement) {
  const inline = new Set<string>();
  answer.querySelectorAll("img").forEach((img) => {
    img.loading = "lazy";
    img.addEventListener("error", () => img.remove());
    inline.add(img.src);
  });
  const seen = new Set<string>();
  const cards: HTMLElement[] = [];
  let yt = 0;
  let imgs = 0;
  answer.querySelectorAll("a").forEach((a) => {
    const href = a.href;
    if (!href || seen.has(href)) return;
    const c = classifyLink(href);
    if (!c) return;
    const label = (a.textContent || "").trim();
    if (c.kind === "youtube") {
      if (yt >= 3) return;
      seen.add(href);
      yt++;
      const card = document.createElement("div");
      card.className = "preview-card preview-yt";
      card.dataset.url = href;
      const wrap = document.createElement("div");
      wrap.className = "preview-thumb";
      const img = document.createElement("img");
      img.src = `https://i.ytimg.com/vi/${c.id}/hqdefault.jpg`;
      img.loading = "lazy";
      img.addEventListener("error", () => card.remove());
      const play = document.createElement("span");
      play.className = "preview-play";
      play.textContent = "▶";
      wrap.appendChild(img);
      wrap.appendChild(play);
      const cap = document.createElement("div");
      cap.className = "preview-caption";
      cap.textContent = label && label !== href ? label : href;
      card.appendChild(wrap);
      card.appendChild(cap);
      cards.push(card);
    } else {
      if (imgs >= 4 || inline.has(href)) return;
      seen.add(href);
      imgs++;
      const card = document.createElement("div");
      card.className = "preview-card preview-img";
      card.dataset.url = href;
      const img = document.createElement("img");
      img.src = href;
      img.loading = "lazy";
      img.addEventListener("error", () => card.remove());
      card.appendChild(img);
      cards.push(card);
    }
  });
  let strip: HTMLElement | null = null;
  if (cards.length > 0) {
    strip = document.createElement("div");
    strip.className = "preview-strip";
    cards.forEach((c) => strip!.appendChild(c));
    answer.after(strip);
  }
  let pages = 0;
  answer.querySelectorAll("a").forEach((a) => {
    const href = a.href;
    if (pages >= 4 || !href || seen.has(href)) return;
    if (classifyLink(href) !== null) return;
    let u: URL;
    try {
      u = new URL(href);
    } catch (_) {
      return;
    }
    if (u.protocol !== "http:" && u.protocol !== "https:") return;
    if (u.pathname.startsWith("/search")) return;
    seen.add(href);
    pages++;
    const label = (a.textContent || "").trim();
    invoke<string | null>("page_og_image", { url: href })
      .then((imgUrl) => {
        if (!imgUrl || !answer.isConnected) return;
        if (inline.has(imgUrl)) return;
        if (strip && Array.from(strip.querySelectorAll("img")).some((i) => i.src === imgUrl)) return;
        const domain = sourceDomain(href);
        const card = document.createElement("div");
        card.className = "preview-card preview-og";
        card.dataset.url = href;
        const img = document.createElement("img");
        img.src = imgUrl;
        img.loading = "lazy";
        img.addEventListener("error", () => card.remove());
        const cap = document.createElement("div");
        cap.className = "preview-caption";
        cap.textContent = `${label && label !== href ? label : domain} — ${domain}`;
        card.appendChild(img);
        card.appendChild(cap);
        if (!strip) {
          strip = document.createElement("div");
          strip.className = "preview-strip";
          answer.after(strip);
        }
        strip.appendChild(card);
      })
      .catch(() => {});
  });
}

function sourceDomain(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./, "");
  } catch (_) {
    return url;
  }
}

// Sources block: placed before the answer's answer-actions (after any preview
// strip); never part of the copied answer.
function addSources(answer: HTMLElement, sources: Source[]) {
  if (sources.length === 0) return;
  const box = document.createElement("div");
  box.className = "sources";
  const head = document.createElement("div");
  head.className = "sources-title";
  head.textContent = "출처";
  box.appendChild(head);
  sources.forEach((s, i) => {
    const row = document.createElement("div");
    row.className = "source-item";
    row.dataset.url = s.url;
    const domain = sourceDomain(s.url);
    row.textContent = `${i + 1}. ${s.title && s.title.trim() !== "" ? s.title : domain} — ${domain}`;
    box.appendChild(row);
  });
  let n = answer.nextElementSibling;
  while (n && !n.classList.contains("answer-actions")) n = n.nextElementSibling;
  if (n) n.before(box);
  else answer.after(box);
}

function scrollToBottom() {
  results.scrollTop = results.scrollHeight;
  lastScrollTop = results.scrollTop;
}

// Follow state: automatic scrolling keeps the view at the bottom until the user
// moves up, and resumes once the user is back at the bottom.
const FOLLOW_THRESHOLD = 24;
let follow = true;
let lastScrollTop = 0;

function bottomDistance(): number {
  return results.scrollHeight - results.scrollTop - results.clientHeight;
}

// Applies the user's movement since the last known position; also called before
// automatic scrolls, in case the scroll event has not been delivered yet.
// Only a strictly downward move resumes: the late event of our own scroll does
// not move, and must not undo a wheel-up. A distance <= 1 is "at bottom" (macOS
// rubber-band bounce, content shrinking).
function syncFollow() {
  const top = results.scrollTop;
  if (top > lastScrollTop && bottomDistance() <= FOLLOW_THRESHOLD) follow = true;
  else if (top < lastScrollTop && bottomDistance() > 1) follow = false;
  lastScrollTop = top;
}

function followScroll() {
  syncFollow();
  if (follow) scrollToBottom();
}

results.addEventListener(
  "wheel",
  (e) => {
    if (e.ctrlKey || e.deltaY >= 0) return;
    if (results.scrollHeight <= results.clientHeight) return;
    follow = false;
  },
  { passive: true },
);
results.addEventListener("scroll", syncFollow, { passive: true });

function enableInput(focus: boolean) {
  setAnswering(false);
  input.disabled = false;
  if (focus) input.focus();
}

// At the end of an answer the user may be busy elsewhere: take the focus only from nowhere.
function finishAnswer(focus: boolean) {
  answerEndedAt = performance.now();
  const active = document.activeElement;
  enableInput(
    focus &&
      (!active || active === document.body) &&
      !panel.isOpen() &&
      !historyPanel.isOpen() &&
      (window.getSelection()?.isCollapsed ?? true) &&
      !(IS_WEB && coarsePointer()),
  );
}

function send(text: string, model: ModelKey, toggleWeb = false) {
  // Asked before the input is cleared.
  const spoken = IS_WEB && (webBar?.takeDictated() ?? false);
  if (IS_WEB) webBar?.abortListening();
  stopReading();
  if (IS_WEB) {
    // Inside the user's tap when there is one: the answer may be read aloud later.
    unlockChime();
    warmCloudSpeech();
  }
  const web = toggleWeb ? !webSearchOn() : webSearchOn();
  // The conversation follows this question from now on.
  setWebOverride(web);
  // A sent question decides the state: nothing to restore.
  savedWeb = null;
  const atts = attachments;
  clearAttachments();
  // The web bar stays usable on the settings page; the answer is on the chat page.
  if (IS_WEB) panel.close(true);
  historyPanel.close(true);
  const thumbs: string[] = [];
  const fileNames: string[] = [];
  for (const a of atts) {
    if (a.kind === "image") thumbs.push(a.thumb);
    else fileNames.push(a.name);
  }
  const q = buildQuestion(text, thumbs, fileNames);
  const ctxKey = settings.provider === "api" ? "api" : web ? model + ":web" : model;
  const providerText = buildProviderText(text, ctxKey);
  pendingSave = {
    text,
    thumbs,
    provider: settings.provider,
    model,
    web,
    imageCount: thumbs.length,
    fileNames,
    ctxKey,
    spoken,
  };
  appendTurn(q, model, web);
  input.value = "";
  prefixCode = null;
  modelOverride = null;
  autoGrow();
  setAnswering(true);
  // Disabled when continuing from the history view.
  const locked = input.disabled;
  input.disabled = false;
  // Closes the on-screen keyboard, so that it does not cover the answer.
  if (IS_WEB && coarsePointer()) input.blur();
  else if (locked) input.focus();
  follow = true;
  scrollToBottom();
  if (settings.provider === "api") {
    askApi(providerText, atts, web, model, settings.api_model_version ?? "auto", {
      onChunk,
      onDone,
      onError,
      onStatus: showStatus,
      onVoice,
      onVoicePart,
    });
  } else {
    const request = {
      text: providerText,
      model,
      webSearch: web,
      attachments: atts.map((a) =>
        a.kind === "image"
          ? { kind: "image", media_type: a.mediaType, data: a.data, name: a.name }
          : a.kind === "pdf"
            ? { kind: "pdf", media_type: "application/pdf", data: a.data, name: a.name }
            : { kind: "text", text: a.text, name: a.name },
      ),
    };
    if (IS_WEB) pendingSave.asked = askCliWeb(pendingSave, request);
    else invoke("ask", request);
  }
}

// Web only: the server has one CLI session owner, which another window may take over.
// The server also saves the turn, so it is told what the history needs.
async function askCliWeb(save: NonNullable<typeof pendingSave>, request: { text: string }) {
  const { text, ctxKey } = save;
  const epoch = convEpoch;
  const record = {
    conversationId,
    question: storedQuestion(save),
    images: save.thumbs,
  };
  const ask = (takeover: boolean) => {
    // What the sessions will have seen once this turn is done.
    const seen = Object.fromEntries(Object.entries(seenCounts).filter(([k]) => k !== "api"));
    seen[ctxKey] = transcript.length + 1;
    return invoke<{ reset: boolean }>("ask", {
      ...request,
      takeover,
      record: { ...record, seen },
    });
  };
  try {
    let reply: { reset: boolean };
    try {
      reply = await ask(Object.keys(seenCounts).length === 0);
    } catch (e) {
      if (epoch !== convEpoch) return;
      if (e !== "session-lost") throw e;
      seenCounts = {};
      request.text = buildProviderText(text, ctxKey);
      reply = await ask(true);
    }
    if (epoch === convEpoch && reply.reset) seenCounts = {};
  } catch (e) {
    if (epoch === convEpoch) onError(String(e));
  }
}

// Web only: the conversation in progress, shown to a newly loaded page.
interface ResumeReply {
  conversation: ConversationDetail | null;
  seen: Record<string, number>;
  running: { question: string; images: string[]; model: ModelKey; web: boolean } | null;
}

const RESUME_TIMEOUT_MS = 5000;

// Set while "resume" (or a new conversation waiting for it) is in progress.
let resuming: Promise<void> | null = null;
// Events of a resumed answer that arrive before the reply that shows it.
let heldEvents: (() => void)[] | null = null;

function deliver(apply: () => void) {
  if (heldEvents) heldEvents.push(apply);
  else apply();
}

function showResumed({ conversation, seen, running }: ResumeReply) {
  if (conversation) {
    renderMessages(results, conversation);
    transcript = conversationTurns(conversation);
    conversationId = conversation.id;
    if (IS_WEB && storedVoiceTalk() === String(conversation.id)) setVoiceTalk(true);
  }
  seenCounts = { ...seen };
  // Web search follows the conversation's last question.
  const last = running ?? conversation?.messages[conversation.messages.length - 1];
  if (last) {
    // While a history conversation is viewed, this belongs to the one in progress.
    if (savedWeb) savedWeb.value = last.web;
    else setWebOverride(last.web);
  }
  // The model as well.
  const lastModel = MODEL_ORDER.find((m) => m === last?.model);
  if (modelPick === null && lastModel) {
    modelPick = lastModel;
    updateModelPill();
  }
  if (running) {
    const { question, images, model, web } = running;
    pendingSave = {
      text: question,
      thumbs: images,
      provider: "cli",
      model,
      web,
      imageCount: images.length,
      fileNames: [],
      ctxKey: web ? model + ":web" : model,
      resumed: true,
    };
    appendTurn(buildQuestion(question, images), model, web);
    setAnswering(true);
  }
  follow = true;
  scrollToBottom();
}

async function resumeConversation() {
  const epoch = convEpoch;
  heldEvents = [];
  let timer = 0;
  try {
    const reply = await Promise.race([
      settingsReady.then(() => invoke<ResumeReply | null>("resume")),
      new Promise<null>((resolve) => {
        timer = window.setTimeout(resolve, RESUME_TIMEOUT_MS, null);
      }),
    ]);
    const events = heldEvents;
    heldEvents = null;
    // Ignored when the user has started a new conversation meanwhile.
    if (reply && epoch === convEpoch) {
      showResumed(reply);
      events.forEach((apply) => apply());
    }
  } catch (_) {
    // start empty
  } finally {
    clearTimeout(timer);
    heldEvents = null;
  }
}

function autoGrow() {
  input.style.height = "auto";
  const lh = parseFloat(getComputedStyle(input).lineHeight) || 28;
  const pad = input.offsetHeight - input.clientHeight;
  const maxH = lh * 6 + 32 + pad;
  input.style.height = Math.min(input.scrollHeight + pad, maxH) + "px";
  updateModelPill();
}
input.addEventListener("input", () => {
  if (input.value.length < 2 || input.value[0] !== "/") prefixCode = null;
  autoGrow();
});
input.addEventListener("keydown", (e) => {
  if (e.ctrlKey || e.altKey || e.metaKey) return;
  if (input.value === "/" && input.selectionStart === 1 && input.selectionEnd === 1) {
    prefixCode = e.code;
  }
});

listen<{ media_type: string; data: string }>("popsearch://selection-image", (e) => {
  if (attachments.length >= MAX_ATTACHMENTS) return;
  rawImageToAttachment(e.payload)
    .then((att) => {
      if (att && attachments.length < MAX_ATTACHMENTS) {
        attachments.push(att);
        renderChips();
      }
    })
    .catch(() => {});
});

listen<{
  selection: string | null;
  image?: { media_type: string; data: string } | null;
}>("popsearch://shown", (e) => {
  const sel = e.payload?.selection;
  const img = e.payload?.image;
  if (img) {
    rawImageToAttachment(img)
      .then((att) => {
        if (att && attachments.length < MAX_ATTACHMENTS) {
          attachments.push(att);
          renderChips();
        }
      })
      .catch(() => {});
  }
  const hasSel = typeof sel === "string" && sel.trim() !== "";
  if (historyPanel.isListOpen() && !panel.isOpen() && !hasSel) {
    historyPanel.focusSearch();
  } else {
    input.focus();
  }
  if (typeof sel === "string" && sel.trim() !== "") {
    input.value = sel;
    prefixCode = null;
    input.setSelectionRange(sel.length, sel.length);
    autoGrow();
    input.scrollTop = input.scrollHeight;
  } else {
    input.select();
  }
});

let statusEl: HTMLElement | null = null;

// Muted "searching" line right below the current answer; never part of the answer.
function showStatus(text: string | null) {
  if (text === null || !currentAnswer) {
    statusEl?.remove();
    statusEl = null;
    syncFollow();
    return;
  }
  if (!statusEl) {
    statusEl = document.createElement("div");
    statusEl.className = "answer-status";
  }
  statusEl.textContent = text;
  if (statusEl.previousElementSibling !== currentAnswer) currentAnswer.after(statusEl);
  followScroll();
}

function onChunk(text: string) {
  if (!currentAnswer) return;
  currentRaw += text;
  scheduleRender();
}

// The question as the history keeps it.
function storedQuestion(save: NonNullable<typeof pendingSave>): string {
  return save.text + save.fileNames.map((n) => `\n(첨부: ${n})`).join("");
}

function addToHistory(
  save: NonNullable<typeof pendingSave>,
  answer: string,
  sources: Source[],
  modelId?: string | null,
) {
  return invoke<number>("history_add", {
    conversationId,
    provider: save.provider,
    model: save.model,
    question: storedQuestion(save),
    images: save.thumbs,
    answer,
    sources,
    web: save.web,
    modelId: modelId ?? null,
  });
}

// Web only: keeps the turn whose answer a new conversation cuts off.
function saveInterrupted() {
  const save = pendingSave;
  if (!save) return;
  // Cleared first, so a late "done" cannot save it again.
  pendingSave = null;
  // The server saves CLI turns itself.
  if (save.provider !== "api") return;
  return addToHistory(save, currentRaw + "\n\n(새 대화를 시작해 중단된 답변입니다)", []).catch(
    () => {},
  );
}

// savedId: the server has saved the turn (web CLI) in this conversation.
async function onDone(sources: Source[] = [], modelId?: string | null, savedId?: number) {
  showStatus(null);
  cancelPendingRender();
  endPartReading();
  if (currentAnswer) {
    renderCurrent();
    const actions = addCopyButtons(currentAnswer);
    if (currentVoice && canReadAloud()) addListenButton(actions, currentVoice);
    addPreviews(currentAnswer);
    addSources(currentAnswer, sources);
    followScroll();
  }
  const save = pendingSave;
  pendingSave = null;
  if (save) {
    const meta = currentAnswer?.previousElementSibling;
    if (meta?.classList.contains("answer-meta")) {
      meta.textContent = answerMetaText(save.model, save.web, modelId);
    }
    transcript.push({
      question: save.text,
      answer: currentRaw,
      model: save.model,
      imageCount: save.imageCount,
      fileNames: save.fileNames,
    });
    seenCounts[save.ctxKey] = transcript.length;
    const epoch = convEpoch;
    if (savedId !== undefined) {
      conversationId = savedId;
      if (voiceTalk) setVoiceTalk(true);
    } else {
      try {
        const id = await addToHistory(save, currentRaw, sources, modelId);
        if (epoch === convEpoch) {
          conversationId = id;
          if (voiceTalk) setVoiceTalk(true);
        }
      } catch (_) {
        // history is best-effort; do not block the conversation
      }
    }
  }
  finishAnswer(!save?.resumed);
}

function onError(message: string) {
  showStatus(null);
  cancelPendingRender();
  const save = pendingSave;
  const resumed = save?.resumed;
  pendingSave = null;
  // No chime for a turn that failed, though its reading goes on.
  chimeVoice = null;
  endPartReading();
  if (currentAnswer) {
    currentRaw = "";
    if (settings.provider !== "api" && isAuthError(message)) {
      renderLoginPrompt(currentAnswer, message);
    } else {
      currentAnswer.textContent = message;
    }
    currentAnswer.classList.add("error");
  }
  finishAnswer(!resumed);
}

function isAuthError(msg: string): boolean {
  const m = msg.toLowerCase();
  return [
    "failed to authenticate",
    "auth login",
    "/login",
    "not logged in",
    "oauth token",
    "authentication_error",
    "invalid api key",
  ].some((p) => m.includes(p));
}

function renderLoginPrompt(el: HTMLElement, original: string) {
  el.textContent = "";
  const line = document.createElement("div");
  line.textContent = "Claude Code 로그인이 만료되었거나 필요합니다.";
  const btn = document.createElement("button");
  btn.className = "login-btn";
  btn.textContent = "다시 로그인";
  const info = document.createElement("div");
  info.className = "login-info";
  const linkBox = document.createElement("div");
  const details = document.createElement("details");
  details.className = "login-orig";
  const summary = document.createElement("summary");
  summary.textContent = "원래 오류";
  const pre = document.createElement("div");
  pre.textContent = original;
  details.append(summary, pre);
  el.append(line, btn, info, linkBox, details);

  btn.addEventListener("click", async () => {
    btn.disabled = true;
    info.textContent = "브라우저에서 로그인을 마치세요… (창이 닫혀도 계속 진행됩니다)";
    const unlisten = await listen<{ url: string }>("popsearch://login-url", (e) => {
      const a = document.createElement("a");
      a.className = "login-link";
      a.href = e.payload.url;
      a.textContent = "브라우저가 열리지 않으면 여기를 누르세요";
      linkBox.textContent = "";
      linkBox.append(a);
    });
    try {
      await invoke("cli_login");
      info.textContent = "로그인되었습니다. 다시 질문하세요.";
      btn.remove();
      enableInput(true);
    } catch (err) {
      info.textContent = String(err);
      btn.disabled = false;
    } finally {
      unlisten();
      linkBox.textContent = "";
    }
  });
}

listen<{ text: string }>("popsearch://chunk", (e) => deliver(() => onChunk(e.payload.text)));
listen<{ text: string }>("popsearch://voice", (e) => deliver(() => onVoice(e.payload.text)));
listen<{ text: string }>("popsearch://voice-part", (e) =>
  deliver(() => onVoicePart(e.payload.text)),
);
listen<{ text: string | null }>("popsearch://status", (e) =>
  deliver(() => showStatus(e.payload.text)),
);
listen<{ model?: string | null; conversationId?: number; sessionLost?: boolean }>(
  "popsearch://done",
  (e) =>
    deliver(() => {
      const lostKey = e.payload?.sessionLost ? pendingSave?.ctxKey : undefined;
      onDone([], e.payload?.model, e.payload?.conversationId);
      // After onDone has set it: the next question carries the whole conversation.
      if (lostKey) delete seenCounts[lostKey];
    }),
);
listen<{ message: string }>("popsearch://error", (e) =>
  deliver(() => onError(e.payload.message)),
);

async function onResultsClick(e: MouseEvent) {
  const target = e.target as HTMLElement;
  const link = target.closest("a");
  if (link && link.href) {
    e.preventDefault();
    const sel = window.getSelection();
    if (sel && !sel.isCollapsed && sel.toString() !== "") return;
    openUrl(link.href);
    return;
  }
  const card = target.closest(".preview-card, .source-item") as HTMLElement | null;
  if (card && card.dataset.url) {
    openUrl(card.dataset.url);
    return;
  }
  const btn = target.closest("button") as HTMLButtonElement | null;
  if (!btn) return;
  try {
    if (btn.classList.contains("copy-all")) {
      let answer = btn.parentElement?.previousElementSibling as HTMLElement | null;
      while (answer && !answer.classList.contains("answer")) {
        answer = answer.previousElementSibling as HTMLElement | null;
      }
      if (!answer) return;
      await copyAnswer(IS_WEB ? withoutTableWraps(answer) : answer);
      flashCopied(btn, "전체 복사");
    } else if (btn.dataset.copy === "code") {
      const block = btn.closest(".code-block") as HTMLElement | null;
      if (!block) return;
      await copyCodeBlock(block);
      flashCopied(btn);
    } else if (btn.classList.contains("block-copy")) {
      const block = btn.parentElement as HTMLElement | null;
      if (!block) return;
      await copyBlock(IS_WEB ? withoutTableWraps(block) : block);
      flashCopied(btn);
    }
  } catch (_) {
    // clipboard write failed; leave the button unchanged
  }
}
results.addEventListener("click", onResultsClick);
document.getElementById("history-view-body")!.addEventListener("click", onResultsClick);
initStickyQuestion(results);
initStickyQuestion(document.getElementById("history-view-body")!);

// On the web an unreachable server must not leave the screen half reset.
function newBackendConversation() {
  if (!IS_WEB) return invoke("new_conversation");
  // After "resume", so that the server does not hand this page the old conversation
  // once the new one has been started.
  const pending = resuming;
  const request = Promise.resolve(pending)
    .then(() => invoke("new_conversation"))
    .catch(() => {});
  if (pending) {
    // A send that is waiting for "resume" must wait for this too.
    const next: Promise<void> = request.then(() => {
      if (resuming === next) resuming = null;
    });
    resuming = next;
  }
  return request;
}

async function resetAll() {
  let saving: Promise<unknown> | undefined;
  if (IS_WEB) {
    webBar?.abortListening();
    saving = saveInterrupted();
  }
  setVoiceTalk(false);
  stopReading();
  showStatus(null);
  cancelPendingRender();
  convEpoch++;
  modelPick = null;
  savedWeb = null;
  setWebOverride(null);
  conversationId = null;
  pendingSave = null;
  transcript = [];
  seenCounts = {};
  resetConversation();
  // Saved first: the server would otherwise make it the current conversation again.
  if (saving) await saving;
  await newBackendConversation();
  results.textContent = "";
  currentAnswer = null;
  input.value = "";
  prefixCode = null;
  modelOverride = null;
  autoGrow();
  clearAttachments();
  enableInput(false);
}

async function continueFrom(conv: ConversationDetail) {
  setVoiceTalk(false);
  stopReading();
  cancelPendingRender();
  convEpoch++;
  pendingSave = null;
  transcript = conversationTurns(conv);
  seenCounts = {};
  resetConversation();
  await newBackendConversation();
  results.textContent = "";
  currentAnswer = null;
  renderMessages(results, conv);
  conversationId = conv.id;
  modelOverride = null;
  updateModelPill();
  focusQuery();
}

let pendingWebSend = false;
let pendingWebTimer: number | null = null;
let imeComposing = false;
let pendingHistory = false;
let pendingHistoryTimer: number | null = null;
let historyKeyHandled = false;
let ignoreEnterUntil = 0;

function clearPendingHistory() {
  pendingHistory = false;
  if (pendingHistoryTimer !== null) {
    clearTimeout(pendingHistoryTimer);
    pendingHistoryTimer = null;
  }
}

function clearPendingWebSend() {
  pendingWebSend = false;
  if (pendingWebTimer !== null) {
    clearTimeout(pendingWebTimer);
    pendingWebTimer = null;
  }
}

function submitQuery(toggleWeb: boolean) {
  clearPendingWebSend();
  const parsed = parseModel(input.value, attachments.length > 0);
  const text = parsed.text;
  if (text.trim() === "" && attachments.length === 0) return;
  if (answering) {
    const hint = IS_WEB && coarsePointer() ? "" : " (Esc: 답변 중지)";
    showAttachError("답변이 끝나면 보낼 수 있습니다." + hint);
    return;
  }
  // Before unlockSpeech: stopping would cancel its utterance as well.
  stopReading();
  // Still inside the user's tap: nothing has been awaited.
  if (IS_WEB) unlockSpeech();
  if (IS_WEB) webBar?.abortListening();
  if (IS_WEB && resuming) {
    // The conversation it continues is not on the screen yet.
    resuming.then(() => {
      // A resumed answer in progress: the text stays in the input.
      if (!answering && !input.disabled) submitQuery(toggleWeb);
    });
    return;
  }
  if (historyPanel.isViewing()) {
    const conv = historyPanel.viewing();
    if (!conv) return;
    // Continuing it keeps its web search state: nothing to restore.
    savedWeb = null;
    historyPanel.close(true);
    const keepAttachments = attachments;
    input.disabled = true;
    continueFrom(conv).then(() => {
      attachments = keepAttachments;
      renderChips();
      send(text, parsed.model, toggleWeb);
    });
    return;
  }
  send(text, parsed.model, toggleWeb);
}

input.addEventListener("compositionstart", () => {
  imeComposing = true;
  clearPendingWebSend();
  clearPendingHistory();
});

input.addEventListener("compositionend", () => {
  imeComposing = false;
  if (pendingHistory) {
    clearPendingHistory();
    setTimeout(() => historyPanel.toggle(), 0);
  }
  if (!pendingWebSend) return;
  clearPendingWebSend();
  setTimeout(() => submitQuery(true), 0);
});

input.addEventListener("keydown", (e) => {
  const isEnterKey = e.key === "Enter" || e.code === "Enter" || e.code === "NumpadEnter";
  if (!isEnterKey) return;
  if (ignoreEnterUntil > 0) {
    const stillIgnoring = performance.now() < ignoreEnterUntil;
    ignoreEnterUntil = 0;
    if (stillIgnoring) {
      e.preventDefault();
      return;
    }
  }
  const toggleWeb = e.altKey || (IS_MAC && e.metaKey);
  if (e.isComposing || e.keyCode === 229) {
    if (e.shiftKey || !toggleWeb) return;
    e.preventDefault();
    clearPendingWebSend();
    if (!IS_MAC) {
      // 이 Windows 한글 IME는 Alt+Enter로 조합을 확정하지 않아 compositionend가 오지 않는다.
      // 입력창 포커스를 잠깐 뺐다 돌려 조합을 강제로 확정한다.
      input.blur();
      input.focus();
      if (!imeComposing) {
        // 같은 키 입력의 뒤따르는 Enter keydown이 한 번 더 오므로 중복 전송을 막는다.
        ignoreEnterUntil = performance.now() + 300;
        submitQuery(true);
        return;
      }
    }
    pendingWebSend = true;
    pendingWebTimer = window.setTimeout(() => {
      pendingWebTimer = null;
      if (!pendingWebSend) return;
      pendingWebSend = false;
      if (!imeComposing) submitQuery(true);
    }, 150);
    return;
  }
  if (e.key !== "Enter") return;
  if (e.shiftKey) return;
  // 웹의 터치 기기에서는 키보드 엔터가 줄바꿈이고, 보내기는 화면의 버튼으로 한다.
  if (IS_WEB && !e.ctrlKey && !e.altKey && !e.metaKey && matchMedia("(pointer: coarse)").matches) return;
  e.preventDefault();
  submitQuery(toggleWeb);
});

// --- Voice input (OS dictation). The engine is only touched in startDictationEngine. ---
let micPressedTimer = 0;
let micSuppressTimer = 0;

function startDictationEngine() {
  return invoke("start_dictation");
}

let micDevicePresent = false;

async function updateMicVisibility() {
  try {
    const devices = await navigator.mediaDevices.enumerateDevices();
    micDevicePresent = devices.some((d) => d.kind === "audioinput");
  } catch {
    micDevicePresent = true;
  }
  // On the web the mic shares a slot with the send button (src/web/init.ts).
  if (IS_WEB) webBar?.refresh();
  else micBtn.hidden = !micDevicePresent;
}

if (IS_MAC) micBtn.setAttribute("title", "음성 입력 (마이크 키 또는 Control 두 번)");
updateMicVisibility();
try {
  navigator.mediaDevices.addEventListener("devicechange", updateMicVisibility);
} catch {
  // mediaDevices unavailable: the button stays visible.
}

// The web build has its own mic handling (src/web/init.ts).
if (!IS_WEB) {
  micBtn.addEventListener("mousedown", (e) => e.preventDefault());
  micBtn.addEventListener("click", async () => {
    if (input.disabled) return;
    stopReading();
    input.focus();
    input.setSelectionRange(input.value.length, input.value.length);
    micBtn.classList.add("pressed");
    clearTimeout(micPressedTimer);
    micPressedTimer = window.setTimeout(() => micBtn.classList.remove("pressed"), 600);
    invoke("set_suppress_hide", { value: true });
    try {
      await startDictationEngine();
    } catch {
      // ignore
    } finally {
      clearTimeout(micSuppressTimer);
      micSuppressTimer = window.setTimeout(() => {
        invoke("set_suppress_hide", { value: false });
      }, 2000);
    }
  });
}

let escHidePending = false;

window.addEventListener("blur", () => {
  escHidePending = false;
});

window.addEventListener("keyup", async (e) => {
  if (e.key !== "Escape" || !escHidePending) return;
  escHidePending = false;
  if (capturingHotkey) return;
  e.preventDefault();
  await resetAll();
  invoke("hide_window");
});

window.addEventListener("keydown", async (e) => {
  if (capturingHotkey) return;
  if (
    historyPanel.isListOpen() &&
    !panel.isOpen() &&
    !e.ctrlKey &&
    !e.altKey &&
    !e.metaKey &&
    (e.key.length === 1 || e.key === "Backspace")
  ) {
    const ae = document.activeElement;
    if (!ae || (ae.tagName !== "INPUT" && ae.tagName !== "TEXTAREA")) {
      historyPanel.focusSearch();
    }
  }
  if (
    !historyPanel.isOpen() &&
    !panel.isOpen() &&
    !e.ctrlKey &&
    !e.altKey &&
    !e.metaKey &&
    (e.key.length === 1 || e.key === "Backspace")
  ) {
    const ae = document.activeElement;
    if (!ae || (ae.tagName !== "INPUT" && ae.tagName !== "TEXTAREA")) {
      input.focus();
    }
  }
  if (
    e.altKey &&
    !e.ctrlKey &&
    !e.metaKey &&
    !e.shiftKey &&
    (e.key === "ArrowUp" || e.key === "ArrowDown") &&
    !panel.isOpen() &&
    !historyPanel.isListOpen()
  ) {
    e.preventDefault();
    stepModel(e.key === "ArrowUp" ? 1 : -1);
    return;
  }
  if (e.key === "F5") {
    e.preventDefault();
    if (panel.isOpen()) {
      panel.close();
    } else {
      historyPanel.close(true);
      panel.toggle();
    }
    return;
  }
  if (e.key === "Escape") {
    e.preventDefault();
    if (panel.isOpen()) {
      panel.close();
      return;
    }
    if (historyPanel.isOpen()) {
      historyPanel.close();
      return;
    }
    if (e.repeat) return;
    // During an answer and just after it, a composing Escape does nothing.
    const composing = e.isComposing || e.keyCode === 229;
    // Only the answer stops: the window and the conversation stay.
    if (answering) {
      if (!composing) stopAnswer();
      return;
    }
    // Only the reading stops: the window and the conversation stay.
    if (isReading()) {
      if (!composing) {
        if (readingVoice) setVoiceTalk(false);
        stopReading();
      }
      return;
    }
    if (performance.now() - answerEndedAt < ANSWER_END_GUARD_MS) return;
    // Hide on keyup so the still-held Escape's keyup does not reach the browser behind.
    escHidePending = true;
    return;
  }
  if (
    (e.ctrlKey || (IS_MAC && e.metaKey)) &&
    !e.shiftKey &&
    !e.altKey &&
    (e.key === "h" || e.key === "H" || e.code === "KeyH")
  ) {
    e.preventDefault();
    historyKeyHandled = true;
    if (e.isComposing || e.keyCode === 229 || imeComposing) {
      // Composing: commit the syllable first, then toggle once (compositionend or 150 ms fallback).
      clearPendingHistory();
      pendingHistory = true;
      pendingHistoryTimer = window.setTimeout(() => {
        pendingHistoryTimer = null;
        if (!pendingHistory) return;
        pendingHistory = false;
        if (!imeComposing) historyPanel.toggle();
      }, 150);
      return;
    }
    historyPanel.toggle();
  }
});

// Fallback: some IMEs (e.g. Windows Korean) swallow the keydown while composing, so only the
// keyup reaches us. If no keydown of this H press was handled above, toggle history here once.
window.addEventListener("keyup", (e) => {
  if (e.code !== "KeyH") return;
  const handled = historyKeyHandled;
  historyKeyHandled = false;
  if (handled || capturingHotkey) return;
  if ((e.ctrlKey || (IS_MAC && e.metaKey)) && !e.shiftKey && !e.altKey) {
    historyPanel.toggle();
  }
});

if (IS_WEB) {
  webBar = initWeb({
    settingsReady,
    resume: () => {
      const request: Promise<void> = resumeConversation().then(() => {
        if (resuming === request) resuming = null;
      });
      resuming = request;
      return request;
    },
    newConversation: async () => {
      panel.close(true);
      historyPanel.close(true);
      await resetAll();
    },
    submit: () => submitQuery(false),
    send: (text, model, web) => {
      // A link that asks for web search turns it on for its conversation.
      if (web) setWebOverride(true);
      send(text, model ?? defaultModel(), false);
    },
    webSearch: webSearchOn,
    toggleWebSearch: () => setWebOverride(!webSearchOn()),
    modelName: () => MODEL_NAMES[parseModel(input.value, attachments.length > 0).model],
    cycleModel,
    hasAttachments: () => attachments.length > 0,
    answering: () => answering,
    stopAnswer,
    reading: isReading,
    stopReading,
    voiceTalk: () => voiceTalk,
    hasMicDevice: () => micDevicePresent,
    addFiles,
    autoGrow,
    showError: showAttachError,
    showChat: () => {
      panel.close(true);
      historyPanel.close(true);
    },
    showHistory: () => {
      // open() also closes the settings panel.
      if (historyPanel.isViewing()) historyPanel.showList();
      else historyPanel.open();
    },
    showSettings: () => {
      historyPanel.close(true);
      panel.open();
    },
  });
}
