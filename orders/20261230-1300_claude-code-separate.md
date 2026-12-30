# 20261230-1300 Claude Code를 이미지에서 빼고 NAS가 따로 받기
Power: full

## 요약
- 공개 Docker 이미지에는 Claude Code를 넣지 않는다. NAS의 컨테이너가 처음 켜질 때 Anthropic이 npm에 올린 2.1.358을 한 번 받아 데이터 볼륨(`/data/claude-code/`)에 저장하고 계속 쓴다. 팝써치를 업데이트해도 다시 받지 않고, 저절로 새 버전으로 바뀌지 않는다.
- **`compose.yaml`과 `.env`는 바꾸지 않는다.** 사용자는 나중에 웹의 업데이트 버튼만 누르면 된다.
- 받는 동안에도 웹 화면은 바로 열리고 API 방식은 쓸 수 있다. 구독 방식으로 물으면 받는 중이라고 알려 준다.
- 사용자 결정(2026-12-30): 지금은 코드만 고쳐 두고 **웹용은 빌드하지 않는다**(`[skip ci]`로 푸시). 다음에 웹 기능을 바꿔 빌드할 때 함께 적용된다.
- README에 Claude Code가 Anthropic의 소프트웨어라는 안내를 넣고, `docs/iphone.md` 앞부분에 NAS가 지원되는지 확인하는 방법을 넣는다(1단계가 직접).
- 이 PC의 WSL(Ubuntu, Node 22)에서 받기·폴더 옮기기·실행을 미리 시험했다: 164MB를 받고 312MB를 쓰며, `bin/claude`가 상대 경로 링크라 옮겨도 실행된다.

