# 20261230-1200 라이선스와 오픈소스 고지
Power: full

## 요약
- 팝써치를 무료로 계속 공개하기로 했다. 사용 조건(`LICENSE`)과 오픈소스 고지(`THIRD-PARTY-NOTICES.txt`)를 만들고 README에 라이선스 항목을 넣는다.
- 1단계가 문서로 직접 만들었고, 사용자가 2026-12-30에 초안을 승인했다.
- 고지는 Windows 앱, macOS 앱, 웹 서버에 들어가는 Rust 라이브러리와 화면 코드의 npm 라이브러리 367개를 담는다. 라이선스 파일이 없는 라이브러리는 각 원본 저장소의 파일로 채웠다. GPL만 쓰는 것은 없다.
- 사용자 결정(2026-12-30): 공개 Docker 이미지에 들어 있는 Claude Code는 빼지 않고 2.1.358 그대로 둔다.
- 다음 작업(Order 1): 고지를 다시 만드는 스크립트를 저장소에 넣고, 설정 맨 아래에서 사용 조건과 오픈소스 고지를 볼 수 있게 한다. 화면 코드에 들어가므로 설치본, 포터블, macOS 앱, 웹 버전에 모두 따라간다. Docker 이미지에는 파일로도 넣는다.

## Order 1

### Part A: the generator
1. Add `scripts/notices.mjs` (plain Node, no new dependency). It writes `THIRD-PARTY-NOTICES.txt` at the repo root. Start from the working draft `<초안 폴더>/notices2.mjs` (it made the committed file) and turn it into clean, readable code: short functions, English comments that say why, no command line paths. Keep its rules:
   - Packages: `cargo metadata` for `src-tauri` (Windows, macOS) and `server` (Linux), following normal dependencies only and stopping at proc macros; npm packages of `package-lock.json` that are not `dev`/`optional`.
   - A free choice that includes MIT is taken as MIT; `AND` keeps every file; `.spdx` files are ignored; identical texts are grouped.
   - Extras: WebView2Loader, NSIS, the Rust standard library (from `COPYRIGHT-library.html` of `rustc --print sysroot`).
2. Texts that no package ships go to `scripts/notices/` as files, copied byte for byte from `<초안 폴더>/up/` (`webview2-rs.txt`, `objc2-mit.txt`, `alloc.txt`, `swh.txt`, `rust-mit.txt`, `nsis.txt`; not `objc2.md`) and `<초안 폴더>/wv2/` (`LICENSE.txt`, `NOTICE.txt`, as `webview2-sdk-license.txt`, `webview2-sdk-notice.txt`).
3. The WebView2Loader version is a constant next to the `webview2-com-sys` version it was read from (0.39.1). If the resolved `webview2-com-sys` differs, stop with a message that says to check the version of its `x64/WebView2Loader.dll` and update both.
4. Stop with a clear message, writing nothing, if a package has no license field, has no text of its own and no stored one, or offers only GPL/LGPL/AGPL (an `OR` with something else is fine).
5. `node scripts/notices.mjs --check` writes nothing: it compares the package list (section 1) with the committed file, prints the added and removed lines and exits 1 if they differ. Only the list, because the Rust toolchain part differs between PCs.
6. `package.json` scripts: `"notices": "node scripts/notices.mjs"`, `"notices:check": "node scripts/notices.mjs --check"`.

### Part B: showing it
1. `index.html`: as the last thing in `#settings`, a `.setting-row` with the label `라이선스` and two buttons, `사용 조건` and `오픈소스 고지`, then a hidden `<pre>` under it.
2. New `src/licenses.ts` with `initLicenses()`, called once from `main.ts` for both builds. A button shows its text in the `<pre>`; the same button again hides it; the other one switches. Mark the open one with `aria-expanded`. Leaving the settings hides it (observe `hidden` as `src/web/update.ts` does). The texts come from `import("../LICENSE?raw")` and `import("../THIRD-PARTY-NOTICES.txt?raw")`, loaded on the first press only, so that the start of the app stays as fast as now. Set them with `textContent`. If loading fails, show `불러오지 못했습니다` there; the next press tries again. If another button is pressed or the settings close while loading, the late text must not appear.
3. `src/styles.css`: the buttons look like `#hotkey-change` (join that rule). The `<pre>` wraps long lines (no sideways scrolling, so the page swipe on the phone still works), scrolls by itself with a height of about half the window, starts at the top each time, and has `overscroll-behavior: contain`. The web build appends its own rows after it; they must stay reachable, which is why the box scrolls by itself.
4. `Dockerfile`: copy `LICENSE` and `THIRD-PARTY-NOTICES.txt` into the web build stage, and into `/usr/share/doc/popsearch/` of the final image. Put the final copy after the Claude Code install so that layer stays cached. Do not change `CLAUDE_CODE_VERSION`.
5. `.github/workflows/docker.yml`: add both files to `paths`.

