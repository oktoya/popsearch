# 웹 설정의 서버 업데이트 버튼
Power: full

## 요약
- 웹 버전 설정 화면에만 "서버 업데이트" 줄을 넣는다. 현재 버전(앱 버전 + 커밋 짧은 해시 + 빌드 날짜)과 [업데이트] 버튼, 진행 상태를 보여 준다.
- 버튼을 누르면 NAS가 GHCR에서 새 이미지를 받아 팝써치 컨테이너만 새로 띄운다. 새 이미지가 없으면 "최신입니다".
- 구조 (웹 서버는 Docker 권한을 갖지 않는다):
  - `updater` 사이드카 컨테이너(`docker:cli`)만 Docker 소켓을 받는다. 네트워크는 없음(`network_mode: none`; 이미지 받기는 Docker 데몬이 한다).
  - 팝써치 서버와 updater는 공유 볼륨(`/update`)의 파일로만 대화한다: 서버가 `request`를 쓰고, updater가 `status`를 쓴다.
  - 서버는 요청 파일만 쓸 수 있고 인자를 받지 않으므로, 버튼으로 할 수 있는 일은 "정해진 이미지를 pull하고 popsearch만 재생성"뿐이다.
- updater 스크립트는 `compose.yaml` 안에 넣는다(NAS에는 compose.yaml과 .env만 있으므로).
- 이미지에 커밋 해시·빌드 시각을 넣는다(Dockerfile ARG, Actions에서 전달).
- 업데이트 후 서버가 다시 뜨고 커밋이 바뀌면 페이지가 자동 새로고침된다.
- updater가 없는 설치(옛 compose.yaml)에서는 버전만 보이고 NAS에서 `docker compose pull`로 하라는 안내를 보여 준다.
- 처음 한 번은 NAS에서 새 compose.yaml을 내려받아 `docker compose up -d`를 해야 버튼이 생긴다(문서에 안내).

## Order 1 — server, image, compose

1. `Dockerfile`, final stage only:
   - Add `ARG POPSEARCH_REVISION=dev` and `ARG POPSEARCH_BUILT=`, exported as `ENV POPSEARCH_REVISION=$POPSEARCH_REVISION POPSEARCH_BUILT=$POPSEARCH_BUILT`.
   - Put them as late as possible, after the COPY lines and before `USER node`, so earlier layers stay cached.
2. `.github/workflows/docker.yml`, `docker/build-push-action` step: add
   ```
   build-args: |
     POPSEARCH_REVISION=${{ github.sha }}
     POPSEARCH_BUILT=${{ fromJSON(steps.meta.outputs.json).labels['org.opencontainers.image.created'] }}
   ```
3. Server (`server/src/`):
   - New env var `POPSEARCH_UPDATE_DIR`. Unset means the feature is disabled. Read it into the config next to the other `env_value` calls.
   - New module `update.rs`:
     - `status(dir: Option<&Path>) -> UpdateStatus` returns a serde JSON object (camelCase):
       - `enabled: bool` (dir set and exists)
       - `version` (`env!("CARGO_PKG_VERSION")`)
       - `revision` (env `POPSEARCH_REVISION`, default `"dev"`)
       - `built` (env `POPSEARCH_BUILT`, may be empty)
       - `state`, `at` (unix seconds), `message`, parsed from `<dir>/status`
     - Status file format: one line `state<TAB>unix_seconds<TAB>message`. States: `pulling`, `uptodate`, `restarting`, `done`, `error`. A missing or garbled file gives state `idle`.
     - `start(dir) -> Result<(), String>`:
       - If disabled: error "업데이트 도우미(updater)가 없습니다".
       - If `<dir>/request` already exists, or state is `pulling`/`restarting` with `at` less than 10 minutes old: error "이미 업데이트 중입니다".
       - Otherwise write the current unix time to `<dir>/request.tmp` and rename it to `<dir>/request`.
     - Unit tests use a temp dir (never the real data folder): disabled, idle, parse status, start creates request, double start refused, stale busy state allowed.
   - `api.rs` `run()`: add commands `web_update_status` (no args) and `web_update_start` (no args). Wire through the existing App state. Follow the existing command style and error type.
