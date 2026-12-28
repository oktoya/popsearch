// Web only: the "서버 업데이트" row at the bottom of the settings.
import { invoke } from "@tauri-apps/api/core";

interface UpdateStatus {
  enabled: boolean;
  version: string;
  revision: string;
  built: string;
  state: "idle" | "pulling" | "uptodate" | "restarting" | "done" | "error";
  // Unix seconds.
  at: number;
  message: string;
}

const POLL_INTERVAL_MS = 2000;
const POLL_LIMIT_MS = 10 * 60_000;
// A stored state older than this is not shown when the settings open.
const RECENT_SECONDS = 10 * 60;

const NO_UPDATER =
  "NAS에서 compose.yaml을 새로 받아 docker compose up -d를 하면 이 버튼을 쓸 수 있습니다";
const RESTARTING = "다시 시작하는 중…";
const PULLING = "새 버전을 받는 중…";

function stateText(status: UpdateStatus) {
  switch (status.state) {
    case "uptodate":
      return "이미 최신입니다";
    case "restarting":
      return RESTARTING;
    case "done":
      return "업데이트를 마쳤습니다";
    case "error":
      return `업데이트 실패: ${status.message}`;
    default:
      return PULLING;
  }
}

function readStatus() {
  return invoke<UpdateStatus>("web_update_status");
}

export function initUpdate() {
  const panel = document.getElementById("settings")!;

  const row = document.createElement("div");
  row.className = "setting-row";
  const label = document.createElement("div");
  label.className = "setting-label";
  label.textContent = "서버 업데이트";
  const version = document.createElement("span");
  const button = document.createElement("button");
  button.id = "web-update";
  button.type = "button";
  button.textContent = "업데이트";
  button.disabled = true;
  row.append(label, version, button);
  const line = document.createElement("div");
  line.className = "setting-msg setting-note";
  line.hidden = true;
  panel.append(row, line);

  // Changes when the settings open or close; older requests and polls then stop.
  let generation = 0;

  function say(text: string) {
    line.textContent = text;
    line.hidden = text === "";
  }

  function showVersion(status: UpdateStatus) {
    version.textContent = [
      `팝써치 ${status.version}`,
      status.revision.slice(0, 7),
      status.built.slice(0, 10),
    ]
      .filter(Boolean)
      .join(" · ");
  }

  // "revision" is the one running at the start; "previous" is the stored state from before
  // the request, which stays until the updater takes the request.
  async function poll(run: number, revision: string, previous: UpdateStatus | null) {
    const deadline = Date.now() + POLL_LIMIT_MS;
    while (Date.now() < deadline) {
      await new Promise((resolve) => setTimeout(resolve, POLL_INTERVAL_MS));
      if (run !== generation) return;
      let status: UpdateStatus;
      try {
        status = await readStatus();
      } catch {
        if (run !== generation) return;
        say(RESTARTING);
        continue;
      }
      if (run !== generation) return;
      if (status.revision !== revision) {
        say("업데이트됨, 새로고침합니다");
        setTimeout(() => location.reload(), 1000);
        return;
      }
      if (previous && status.state === previous.state && status.at === previous.at) continue;
      say(stateText(status));
      if (status.state === "uptodate" || status.state === "done" || status.state === "error") {
        button.disabled = false;
        return;
      }
    }
    say("업데이트 실패: 응답이 없습니다");
    button.disabled = false;
  }

  async function refresh() {
    const run = ++generation;
    button.disabled = true;
    say("");
    let status: UpdateStatus;
    try {
      status = await readStatus();
    } catch (e) {
      if (run === generation) say(String(e));
      return;
    }
    if (run !== generation) return;
    showVersion(status);
    if (!status.enabled) {
      say(NO_UPDATER);
      return;
    }
    const recent = status.state !== "idle" && Date.now() / 1000 - status.at < RECENT_SECONDS;
    if (recent) say(stateText(status));
    if (recent && (status.state === "pulling" || status.state === "restarting")) {
      poll(run, status.revision, null);
    } else {
      button.disabled = false;
    }
  }

  button.addEventListener("click", async () => {
    const run = generation;
    button.disabled = true;
    say("");
    let before: UpdateStatus;
    try {
      before = await readStatus();
      await invoke("web_update_start");
    } catch (e) {
      if (run !== generation) return;
      say(String(e));
      button.disabled = false;
      return;
    }
    if (run !== generation) return;
    say(PULLING);
    poll(run, before.revision, before);
  });

  let shown = false;
  new MutationObserver(() => {
    if (shown === !panel.hidden) return;
    shown = !panel.hidden;
    if (shown) refresh();
    else generation++;
  }).observe(panel, { attributeFilter: ["hidden"] });
}
