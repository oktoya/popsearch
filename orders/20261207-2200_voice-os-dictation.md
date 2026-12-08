# 20261207-2200_voice-os-dictation

Power: full

## 요약
마이크가 있는 PC에서 음성으로 질문을 입력할 수 있게 한다. 1단계는 OS 받아쓰기를 불러 쓰는 방식(사용자 선택 ①): 입력창의 🎤 버튼을 누르면 입력창에 커서를 두고 Windows는 `Win+H`, macOS는 시스템 받아쓰기를 켠다. 받아쓴 글자는 OS가 입력창에 직접 넣는다.
받아쓰기 패널이 포커스를 가져가 팝써치 창이 숨는 것을 막기 위해, 받아쓰기 중에는 포커스를 잃어도 창을 숨기지 않는다. 마이크가 없으면 버튼을 숨긴다. 나중에 Whisper 내장(②)으로 엔진만 바꿀 수 있게 화면 동작은 독립적으로 둔다.

## Order 1
Target files: `index.html`, `src/main.ts`, `src/styles.css`, `src-tauri/src/lib.rs`, `src-tauri/src/dictation.rs` (new), `SPEC.md`, `README.md`

### Changes
1. `index.html` — in `#bar`, add `<button id="mic-btn" type="button" title="음성 입력 (Win+H)" hidden>🎤</button>` between `#model-pill` and `#history-btn`.