4. `compose.yaml`:
   - Add top-level `name: popsearch`. It equals the current default project name (folder `/volume1/docker/popsearch`), so existing containers and volume `popsearch_popsearch-data` are kept. Add a Korean comment saying so.
   - Service `popsearch`: add env `POPSEARCH_UPDATE_DIR: /update` and volume `popsearch-update:/update`.
   - New service `updater`:
     - `image: docker:27-cli`. Check that this image ships the `docker compose` plugin. If it does not, pick a tag that does, or install it, and note your choice in a comment.
     - `restart: unless-stopped`, `init: true`, `network_mode: none`, `logging: *logging`.
     - volumes:
       - `/var/run/docker.sock:/var/run/docker.sock`
       - `popsearch-update:/update`
       - `./:/project:ro`
     - `working_dir: /project`.
     - `entrypoint: ["/bin/sh", "-c"]` with an inline script in `command` (YAML block scalar). Escape every shell `$` as `$$` for compose. The script:
       - On start, sets `/update` ownership so the `node` user (uid 1000) in popsearch can write it (`chown 1000:1000 /update`), and removes a stale `request`.
       - Loops forever, sleeping 3 s. When `/update/request` exists:
         1. Remove it.
         2. Write status `pulling`.
         3. Record the old image ID of the popsearch service image.
         4. Run `docker compose -p popsearch --project-directory /project -f /project/compose.yaml pull popsearch`. On failure, write status `error` with the last line of output.
         5. Compare the image IDs. If unchanged, write `uptodate`. If changed, write `restarting`, then `... up -d --no-deps popsearch`, then `done` (or `error`).
       - Writes the status atomically: temp file, then `mv`. Format: `state<TAB>$(date +%s)<TAB>message`.
       - Logs each step to stdout.
     - Korean comment: only this container gets the Docker socket; it has no network; the web server only writes a request file.
   - Add volume `popsearch-update:`.
   - The `popsearch` service keeps `image:` + `build: .`.
5. `.env.example`: no change needed unless a new variable is introduced.

Constraints:
- Never rewrite or regenerate a whole file. Edit only what is described.
- `provider_cli.rs`, `history.rs`, `og.rs`, `office.rs` stay tauri-free (do not touch them).
- No secrets in any file.
- Verify: `cargo test --manifest-path server/Cargo.toml` passes. compose.yaml parses as YAML (install a parser in the scratchpad if needed). If docker is available, run `docker compose config`; otherwise say it was skipped.
- When done, list the files you changed.

## Order 2 — web settings UI and docs

1. Web settings (only when `IS_WEB`; desktop unchanged). Find where the web settings view is built (`src/settings.ts`, `index.html`, `src/web/`).
   - Add a row "서버 업데이트" at the bottom of the settings, built with DOM APIs:
     - Version text: `팝써치 <version> · <revision first 7> · <built date YYYY-MM-DD>`. Omit empty parts; show `dev` as is.
     - An [업데이트] button.
     - A status line.
   - Fill it from `invoke("web_update_status")` each time settings open.
     When settings open, show the stored final state (uptodate/done/error) only if its `at` is less than 10 minutes old; otherwise leave the status line empty. If the stored state is pulling/restarting and less than 10 minutes old, show it and start polling, with the button disabled.
   - If `enabled` is false: disable the button and show "NAS에서 compose.yaml을 새로 받아 `docker compose up -d`를 하면 이 버튼을 쓸 수 있습니다".
   - On click:
     - Call `invoke("web_update_start")`. Show errors in the status line.
     - Then poll `web_update_status` every 2 s, for up to 10 minutes. Fetch failures while the server restarts are expected: show "다시 시작하는 중…" and keep polling.
     - Status texts:
       - pulling: "새 버전을 받는 중…"
       - uptodate: "이미 최신입니다"
       - restarting: "다시 시작하는 중…"
       - error: "업데이트 실패: <message>"
     - When a successful status has a `revision` different from the one at click time, show "업데이트됨, 새로고침합니다" and call `location.reload()` after 1 s.
     - Disable the button while it runs. Stop polling when settings close or the state is final (uptodate or error).
   - Style: reuse existing settings row and button classes. Add CSS only if needed.
2. `docs/iphone.md`:
   - Section 6: the primary way is the [업데이트] button in web settings.
   - One-time step for installs from before this change: re-download `compose.yaml` (4-1 command), then `sudo docker compose up -d`.
   - Keep the manual `pull` + `up -d` as the fallback.
   - Add a troubleshooting row: button disabled, or "업데이트 도우미가 없습니다". Fix: re-download compose.yaml, then `up -d`. Check `sudo docker compose logs updater`.
   - In section 4-3 the `logs` command may also include `updater`.
3. `SPEC.md`, web version section: describe the updater sidecar, the request/status file protocol, the `web_update_status` and `web_update_start` commands, the `POPSEARCH_UPDATE_DIR`/`POPSEARCH_REVISION`/`POPSEARCH_BUILT` env vars, and the security reasoning (no socket in the web server, no network in the updater, no arguments).

Constraints:
- Never rewrite or regenerate a whole file.
- Desktop build behavior must not change.
- Avoid HTML entities in strings; use textContent.
- Verify: `npm run build`, `npm run build:web`, and `cargo test --manifest-path server/Cargo.toml` all pass.
- When done, list the files you changed.

## Review 1
PASS.
- Server: `update.rs` matches the protocol. Commands are wired, 81 tests pass, and the server holds no Docker access.
- compose: `$$` is escaped, `{{.Image}}` is safe from interpolation, and `--no-deps` leaves cloudflared alone. `name: popsearch` matches the existing project.
- The updater compares against the running container's image (good choice). The `rm -f` before writing the tmp file is good hardening.
- Note: the CLI and Compose in docker:27-cli negotiate the API version down to the NAS daemon (DSM Container Manager), so they work with an older Docker engine.
- Order 2 amended: on opening settings, show stale final states only when they are recent.

