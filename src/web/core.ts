// Web replacement for "@tauri-apps/api/core".
import { CLIENT_HEADER, CLIENT_ID } from "../platform";
import { setAskWaiting } from "./event";

const OFFLINE = "서버에 연결할 수 없습니다. 페이지를 새로고침해 다시 로그인하세요.";

function downloadText(name: string, content: string) {
  const url = URL.createObjectURL(new Blob([content], { type: "text/markdown;charset=utf-8" }));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}

async function request(cmd: string, args: Record<string, unknown>): Promise<unknown> {
  let response: Response;
  let body: unknown;
  try {
    response = await fetch(`/api/invoke/${cmd}`, {
      method: "POST",
      headers: { "Content-Type": "application/json", [CLIENT_HEADER]: CLIENT_ID },
      body: JSON.stringify(args),
      redirect: "manual",
    });
    body = await response.json();
  } catch {
    throw OFFLINE;
  }
  if (response.ok) return body;
  const error = (body as { error?: unknown } | null)?.error;
  throw typeof error === "string" ? error : OFFLINE;
}

export async function invoke<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  switch (cmd) {
    case "set_suppress_hide":
    case "hide_window":
    case "start_dictation":
      return undefined as T;
    case "get_hotkey_error":
      return null as T;
    case "is_release":
      return false as T;
    case "set_hotkey":
      throw "웹에서는 단축키를 지정할 수 없습니다.";
    case "set_api_key":
      throw "API 키는 서버에서 설정하세요.";
    case "cli_login":
      throw "서버에서 Claude 로그인 토큰을 다시 설정하세요.";
    case "save_text_file":
      downloadText(String(args.path), String(args.content));
      return undefined as T;
  }
  // "resume" may hand over an answer in progress.
  const waits = cmd === "ask" || cmd === "resume";
  if (waits) setAskWaiting(true);
  if (cmd === "new_conversation") setAskWaiting(false);
  try {
    const result = await request(cmd, args);
    if (cmd === "resume" && !(result as { running?: unknown } | null)?.running) {
      setAskWaiting(false);
    }
    return result as T;
  } catch (error) {
    if (waits) setAskWaiting(false);
    throw error;
  }
}
