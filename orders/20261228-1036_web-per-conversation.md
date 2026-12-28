# 20261228-1036_web-per-conversation

Power: full

## 요약
웹 검색 켬/끔을 대화 단위로 기억한다: 대화의 현재 상태 = 그 대화 마지막 질문의 웹 검색 여부. 새 대화는 설정값으로 시작한다. 히스토리에서 과거 대화를 열거나 다른 탭·기기에서 이어 열면 그 대화 마지막 질문의 상태로 맞춘다(데스크톱·웹 버전 공통).
`Alt+Enter`(맥 `Cmd+Enter`)는 "이번 질문만 웹 검색"에서 **웹 검색 상태를 뒤집어서 보내기**로 바꾼다: 지금 켜져 있으면 끄고, 꺼져 있으면 켜고 보낸다. 대화가 마지막 질문을 따르므로 뒤집힌 상태가 이후 질문에도 유지된다.
데스크톱에는 입력창에 웹 검색 토글이 없으므로, 현재 상태가 켬이면 모델 알약에 🌐를 함께 보여 준다.

## Order 1
Target files: `src/main.ts`, `src/styles.css`, `README.md`, `SPEC.md`, `src/web/*.ts` (only if needed for the toggle/link behavior)

### Changes
1. `src/main.ts` — one per-conversation web state for **both** desktop and web:
   - Reuse the existing `webOverride` / `webSearchOn()` / `setWebOverride()` (currently web-only). `webSearchOn()` = `webOverride ?? settings.web_search` on both platforms.
   - `send(text, model, toggleWeb = false)` (rename the parameter from `forceWeb`, and through `submitQuery`, the keydown handler and the pending/composition web-send paths): `const web = toggleWeb ? !webSearchOn() : webSearchOn();` then `setWebOverride(web)` so the conversation now follows this question. Remove the desktop-only `settings.web_search || forceWeb` expression.
   - Opening a conversation from history: when the history view opens a conversation (the `onViewChange(conv)` callback with a conversation) set `setWebOverride(last.web)` where `last` is the conversation's last message (if any). Make sure this does not get overwritten when the user then continues the conversation (`continueFrom(conv)` path) — verify the order of `resetAll`/`continueFrom`/`send` and set the state after any reset that happens there. Keep the existing resume behavior (`showResumed`), but make it always take the last message's state (drop the `webOverride === null &&` guard) so an opened/resumed conversation always follows its own last question.
   - New conversation (`resetAll`) keeps resetting to `null` (= setting). Changing the setting while a conversation is open keeps the current behavior (resets to the setting).
   - Web links that ask for web search (`send: (text, model, web) => …` in the web bar wiring) must still turn web on for the conversation: replace with sending with web forced on (e.g. `setWebOverride(true)` then `send(text, model, false)`), not a toggle.
   - Desktop indicator: in `updateModelPill()`, when `!IS_WEB && webSearchOn()`, append ` · 🌐` to the pill text and add class `web` (title attribute: `웹 검색 켬 (Alt+Enter로 끄고 보내기)`; macOS: `Cmd+Enter`). When off, title: `Alt+Enter로 웹 검색 켜고 보내기` (macOS `Cmd+Enter`). Call `updateModelPill()` whenever `setWebOverride` changes the value (if it does not already).
   - Web version: the bar's toggle keeps working through `setWebOverride`; hardware-keyboard `Alt/Cmd+Enter` now flips like on desktop (update the web bar code only if it has its own separate path).
