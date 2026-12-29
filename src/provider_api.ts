import Anthropic from "@anthropic-ai/sdk";
import { invoke } from "@tauri-apps/api/core";
import type { Attachment } from "./images";
import { CLIENT_HEADER, CLIENT_ID, IS_WEB } from "./platform";
import { VoiceSplitter, type VoiceSplit } from "./voice_split";

// On the web, requests go through the server's proxy, which holds the real key.
function createClient(apiKey: string): Anthropic {
  if (IS_WEB) {
    return new Anthropic({
      apiKey,
      dangerouslyAllowBrowser: true,
      baseURL: location.origin + "/api/anthropic",
      defaultHeaders: { [CLIENT_HEADER]: CLIENT_ID },
    });
  }
  return new Anthropic({ apiKey, dangerouslyAllowBrowser: true });
}

export interface ApiHandlers {
  onChunk: (text: string) => void;
  onDone: (sources?: Source[], modelId?: string) => void;
  onStatus?: (text: string | null) => void;
  // The spoken version of the answer, at most once per turn.
  onVoice: (text: string) => void;
  // Finished sentences of the spoken version, before onVoice gives the whole of it.
  onVoicePart?: (text: string) => void;
  onError: (message: string) => void;
}

export interface Source {
  url: string;
  title: string;
}

export type ModelKey = "haiku" | "sonnet" | "opus";

// IDs this app was tested with; used when the model list is unavailable or a
// newer model rejects the request.
const KNOWN_GOOD_IDS: Record<ModelKey, string> = {
  haiku: "claude-haiku-5-5",
  sonnet: "claude-sonnet-5-5",
  opus: "claude-opus-5-5",
};

interface ModelVersion {
  family: ModelKey;
  major: number;
  minor: number;
}

// Returns null for other IDs (including date-suffixed ones) and for versions
// below 5.5, which may reject this app's request parameters.
function parseModelId(id: string): ModelVersion | null {
  const m = /^claude-(haiku|sonnet|opus)-(\d+)(?:-(\d{1,2}))?$/.exec(id);
  if (!m) return null;
  const major = Number(m[2]);
  const minor = Number(m[3] ?? 0);
  if (major < 5 || (major === 5 && minor < 5)) return null;
  return { family: m[1] as ModelKey, major, minor };
}

function compareVersions(
  a: { major: number; minor: number },
  b: { major: number; minor: number },
): number {
  return a.major - b.major || a.minor - b.minor;
}

const MODELS_CACHE_KEY = "popsearch.models";
const MODELS_MAX_AGE_MS = 24 * 60 * 60 * 1000;

interface ModelCache {
  ids: string[];
  at: number;
}

function loadModelCache(): ModelCache | null {
  try {
    const c = JSON.parse(localStorage.getItem(MODELS_CACHE_KEY) ?? "null");
    if (!c || !Array.isArray(c.ids) || typeof c.at !== "number") return null;
    return { ids: c.ids.filter((id: unknown) => typeof id === "string"), at: c.at };
  } catch {
    return null;
  }
}

let modelCache = loadModelCache();
let modelsFetched = false;
let modelsRequest: Promise<void> | null = null;
let modelsSequence = 0;

async function fetchModels(): Promise<void> {
  const sequence = ++modelsSequence;
  try {
    const key = await invoke<string | null>("get_api_key");
    if (!key) return;
    modelsFetched = true;
    const client = createClient(key);
    const ids: string[] = [];
    for await (const info of client.models.list(undefined, { timeout: 10000, maxRetries: 0 })) {
      if (parseModelId(info.id)) ids.push(info.id);
    }
    if (sequence !== modelsSequence) return;
    modelCache = { ids, at: Date.now() };
    localStorage.setItem(MODELS_CACHE_KEY, JSON.stringify(modelCache));
  } catch {
    // Keep the previous cache.
  }
}

// Fetches once per app run, again when the cache is older than 24 h, and
// always when forced (the API key was saved).
export function refreshModels(force = false): Promise<void> {
  if (!force) {
    if (modelsRequest) return modelsRequest;
    const fresh = !modelCache || Date.now() - modelCache.at < MODELS_MAX_AGE_MS;
    if (modelsFetched && fresh) return Promise.resolve();
  }
  const request: Promise<void> = fetchModels().finally(() => {
    if (modelsRequest === request) modelsRequest = null;
  });
  modelsRequest = request;
  return request;
}

function cachedModels(): (ModelVersion & { id: string })[] {
  const out: (ModelVersion & { id: string })[] = [];
  for (const id of modelCache?.ids ?? []) {
    const v = parseModelId(id);
    if (v) out.push({ ...v, id });
  }
  return out.sort((a, b) => compareVersions(b, a));
}

export function availableVersions(): string[] {
  return [...new Set(cachedModels().map((m) => `${m.major}.${m.minor}`))];
}

export function resolveModelId(key: ModelKey, setting: string): string {
  const wanted = /^(\d+)\.(\d+)$/.exec(setting);
  const limit = wanted ? { major: Number(wanted[1]), minor: Number(wanted[2]) } : null;
  const found = cachedModels().find(
    (m) => m.family === key && (!limit || compareVersions(m, limit) <= 0),
  );
  return found?.id ?? KNOWN_GOOD_IDS[key];
}