### Constraints
- Never rewrite or regenerate a whole existing file; small edits only. No other changes. Do not commit. Do not touch `SPEC.md`, `README.md`, `CLAUDE.md`, `LICENSE` (stage 1 does the documents).
- No personal paths, names or keys in the script or in its output.
- Do not start the desktop app and do not touch the real app data folder.

### Done when
- `npm run notices` leaves `THIRD-PARTY-NOTICES.txt` unchanged (`git diff --stat` shows nothing for it). If a difference remains, list it and say why.
- `npm run notices:check` exits 0, and exits 1 with the line named when a package line is removed from a temporary copy or after a temporary edit that you undo.
- `npm run build` and `npm run build:web` pass; the notices are in a chunk of their own, not in the main bundle, in both `dist` and `dist-web`.

## Review 1
- 판정: 계획 변경 (구현은 지시와 맞음)
- 확인 내용: 생성 스크립트는 커밋된 고지와 같은 파일을 만들고, `npm run notices:check` 통과. 설정의 버튼은 웹과 데스크톱 화면을 브라우저로 시험해 모두 통과했다.
- 사용자 결정(2026-12-30): **설정에 라이선스 버튼을 넣지 않는다. 고지는 파일로만 넣는다.** Part A(스크립트)와 Docker 이미지 안의 파일은 그대로 쓴다.
- 직접 수정: 글씨 스타일을 고쳤으나 버튼과 함께 되돌린다.

## Order 2
1. Take the screen part out again: `index.html`, `src/main.ts` and `src/styles.css` go back to exactly what `HEAD` has (`git diff HEAD` empty for the three; everything in them now is from Order 1), and `src/licenses.ts` is deleted.
2. `Dockerfile`: remove only the `COPY LICENSE THIRD-PARTY-NOTICES.txt ./` line of the web build stage, which was for the screen. Keep the copy into `/usr/share/doc/popsearch/`. `.github/workflows/docker.yml` stays as it is now.
3. `src-tauri/tauri.conf.json`: add `bundle.resources` in its map form so that the installed folder on Windows, next to the program, and `Contents/Resources` of the macOS app get the two files: `../LICENSE` as `LICENSE.txt`, `../THIRD-PARTY-NOTICES.txt` as `THIRD-PARTY-NOTICES.txt`.

### Constraints
- Small edits only. No other changes. Do not commit. Keep `scripts/`, the two `package.json` scripts, `SPEC.md` and this file as they are.
- Do not start the app, do not build the installer (stage 1 does that), do not stop running programs.

### Done when
- `git status --short` shows no change of `index.html`, `src/main.ts`, `src/styles.css` and no `src/licenses.ts`.
- `npm run build`, `npm run build:web` and `cargo check --manifest-path src-tauri/Cargo.toml` pass; `npm run notices:check` exits 0; no notices chunk is left in `dist` or `dist-web`.

## Review 2
- 판정: PASS
- 확인 내용: 화면 코드(`index.html`, `src/`)는 마지막 커밋과 같고 빌드 결과에도 라이선스 버튼이나 문구가 없다. `npm run build`, `npm run build:web`, `cargo check` 통과(coder). 설치 파일을 실제로 만들어 설치 스크립트가 `LICENSE.txt`와 `THIRD-PARTY-NOTICES.txt`를 설치 폴더에 넣고 제거할 때 지우는 것을 확인했다. `npm run notices:check` 통과.
- 확인하지 않은 것: 설치 파일을 실행해 설치해 보지는 않았다. macOS 앱의 `Contents/Resources`와 Docker 이미지 안의 파일은 다음에 빌드할 때 확인한다.
- 직접 수정: `.github/workflows/docker.yml`을 원래대로 되돌렸다. 사용자 결정(2026-12-30): 고지 때문에 웹용을 다시 빌드하지 않는다. 이번 푸시는 `[skip ci]`로 올리고, `Dockerfile`의 변경은 웹에 다른 변경이 있어 빌드할 때 함께 적용된다.
- 문서: `SPEC.md`, `CLAUDE.md` 반영.