### Order 2 additions (the user decided to keep the updater container and to manage the stack as a Synology Container Manager "project")
4. `compose.yaml` updater script: Container Manager projects may use `docker-compose.yml` instead of `compose.yaml`.
   - In `dc()`, use `/project/compose.yaml` if it exists, otherwise `/project/docker-compose.yml`.
   - Keep `-p popsearch`.
5. `docs/iphone.md`: add a subsection after 4-3, "4-4. Container Manager 프로젝트로 관리 (선택)":
   - Container Manager > 프로젝트 > 생성:
     - project name `popsearch` (must be this name, so the same volume is used)
     - path `/volume1/docker/popsearch`
     - choose to use the existing compose file
   - If the GUI only accepts `docker-compose.yml`, run `cp compose.yaml docker-compose.yml` first. The updater handles either file name. If both files exist, the GUI may prefer one: tell the user to keep them identical. When re-downloading for an update, also copy over `docker-compose.yml`.
   - For an install that was started from SSH: first `sudo docker compose down` (never `-v`), then create the project. History stays in volume `popsearch_popsearch-data`.
   - After that, start, stop and view logs from the project screen. The update button still works.

## Review 2
PASS.
- `src/web/update.ts` is called only from `initWeb`, so the desktop is untouched. DOM is built with textContent.
- The poll handles server downtime and reloads on a revision change. Its stale-state handling and ignoring of the pre-request state are good.
- Accepted deviations: `done` is a final state, and a 10-minute timeout message is shown.
- `dc()` picks `compose.yaml` or `docker-compose.yml`. The docs have 4-4 (Container Manager project), section 6, and a troubleshooting row. SPEC is updated.
- Builds and 81 server tests pass (coder). Real NAS behavior is still to be checked on the device.

## Order 3 — drop `build: .` from compose

요약: Container Manager의 "빌드"가 `build: .` 때문에 NAS에서 (옛) 소스로 Rust 빌드를 했다. compose는 GHCR 이미지만 쓰게 하고, 직접 빌드는 별도 태그(`local`)로 하는 방법을 문서에 남긴다.

1. `compose.yaml`, service `popsearch`:
   - Remove the `build: .` line.
   - Replace the two comment lines above `image:` with Korean comments:
     - The image is built by GitHub Actions; `docker compose pull`, the project's build button, and the settings update button all only download it.
     - To use a locally built image: in a source checkout run `sudo docker build -t ghcr.io/oktoya/popsearch:local .`, set `POPSEARCH_TAG=local` in `.env`, then `sudo docker compose up -d`.
     - While pinned to `local`, the update button fails (there is no `local` on GHCR). Empty `POPSEARCH_TAG` returns to `latest`.
2. `docs/iphone.md`:
   - 4-1: rewrite the paragraph "NAS에서 소스로 직접 빌드하려면 …" and its `git archive` block so that it describes the same local-build path. Copy the source to a separate folder (e.g. `/volume1/docker/popsearch-src`), `docker build -t ghcr.io/oktoya/popsearch:local .` there, and set `POPSEARCH_TAG=local` in the popsearch folder's `.env`. Also say that the popsearch folder itself needs only `compose.yaml`, `.env.example` and `.env`. Old source files copied there before can be deleted.
   - 4-3: the bullet that mentions `sudo docker compose up -d --build`: say the image is only downloaded, and point to 4-1 for building locally.
   - 4-4: add that the project's build button now only downloads images. If the folder holds both `compose.yaml` and `docker-compose.yml`, delete `docker-compose.yml`, because the GUI recognizes `compose.yaml` directly. Adjust the existing text that tells people to copy `compose.yaml` to `docker-compose.yml`: keep it only as a fallback for a GUI that does not recognize `compose.yaml`.
   - Troubleshooting row `Illegal instruction`: the image's Claude Code version comes from the `CLAUDE_CODE_VERSION` default in `Dockerfile`, built by Actions. Fix:
     - Immediate: set `POPSEARCH_TAG` to the previous working `sha-xxxxxxx` (from the GitHub package page), then `sudo docker compose up -d`.
     - Lasting: revert the default in `Dockerfile` to 2.1.358 and push; after the new image is built, empty `POPSEARCH_TAG` and press update.
3. `SPEC.md` line about GHCR: replace "`build: .`는 직접 빌드용으로 남긴다" with: compose has no `build:`; for a local build, tag the image `:local` and set `POPSEARCH_TAG=local`.

Constraints:
- Never rewrite or regenerate a whole file. Edit only these parts.
- compose.yaml must still parse as YAML; the updater script must stay unchanged.
- When done, list the files you changed.

## Review 3
PASS. `build: .` is removed and the updater script is unchanged. Docs cover the `:local` build path, the 4-4 cleanup and the new `Illegal instruction` fix. SPEC is synced.