let conversation: Anthropic.Beta.BetaMessageParam[] = [];
let systemPrompt: string | null = null;

let generation = 0;

// The answer in progress, from the call of askApi until it ends.
interface Run {
  controller: AbortController;
  userMessage: Anthropic.Beta.BetaMessageParam;
  handlers: ApiHandlers;
  // Visible text received so far.
  text: string;
  splitter: VoiceSplitter;
  modelId?: string;
  // The whole answer has arrived: a stop is too late.
  completed: boolean;
  stopped: boolean;
}
let currentRun: Run | null = null;

export function resetConversation() {
  conversation = [];
  generation++;
  if (currentRun) {
    currentRun.controller.abort();
    currentRun = null;
  }
}

// The code fence that `text` leaves open, with its indentation (as in provider_cli.rs).
function openFence(text: string): string | null {
  let open: { char: string; length: number; fence: string } | null = null;
  for (const line of text.split("\n")) {
    const rest = line.trimStart();
    const marks = /^(`+|~+)/.exec(rest)?.[0];
    if (!marks) continue;
    if (!open) {
      if (marks.length >= 3) {
        const indent = line.length - rest.length;
        open = { char: marks[0], length: marks.length, fence: line.slice(0, indent) + marks };
      }
    } else if (marks[0] === open.char && marks.length >= open.length && rest.trimEnd() === marks) {
      open = null;
    }
  }
  return open?.fence ?? null;
}

// What is appended to a stopped answer of which `text` has been received.
function stopNote(text: string): string {
  const note = "(중단된 답변입니다)";
  if (text === "") return note;
  const fence = openFence(text);
  if (fence === null) return `\n\n${note}`;
  return `${text.endsWith("\n") ? "" : "\n"}${fence}\n\n${note}`;
}

// Aborts the answer in progress; the turn ends like a finished one.
export function stopApi() {
  const run = currentRun;
  if (!run || run.completed) return;
  currentRun = null;
  run.stopped = true;
  run.controller.abort();
  const note = stopNote(run.text);
  conversation.push(run.userMessage);
  conversation.push({ role: "assistant", content: [{ type: "text", text: run.text + note }] });
  run.handlers.onStatus?.(null);
  run.handlers.onChunk(note);
  run.handlers.onDone([], run.modelId);
}

async function getSystemPrompt(): Promise<string> {
  if (systemPrompt === null) {
    systemPrompt = await invoke<string>("get_system_prompt");
  }
  return systemPrompt;
}

function errorMessage(error: unknown): string {
  if (error instanceof Anthropic.AuthenticationError) {
    return "API 키가 올바르지 않습니다.";
  }
  if (error instanceof Anthropic.RateLimitError) {
    return "요청이 너무 많습니다. 잠시 후 다시 시도하세요.";
  }
  const message = error instanceof Error ? error.message : String(error);
  return `API 오류: ${message}`;
}

// Sources from the final message: web_search_result_location citations on text
// blocks first; otherwise the first results of web_search_tool_result blocks.
function collectSources(blocks: Anthropic.Beta.BetaContentBlock[]): Source[] {
  const MAX = 8;
  const out: Source[] = [];
  const seen = new Set<string>();
  for (const b of blocks) {
    if (b.type !== "text" || !b.citations) continue;
    for (const c of b.citations) {
      if (c.type !== "web_search_result_location" || seen.has(c.url)) continue;
      seen.add(c.url);
      out.push({ url: c.url, title: c.title ?? "" });
    }
  }
  if (out.length === 0) {
    for (const b of blocks) {
      if (b.type !== "web_search_tool_result" || !Array.isArray(b.content)) continue;
      for (const r of b.content.slice(0, 5)) {
        if (seen.has(r.url)) continue;
        seen.add(r.url);
        out.push({ url: r.url, title: r.title });
      }
    }
  }
  return out.slice(0, MAX);
}

export async function askApi(
  text: string,
  images: Attachment[],
  webSearch: boolean,
  model: ModelKey,
  modelVersion: string,
  handlers: ApiHandlers,
) {
  const myGeneration = generation;
  const controller = new AbortController();
  const run: Run = {
    controller,
    // The content is filled in below, before anything is awaited.
    userMessage: { role: "user", content: text },
    handlers,
    text: "",
    splitter: new VoiceSplitter(),
    completed: false,
    stopped: false,
  };
  currentRun = run;
  try {
    let content: string | Anthropic.Beta.BetaContentBlockParam[] = text;
    if (images.length > 0) {
      const blocks: Anthropic.Beta.BetaContentBlockParam[] = [];
      for (const att of images) {
        if (att.kind === "image") {
          blocks.push({
            type: "image",
            source: { type: "base64", media_type: att.mediaType, data: att.data },
          });
        }
      }
      for (const att of images) {
        if (att.kind === "pdf") {
          blocks.push({
            type: "document",
            source: { type: "base64", media_type: "application/pdf", data: att.data },
            title: att.name,
          });
        } else if (att.kind === "text") {
          blocks.push({
            type: "document",
            source: { type: "text", media_type: "text/plain", data: att.text },
            title: att.name,
          });
        }
      }
      if (text.trim() !== "") blocks.push({ type: "text", text });
      content = blocks;
    }
    const userMessage = run.userMessage;
    userMessage.content = content;

    const key = await invoke<string | null>("get_api_key");
    if (run.stopped) return;
    if (!key) {
      handlers.onError("API 키가 없습니다. 설정에서 입력하세요.");
      return;
    }
    const system = await getSystemPrompt();
    if (run.stopped) return;
    // Without any cached list, wait for it; otherwise refresh in the background.
    const refresh = refreshModels();
    if (!modelCache) await refresh;
    if (run.stopped || generation !== myGeneration) return;
    const client = createClient(key);
    const messages = [...conversation, userMessage];
    const effort = model === "haiku" ? "low" : "medium";

    // Every model: beta endpoint with thinking block-binding controls so a changed
    // tools list or model switch drops stale thinking blocks instead of a 400.
    const betas = ["thinking-binding-controls-2026-08-01"];
    if (model !== "haiku") betas.push("server-side-fallback-2026-07-01");
    const params = {
      model: resolveModelId(model, modelVersion),
      max_tokens: 16000,
      thinking: {
        type: "adaptive",
        block_binding: { prefix_mismatch_behavior: "drop_block" },
      },
      output_config: { effort },
      system,
      messages,
      betas,
    } as unknown as Anthropic.Beta.Messages.MessageCreateParams;
    if (model !== "haiku") {
      (params as unknown as Record<string, unknown>).fallbacks = "default";
    }
    if (webSearch) {
      params.tools = [
        {
          type: model === "haiku" ? "web_search_20250305" : "web_search_20260209",
          name: "web_search",
          max_uses: 5,
        },
        {
          type: model === "haiku" ? "web_fetch_20250910" : "web_fetch_20260209",
          name: "web_fetch",
          max_uses: 5,
        },
      ];
    }
    let statusShown = false;
    let textStreamed = false;
    const emit = ({ visible, voice, part }: VoiceSplit) => {
      if (statusShown && (visible !== "" || voice !== null || part !== null)) {
        statusShown = false;
        handlers.onStatus?.(null);
      }
      if (part !== null) handlers.onVoicePart?.(part);
      if (voice !== null) handlers.onVoice(voice);
      if (visible !== "") {
        run.text += visible;
        handlers.onChunk(visible);
      }
    };
    const stream = async (request: typeof params) => {
      const events = client.beta.messages.stream(request, { signal: controller.signal });
      for await (const event of events) {
        if (run.stopped || generation !== myGeneration) return null;
        if (event.type === "message_start") {
          run.modelId = event.message.model;
        } else if (event.type === "message_stop") {
          run.completed = true;
        } else if (
          event.type === "content_block_start" &&
          event.content_block.type === "server_tool_use" &&
          event.content_block.name === "web_search"
        ) {
          statusShown = true;
          handlers.onStatus?.("🔎 웹 검색 중…");
        } else if (
          event.type === "content_block_start" &&
          event.content_block.type === "server_tool_use" &&
          event.content_block.name === "web_fetch"
        ) {
          statusShown = true;
          handlers.onStatus?.("🌐 페이지 읽는 중…");
        } else if (event.type === "content_block_delta" && event.delta.type === "text_delta") {
          textStreamed = true;
          emit(run.splitter.push(event.delta.text));
        }
      }
      return await events.finalMessage();
    };
    const finalMessage = await stream(params).catch((error) => {
      // A newer model may reject the request format: retry once with the tested ID.
      if (
        run.stopped ||
        generation !== myGeneration ||
        !(error instanceof Anthropic.BadRequestError) ||
        textStreamed ||
        params.model === KNOWN_GOOD_IDS[model]
      ) {
        throw error;
      }
      return stream({ ...params, model: KNOWN_GOOD_IDS[model] });
    });
    if (!finalMessage) return;
    if (run.stopped || generation !== myGeneration) return;
    currentRun = null;

    if (finalMessage.stop_reason === "refusal") {
      handlers.onError("요청이 거부되었습니다.");
      return;
    }

    conversation.push(userMessage);
    conversation.push({
      role: "assistant",
      content: finalMessage.content as Anthropic.Beta.BetaContentBlockParam[],
    });
    // What the splitter still holds.
    emit(run.splitter.finish());

    if (finalMessage.stop_reason === "max_tokens") {
      handlers.onChunk("\n\n(응답이 길이 제한으로 잘렸습니다)");
    } else if (finalMessage.stop_reason === "pause_turn") {
      handlers.onChunk("\n\n(검색이 길어져 중단되었습니다)");
    }
    handlers.onDone(
      collectSources(finalMessage.content as unknown as Anthropic.Beta.BetaContentBlock[]),
      finalMessage.model,
    );
  } catch (error) {
    if (run.stopped || generation !== myGeneration) return;
    handlers.onError(errorMessage(error));
  } finally {
    if (currentRun === run) currentRun = null;
  }
}