2. `src-tauri/src/dictation.rs` (new) — `#[tauri::command] pub fn start_dictation() -> Result<(), String>`:
   - `#[cfg(windows)]`: send Win+H with enigo (already a dependency; see `selection.rs` for usage). Press `Key::Meta`, click the **virtual key for H** via `enigo.raw(0x48, Direction::Click)` (VK_H — not `Key::Unicode('h')`, so the Korean IME state does not matter), release `Key::Meta`. Always release Meta even if the click fails. Map errors to `Err(String)` with a short message.
   - `#[cfg(target_os = "macos")]`: on the main thread, send the `startDictation:` action through the responder chain: `NSApplication::sharedApplication(mtm).sendAction_to_from(sel!(startDictation:), None, None)` with objc2 / objc2-app-kit (already dependencies; check `objc2-app-kit 0.3.2` for the exact method name and required feature, e.g. `NSApplication`, and add the feature to the existing `objc2-app-kit` features list in `Cargo.toml` if needed — then add `src-tauri/Cargo.toml` to the touched files). Use `app.run_on_main_thread` if a `MainThreadMarker` is needed (take `app: tauri::AppHandle` as a command argument in that case). It only has to compile on Windows (cfg'd out); keep it simple and safe (no unwrap/panic).
   - Other OS: return `Err("unsupported")`.
   - Register `dictation::start_dictation` in `lib.rs` (`mod dictation;` + `invoke_handler`). Do not change anything else in `lib.rs`.

3. `src/main.ts`:
   - Mic availability: on startup and on `navigator.mediaDevices` `devicechange`, call `navigator.mediaDevices.enumerateDevices()`; show `#mic-btn` (`hidden = false`) iff at least one device has `kind === "audioinput"`. If `navigator.mediaDevices` or the call is unavailable/throws, show the button (OS dictation does not depend on it). Do NOT call `getUserMedia` (no permission prompt).
   - On macOS (`IS_MAC`), set the button title to `음성 입력 (받아쓰기)`.
   - Button `mousedown`: `preventDefault()` so the textarea keeps focus.
   - Button `click`: if input is disabled (answer streaming), do nothing. Otherwise focus the query textarea and put the caret at the end, enter **dictation mode**, then `invoke("start_dictation")`. On error, leave dictation mode and show nothing else (no alert).
   - Dictation mode: `invoke("set_suppress_hide", { value: true })` and add class `listening` to `#mic-btn`. Leave dictation mode (`set_suppress_hide` false, remove class) on any of: the query is sent; `Escape` keydown in the window (do not otherwise change the existing Escape handling — leaving dictation mode must happen in addition to it); the main window is hidden via the hotkey (if there is an existing frontend hook for show/hide events use it; otherwise skip this trigger); a 60-second timeout since the last `input` event on the textarea (reset the timer on each `input` event); the button is clicked again while listening (in that case just leave the mode — on Windows also call `start_dictation` again, since Win+H toggles the panel off; on macOS just leave the mode).
   - Keep this logic in a small self-contained block/functions (e.g. `startDictationMode` / `stopDictationMode`) so that the engine can be swapped later.

4. `src/styles.css` — style `#mic-btn` like `#history-btn` / `#settings-btn` (same size and look; add it to the same selector lists where those buttons are styled). Add `#mic-btn.listening` with a visible but calm indicator (e.g. accent-colored background or a soft pulse animation using existing color variables). Do not change other rules.

5. `SPEC.md` — add a row `음성 입력` (Korean): 입력창의 🎤 버튼(마이크 장치가 있을 때만 표시, `enumerateDevices`로 확인·권한 요청 없음)을 누르면 입력창에 커서를 둔 채 OS 받아쓰기를 켠다: Windows `Win+H`(enigo, VK_H), macOS `startDictation:` 액션. 받아쓴 글자는 OS가 입력창에 직접 넣고 자동 전송하지 않음. 받아쓰기 중에는 포커스를 잃어도 창을 숨기지 않음(전송·Esc·버튼 재클릭·마지막 입력 후 60초에 해제). 한국어 지원 여부와 품질은 OS 설정에 따름(Windows 10 일부 에디션은 미지원일 수 있음). 이후 Whisper 내장으로 엔진만 바꿀 수 있게 화면 동작은 분리.

6. `README.md` — in the usage/feature section, add one short Korean bullet: 🎤 버튼으로 음성 입력(Windows `Win+H` / macOS 받아쓰기 사용, 마이크가 있을 때만 표시). Match the surrounding style; do not touch images or other sections.

### Constraints
- Do not modify, create, or delete any file not listed above (plus `src-tauri/Cargo.toml` / `Cargo.lock` only if the macOS feature flag is needed).
- Never rewrite or regenerate a whole file; make targeted edits.
- No new crates.
- Do not touch the user's real app data folder.
- Do not run the release build.

### Done when
- `cargo check --manifest-path src-tauri/Cargo.toml` passes.
- `npm run build` passes.
- Report the files changed and anything you could not verify (GUI behavior is verified later by 1단계/user).

## Review 1
- 판정: PASS (코드 검수 기준. GUI 동작은 사용자 실행 확인 필요)
- 확인 내용: dictation.rs — Windows는 Meta 누름 → VK_H(0x48) raw 클릭 → Meta 해제(클릭 실패해도 해제), macOS는 메인 스레드에서 `startDictation:` sendAction, 그 외 OS는 Err. main.ts — enumerateDevices로 audioinput 있을 때만 버튼 표시(getUserMedia 없음), mousedown preventDefault로 입력창 포커스 유지, 받아쓰기 중 set_suppress_hide(true), 전송·Esc·재클릭·60초 무입력에 해제, 엔진 호출은 startDictationEngine 한 곳. Cargo.toml은 macOS용 objc2-app-kit feature `NSApplication`만 추가. `cargo check`·`npm run build` 통과(coder 보고).
- 직접 수정: 없음
- 문서: SPEC.md 음성 입력 행, README 한 줄 반영
- 참고:
  1. 받아쓰기 중에 단축키로 창을 숨기면 숨김 억제가 최대 60초 남음(프론트엔드에 표시/숨김 훅이 없어 생략). 그 사이 창을 다시 띄우면 다른 곳을 클릭해도 창이 안 숨을 수 있음.
  2. Windows 10 LTSC의 Win+H 한국어 지원 여부, Win+H 패널이 팝써치 입력창에 글자를 넣는지는 실행 확인 필요.
  3. macOS 코드는 맥에서 컴파일·동작 확인 필요.

## 사용자 확인 1 (2026-12-07)
- 🎤 클릭 시 창이 전체화면(최대화)이 됨. 원인: enigo 0.6의 Windows `raw()`는 인자를 **스캔 코드**로 받는다(`MAPVK_VSC_TO_VK_EX`). 0x48은 스캔 코드로 위쪽 화살표 → `Win+↑`(최대화)가 전송됨. 지시서(Order 1)의 오류.
- 아이콘: 컬러 🎤 대신 단색 선 마이크 SVG로 변경(사용자 선택).

## Order 2
Target files: `src-tauri/src/dictation.rs`, `index.html`, `src/styles.css`, `SPEC.md`

### Changes
1. `src-tauri/src/dictation.rs` (Windows block) — replace `enigo.raw(0x48, Direction::Click)` with `enigo.key(Key::Other(0x48), Direction::Click)` (enigo 0.6: `Key::Other` is a Windows **virtual key**; 0x48 = VK_H). Update the comment accordingly ("virtual key VK_H via Key::Other; raw() takes a scan code"). Keep the always-release-Meta logic.
2. `index.html` — replace the `🎤` text inside `#mic-btn` with this inline SVG (keep the button's id, type, title, hidden):
   ```html
   <svg class="mic-icon" viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="9" y="2" width="6" height="13" rx="3"/><path d="M19 10v2a7 7 0 0 1-14 0v-2"/><path d="M12 19v3"/></svg>
   ```
3. `src/styles.css` — make `#mic-btn` center the SVG (inline-flex, align/justify center) at the same box size as the other bar buttons; the icon color follows the normal text color (muted like other bar UI if there is such a variable). `#mic-btn.listening`: icon color = the existing accent color variable (keep or adapt the existing listening style so the line icon is clearly highlighted). `#mic-btn:hover` consistent with the other bar buttons. Do not change other rules.
4. `SPEC.md` — in the 음성 입력 row: `🎤 버튼` → `마이크 버튼(단색 선 아이콘)`, and `Windows Win+H(enigo, VK_H)` → `Windows Win+H(enigo Key::Other(VK_H) — raw()는 스캔 코드라 쓰지 않음)`.

### Constraints
- Do not modify, create, or delete any file not listed above.
- Never rewrite or regenerate a whole file; make targeted edits.
- Do not run the release build.

### Done when
- `cargo check --manifest-path src-tauri/Cargo.toml` passes.
- `npm run build` passes.
- `grep -n "raw(" src-tauri/src/dictation.rs` returns nothing.

## Review 2
- 판정: PASS (GUI 확인은 사용자)
- 확인 내용: dictation.rs가 `enigo.key(Key::Other(0x48))`로 바뀜. enigo 0.6 소스에서 Windows의 `Key::Other`는 VIRTUAL_KEY로 그대로 쓰이는 것 확인. 코드에 raw 호출 없음(grep에 걸린 것은 지시서가 요구한 주석 — 지시서 쪽 모순, 문제 아님). SVG는 currentColor, 받아쓰기 중 강조색 `--q-bubble-edge`. `cargo check`·`npm run build` 통과(coder 보고).
- 직접 수정: 없음
- 문서: SPEC.md 반영

## 사용자 확인 2 (2026-12-07)
- Win+H 열기·닫기는 정상. 그러나 음성 인식 창을 X로 닫아도 팝써치는 그 사실을 알 수 없어 `listening` 표시와 숨김 억제가 남고, 이 상태에서 다시 누르면 Win+H 토글로 창이 다시 열려 표시와 실제가 어긋남.
- 사용자 결정: 지속 상태 표시를 없앤다. 아이콘은 누를 때마다 Win+H만 보내고 열기·닫기는 OS 창에 맡긴다.

## Order 3
Target files: `src/main.ts`, `src/styles.css`, `SPEC.md`

### Changes
1. `src/main.ts` — simplify the voice-input block:
   - Remove the persistent dictation mode: the `dictating` flag, the 60-second idle timer (`DICTATION_IDLE_MS`, `dictationTimer`, `resetDictationTimer`, the textarea `input` listener for it), the `Escape` keydown listener added for it, and the `stopDictationMode()` call in `send()`. Do not touch the pre-existing Escape/hide logic.
   - Click handler (no toggle logic): if `input.disabled` return; focus the textarea and put the caret at the end; call `invoke("set_suppress_hide", { value: true })`; call `startDictationEngine()` (still the single engine entry point); after 2000 ms call `invoke("set_suppress_hide", { value: false })` (always, also on error — use `finally` + `setTimeout`; if another click happens meanwhile, restart that timer instead of stacking timers). This brief suppression only covers the moment the OS panel appears.
   - Brief click feedback: add class `pressed` to `#mic-btn` and remove it after 600 ms (restart on repeated clicks).
   - Keep `mousedown` preventDefault, mic availability detection, and the macOS title as they are.
2. `src/styles.css` — remove the `#mic-btn.listening` rule and its `mic-pulse` keyframes (only if unused elsewhere). Add `#mic-btn.pressed` that briefly shows the icon in the accent color (`var(--q-bubble-edge)`, opacity 1, with a short transition). Do not change other rules.
3. `SPEC.md` — in the 음성 입력 row, replace the sentence about not hiding during dictation (전송·Esc·버튼 재클릭·60초 해제) with: `누를 때마다 Win+H(맥은 받아쓰기)만 보내며 열기·닫기는 OS 창이 맡는다(OS 창이 닫혔는지 앱이 알 수 없어 상태 표시를 두지 않음). 누른 직후 2초만 포커스를 잃어도 창을 숨기지 않고, 아이콘은 잠깐 강조색으로 표시.`

### Constraints
- Do not modify, create, or delete any file not listed above.
- Never rewrite or regenerate a whole file; make targeted edits.
- Do not run the release build.

### Done when
- `npm run build` passes.
- `grep -n "dictating\|DICTATION_IDLE_MS\|listening" src/main.ts src/styles.css` returns nothing.

## Review 3
- 판정: PASS (GUI 확인은 사용자)
- 확인 내용: main.ts 음성 입력 블록에서 지속 모드·60초 타이머·Esc/전송 해제 제거, 클릭마다 포커스 → pressed 600ms → suppress_hide(true) → start_dictation → finally 2초 뒤 suppress_hide(false), 연속 클릭 시 타이머 재시작. CSS listening·mic-pulse 제거, pressed 추가. 기존 Escape 숨김 로직 영향 없음. `npm run build` 통과·grep 결과 없음(coder 보고).
- 직접 수정: 없음
- 문서: SPEC.md 반영
- 참고: 음성 인식 창의 X를 누를 때 그 창이 포커스를 가져가면 팝써치 창이 숨을 수 있음(2초 억제가 끝난 뒤). 실행 확인 필요.

## 1단계 직접 수정 (맥 버튼 설명)
- `src/main.ts`: macOS 마이크 버튼 title을 "음성 입력 (받아쓰기)" → "음성 입력 (🎤 키 또는 Control 두 번)"으로(사용자 결정 A안: 맥은 시스템 받아쓰기 단축키를 그대로 씀, 앱 전용 단축키 없음). `README.md` 음성 입력 항목에 맥 받아쓰기 단축키 안내 추가. 동작 변경 없음.
- 이모지 정정: 실제 버튼은 선 아이콘이라 `🎤` 이모지를 문구에서 뺌 — 맥 버튼 title "음성 입력 (마이크 키 또는 Control 두 번)", README "키보드의 마이크 키". README 음성 입력 항목에는 버튼과 같은 선 아이콘 그림(`docs/images/mic-light.svg`/`mic-dark.svg`, GitHub 밝은·어두운 테마용 `<picture>`)을 넣음(사용자 선택). 릴리스 v1.0.2 설명의 맥 항목 문구도 정정.