## Order 1
1. New `server/start.sh` (POSIX `sh`, the container's `node:22-bookworm-slim` has dash, npm and coreutils). It installs Claude Code in the background if needed and at once does `exec popsearch-server`, so the page and the health check never wait.
   - Values: version from `CLAUDE_CODE_VERSION`, folder from `CLAUDE_CODE_DIR`. The finished install is `$CLAUDE_CODE_DIR/$CLAUDE_CODE_VERSION/` with `bin/claude` in it.
   - Nothing to do when that `bin/claude` is there. Then only make sure no old state file is left.
   - No `CLAUDE_CODE_OAUTH_TOKEN` (unset or blank): only the API is used, so nothing is downloaded; state `no-token`.
   - Otherwise state `downloading`, then `npm install --global --prefix <tmp> --cache <tmp>/cache --no-audit --no-fund --no-update-notifier @anthropic-ai/claude-code@<version>` with `<tmp>` inside `$CLAUDE_CODE_DIR` (same volume, so the final `mv` is atomic), remove the cache, run `<tmp>/bin/claude --version`, and only then move it to its place and remove the state file. Remove other versions and leftovers of an interrupted install (only entries this script makes: `tmp.*` and version folders `[0-9]*`), old versions only after the new one is in place.
   - `npm` failed (no network): log one line, wait 30 seconds, double up to 10 minutes, try again, for as long as the container runs.
   - `claude --version` failed: this CPU cannot run it. State `cannot-run`, log one line with the exit code, remove the folder, do not try again until the next start.
   - The state is one word in `$CLAUDE_CODE_DIR/state`, written through a temporary file and `mv`. Log lines go to stderr, start with `claude-code:` and contain no token. The token must not reach `npm`: run it without `CLAUDE_CODE_OAUTH_TOKEN`, `POPSEARCH_API_KEY`, `POPSEARCH_AZURE_SPEECH_KEY`, `POPSEARCH_GOOGLE_TTS_KEY` in its environment.
   - A failure anywhere in the installer must never stop the server.
2. `Dockerfile`, final stage: drop the `npm i -g @anthropic-ai/claude-code` step. Keep `ARG CLAUDE_CODE_VERSION=2.1.358` (do not change the number), add `ENV CLAUDE_CODE_VERSION=$CLAUDE_CODE_VERSION CLAUDE_CODE_DIR=/data/claude-code` and put `/data/claude-code/$CLAUDE_CODE_VERSION/bin` in front of `PATH`, so that `docker compose exec popsearch claude …` and the server find it. Copy the script to `/app/start.sh` and use `CMD ["sh", "/app/start.sh"]`. Add a comment that says why it is not in the image: it is Anthropic's software, not ours to redistribute in a public image.
3. `server/src/service.rs` (`RealCli::ask`): when `provider_cli::find_claude_bin()` is `None`, emit `popsearch://error` `{message}` with a message from the state instead of calling the manager, if there is a known state; without a state file keep today's behaviour. Read the state file of `CLAUDE_CODE_DIR` at that moment. Messages, exactly:
   - `downloading`: `Claude Code를 내려받는 중입니다. 처음 한 번만 받으며 몇 분 걸릴 수 있습니다. 잠시 뒤 다시 물어보세요.`
   - `no-token`: `CLI(구독) 방식을 쓰려면 NAS의 .env에 CLAUDE_CODE_OAUTH_TOKEN을 넣고 sudo docker compose up -d를 실행하세요.`
   - `cannot-run`: `이 서버의 CPU에서는 Claude Code가 실행되지 않습니다. 설정에서 API 방식을 고르세요.`
   Put the state-to-message part in a function with a unit test. Check that `src/main.ts` does not take one of these messages for a login error (`isAuthError`); if it does, say so instead of changing it.
4. `scripts/notices.mjs`, section 3: replace the sentence about Claude Code by: `웹 버전이 쓰는 Claude Code는 이미지에 들어 있지 않고, 처음 켤 때 Anthropic이 npm에 올린 것을 내려받습니다.` / `오픈소스가 아니라 Anthropic PBC의 소프트웨어이며 Anthropic의 약관을 따릅니다.` (keep the link line). Run `npm run notices`; the diff of `THIRD-PARTY-NOTICES.txt` must be only this part.

### Constraints
- Do not change `compose.yaml`, `.env.example`, `src-tauri/`, `src/`, `SPEC.md`, `README.md`, `docs/`. `provider_cli.rs` stays as it is.
- Small edits only; never rewrite or regenerate a whole existing file (the notices file through its script is fine). Do not commit. No personal paths in files.
- The updater replaces only the container; nothing may depend on a changed `compose.yaml`.

### Done when
- `cargo test --locked --manifest-path server/Cargo.toml` passes, `npm run notices:check` exits 0, `git diff --stat` shows no other file.
- `server/start.sh` tried on real Linux with WSL (`wsl.exe -d Ubuntu -- bash -s < file`, because `$` in an inline command is lost), in a temporary folder that is removed afterwards, with a stand-in `popsearch-server` on `PATH` and, except for one real download, a stand-in `npm`: fresh install; second start downloads nothing; no token; npm failing first and then working (shorten the wait for the test through a variable or by a stand-in `sleep`); a `claude` that exits 132; a leftover `tmp.*` and an old version folder; server started at once in every case; no key in the environment of `npm`.

## Review 1
- 판정: FAIL (작은 문제 3건)
- 확인 내용: 서버가 설치를 기다리지 않고 바로 시작하고, `compose.yaml`은 그대로이며, 고지 파일은 해당 문장만 바뀌었다.
- 문제 1: `ENV CLAUDE_CODE_VERSION`은 `claude` 자식 프로세스에도 넘어간다. 2.1.358 프로그램 안에 같은 이름이 있어 겹칠 수 있다.
- 문제 2: `claude --version`이 실패하면 이유와 관계없이 "CPU에서 실행되지 않습니다"라고 알리고 다시 받지 않는다. 받다가 일부가 빠진 경우에도 잘못 안내하게 된다.
- 문제 3: 받기에 실패한 이유(인터넷, 저장 공간)가 로그에 남지 않는다. 문서는 로그를 보라고 안내한다.

## Order 2
1. Rename the two environment variables that reach the container to `POPSEARCH_CLAUDE_VERSION` and `POPSEARCH_CLAUDE_DIR` in `Dockerfile`, `server/start.sh` and `server/src/service.rs`. The build argument stays `CLAUDE_CODE_VERSION=2.1.358` (the documents name it).
2. `server/start.sh`, after `claude --version` failed:
   - exit code 129 or more, except 137 and 143 (killed from outside, e.g. out of memory): the CPU cannot run it; as now (`cannot-run`, no retry).
   - any other code: the install is broken; count it as a failed attempt and try again with the same waits, but at most 3 such installs per start, because each one downloads 164 MB. After the third: state `failed`, one log line, no more tries until the next start. Failures of `npm` itself are still retried without a limit.
3. `server/start.sh`: when `npm` fails, add the reason to the log line: the last non-empty line of its output that starts with `npm error` and is not the hint about the log file, cut to 200 characters. Keep the output in a file inside the `tmp.*` folder.
4. `server/src/service.rs`: message for `failed`, exactly: `Claude Code를 설치하지 못했습니다. NAS에서 sudo docker compose logs popsearch를 실행해 claude-code:로 시작하는 줄을 확인하세요.` Add it to the unit test.

### Constraints
- The constraints of Order 1 hold. Do not touch `README.md`, `docs/`, `SPEC.md`.

### Done when
- `cargo test --locked --manifest-path server/Cargo.toml` passes; no `CLAUDE_CODE_VERSION` or `CLAUDE_CODE_DIR` is left except the build argument.
- `server/start.sh`, in its final form, tried again on WSL with the stand-ins, all cases of Order 1 plus: exit 132 and 134 (`cannot-run`, no retry), exit 1 three times (`failed`, 3 downloads), exit 1 once and then working, exit 137 once and then working, `npm` failing with a text (the reason is in the log). Keep the test script at `$TEMP/popsearch-uitest/start_test.sh` outside the repository.

## Review 2
- 판정: FAIL (지시서 탓 1건)
- 확인 내용: 이름 변경, 원인별 처리, 세 번 제한은 의도대로다. 문서(`SPEC.md`, `docs/iphone.md`)에는 `failed`를 이미 반영했다.
- 문제: 지시서가 정한 "마지막 `npm error` 줄"은 실제 네트워크 오류에서 `'proxy' config is set properly…` 같은 도움말이라 이유가 되지 않는다.

## Order 3
1. `server/start.sh`: as the reason of an `npm` failure use the first line that starts with `npm error code ` (for example `npm error code ENOTFOUND`, `ECONNREFUSED`, `ENOSPC`); only when there is none, the line used now. Nothing else changes.

### Constraints
- Only `server/start.sh` (and the test script outside the repository). Do not commit.

### Done when
- The WSL test script passes with a case for each of the two, and the real `npm` with an unreachable registry logs its code (`ECONNREFUSED`).

## Review 3
- 판정: PASS
- 확인 내용: `cargo test`(server) 147개 통과, `npm run notices:check` 통과. `start.sh`를 WSL(Ubuntu, Node 22)에서 대역과 실제 다운로드로 시험해 모두 통과했고, 받지 못한 이유(`ECONNREFUSED` 등)가 로그에 남는다. 실제 서버를 Claude Code 없이 띄워 브라우저로 물으면 네 상태의 안내가 화면에 나오고 로그인 버튼은 나오지 않는다. `compose.yaml`, `.env.example`, `src/`, `src-tauri/`는 바뀌지 않았다.
- 확인하지 않은 것: Docker 이미지 빌드, 컨테이너와 NAS에서의 동작(사용자 요청으로 지금은 빌드하지 않음). 다음 웹 업데이트 때 확인한다.
- 다음 웹 업데이트 때 할 일: ① 빌드된 이미지에 `claude-code`가 없는지 확인 ② 사용자가 업데이트 버튼을 누른 뒤 구독 방식 답변 확인(되돌릴 때는 `.env`의 `POPSEARCH_TAG=sha-5289621`) ③ 확인되면 GHCR의 예전 이미지 버전만 지우도록 안내(`latest`와 패키지 자체는 남긴다).
- 직접 수정: 없음
- 문서: `SPEC.md`, `README.md`, `docs/iphone.md` 반영.