2. `src/styles.css` — `#model-pill.web` subtle accent (e.g. the existing accent color border/text); do not change other rules.
3. `README.md` — the `Alt+Enter` row in the shortcut table: `웹 검색 상태를 뒤집어서 보내기(켜져 있으면 끄고, 꺼져 있으면 켜고). 바뀐 상태는 그 대화에 계속 유지됩니다.` Keep the existing IME / macOS notes. Where the README describes web search, add that the on/off state is remembered per conversation (follows the conversation's last question; new conversations start from the setting; reopening a conversation restores its state), and that the model pill shows 🌐 when it is on (desktop).
4. `SPEC.md` — 웹 검색 row: replace `입력창 Alt+Enter는 설정과 무관하게 그 질문만 웹 검색으로 보냄` with the new rule (대화 단위 상태 = 마지막 질문의 웹 검색 여부, 새 대화는 설정값, 히스토리에서 열거나 이어 열면 그 대화 마지막 질문 상태, Alt+Enter/Cmd+Enter = 상태를 뒤집어 보내고 그 상태 유지, 데스크톱은 모델 알약에 🌐 표시). Update the web-version line `하드웨어 키보드의 Alt+Enter/Cmd+Enter는 그 질문만 웹 검색으로 보내며 토글을 바꾸지 않는다` to the new flip-and-keep behavior. Keep the IME details.

### Constraints
- Do not modify, create, or delete any file not listed above.
- Never rewrite or regenerate a whole file; make targeted edits.
- Keep the existing Korean IME handling for Alt+Enter (composition confirm paths) working — only the meaning of the flag changes.
- Do not run the release build.

### Done when
- `npm run build` and `npm run build:web` pass.
- Report the files changed, how the history-open → continue path keeps the restored state, and anything you could not verify.

## Review 1
- 판정: FAIL (Order 2로 수정)
- 확인 내용: webOverride/webSearchOn을 데스크톱·웹 공통으로 사용, send에서 `toggleWeb ? !현재 : 현재`로 정하고 그 값을 대화 상태로 저장, 히스토리에서 열 때(onViewChange) 마지막 질문 상태 적용, 이어 보기는 항상 마지막 질문 상태, 웹 링크는 켬으로 고정 후 보냄, 데스크톱 알약 🌐·안내 문구, IME 경로는 이름만 바뀜. build·build:web 통과(coder 보고).
- 문제: 진행 중 대화 A(끔)에서 히스토리의 B(켬)를 **보기만 하고** 닫으면(Esc·목록으로·삭제) A가 켬 상태로 남아 다음 질문이 의도치 않게 웹 검색으로 나감. 요약의 "대화 상태 = 그 대화 마지막 질문"과 어긋남(coder 발견, 확인함).
- 직접 수정: 없음
- 문서: README·SPEC 반영(웹 버전 토글 설명 한 줄 추가 수정 — 타당)

## Order 2
Target files: `src/main.ts`, `SPEC.md`

### Changes
1. `src/main.ts` — viewing a history conversation must not change the state of the conversation in progress unless the user continues the viewed one:
   - When the history view starts showing a conversation while not already viewing one (first `onViewChange(conv)` with a conversation after a non-viewing state), save the current `webOverride` (`savedWebOverride`, plus a flag that something is saved). Switching between viewed conversations keeps the first saved value.
   - When the view is left **without continuing** (the view closes / goes back to the list / the viewed conversation is deleted / Esc), restore the saved `webOverride` with `setWebOverride(saved)` and clear the saved flag.
   - When the user **continues** the viewed conversation (`submitQuery` → `historyPanel.close(true)` → `continueFrom(conv)` → `send`), do **not** restore: the viewed conversation's state (possibly changed by the web bar toggle while viewing) stays. Note `close(true)` triggers `onViewChange(null)` before `continueFrom` — handle that order, e.g. set a `continuingFromHistory` flag in `submitQuery` before `historyPanel.close(true)` and skip the restore while it is set (clear it after `continueFrom` starts), or move the restore out of `onViewChange(null)` into the non-continue paths. Choose the simplest correct way and explain it in the report.
   - `resetAll` (new conversation) clears the saved value as well.
2. `SPEC.md` — 웹 검색 row: add `히스토리에서 대화를 보기만 하고 닫으면 진행 중 대화의 상태로 되돌림(이어 물을 때만 그 대화 상태를 씀).`

### Constraints
- Do not modify, create, or delete any file not listed above.
- Never rewrite or regenerate a whole file; make targeted edits.

### Done when
- `npm run build` and `npm run build:web` pass.
- Report the files changed and walk through these sequences in the report (by reading the code): A(off) → view B(on) → Esc → send = off; A(off) → view B(on) → continue B with Enter = on; A(off) → view B(on) → continue B with Alt+Enter = off; A(off) → view B(on) → view C(off) → back to list → close = off.

## Review 2 (Order 2)
- 판정: PASS (GUI 확인은 사용자)
- 확인 내용: `savedWeb`(null 설정값과 "저장 없음" 구분)을 첫 보기에서 `??=`로 저장, onViewChange(null)(Esc·목록·삭제·닫기)에서 복원, 이어 묻기는 submitQuery에서 close 전에 저장값을 지워 복원 안 함, resetAll·send에서도 지움, showResumed가 보기 중이면 저장값에 반영. 네 가지 순서(끔/켬/끔/끔) 모두 코드상 의도대로. build·build:web 통과(coder 보고).
- 직접 수정: 없음
- 문서: SPEC.md 웹 검색 행 반영
- 참고: 이어 묻기 처리 중 아주 짧은 순간에 다른 기록을 열면 그 기록의 상태가 쓰일 수 있음(드묾).
