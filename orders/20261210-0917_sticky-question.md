# 20261210-0917_sticky-question

Power: full

## 요약
답변을 읽느라 스크롤해도 지금 보고 있는 답변의 내 질문이 대화 영역 맨 위에 붙어 있게 한다(스티키 헤더, VS Code 방식). 다음 질문 구간에 들어서면 다음 질문이 앞 질문을 밀어내고 자리를 차지하고, 위로 올라가면 이전 질문이 다시 나타난다.
위에 붙은 질문은 두 줄로 줄여 말줄임하고, 마우스를 올리면 전체가 펼쳐져 답변 위에 겹쳐 보인다. 누르면 그 질문의 원래 위치로 빠르게(약 200ms) 부드럽게 이동한다. 원래 자리의 질문은 지금처럼 전체를 보인다. 새 대화와 히스토리에서 연 대화 모두 적용.
레이아웃이 흔들리지 않도록 질문 자체를 sticky로 만들지 않고, 스크롤 영역마다 높이 0의 sticky 오버레이 하나를 두어 현재 질문 텍스트를 보여 준다.

## Order 1
Target files: `src/main.ts`, `src/styles.css`, `SPEC.md`

### Changes
1. **Turn wrapper** (`src/main.ts`):
   - In `send()` (where `results.appendChild(q)`, `buildAnswerMeta`, `a` are appended) and in `renderMessages()` (history), wrap each turn in `const turn = document.createElement("div"); turn.className = "turn";` and append question, meta and answer into the turn, then append the turn to the container. Everything later inserted with `answer.after(...)` / `currentAnswer.after(...)` (previews, sources, answer-actions, status line) then lands inside the same turn automatically — verify that the existing sibling-walking code (copy-all looks back via `previousElementSibling` for `.answer`; `addSources` walks `nextElementSibling` for `.answer-actions`; `showStatus`) still works unchanged with this structure. Do not change behavior of any of those.
   - Store a reference from the turn to its question element if convenient (e.g. the question is always `turn.firstElementChild`).

2. **Sticky overlay** (`src/main.ts`, a small self-contained block, e.g. `initStickyQuestion(container: HTMLElement)`), applied to `#results` and `#history-view-body`:
   - The container keeps exactly one overlay element `div.sticky-q` as its **first child**: CSS `position: sticky; top: 0; height: 0; z-index: 5;` containing `div.sticky-q-box` (absolutely positioned at top 0, left 0, right 0). Because containers are cleared with `textContent = ""` (`results` at two places, `viewBody` in `history.ts` `openConversation`), create/re-insert the overlay lazily: an `ensureOverlay()` called from the scroll handler and after turns are appended/rendered. Do not edit `history.ts`; handle `viewBody` from `main.ts` (e.g. call ensure + update inside `renderMessages`, which receives the body, and attach the scroll listener once to `#history-view-body` looked up by id).
   - Must be excluded from copy logic (it is not inside `.answer`, so this holds; verify) and must not be counted by any code that iterates container children.
   - Scroll handler (passive, throttled with `requestAnimationFrame`) + also run after new content is added and on window resize: 
     - `top = container.getBoundingClientRect().top` (account for container padding: the overlay sticks at the container's content top edge — use the overlay's own `getBoundingClientRect().top` as the reference line).
     - Current turn = the last `.turn` whose **question** element's top is above the reference line (`q.getBoundingClientRect().top < refTop - 1`). If none → hide the box (`hidden`/class off).
     - Otherwise show the box with the question's text: use the question label's `textContent` (plain text, no links, no images). If the text is empty (image/file-only question), show `(이미지·파일 첨부)`. Only update DOM text when the current turn changes.
     - **Push-off:** let `next` be the following `.turn`; if `next` exists and `nextTop - refTop < boxHeight`, translate the box up by `boxHeight - (nextTop - refTop)` (`transform: translateY(-Npx)`), else `translateY(0)`. Also hide the box when the current turn's bottom is above the reference line (should not normally happen).
   - **Click** on the box: scroll the container so that the current turn's question sits at the top of the content area (target `scrollTop` = question's offset relative to the container minus the container's top padding, clamped ≥ 0). Animate with `requestAnimationFrame` over **200 ms**, ease-out cubic; cancel a running animation if the user clicks again or wheels/touches (listen to `wheel`/`touchstart` on the container to cancel). Respect `prefers-reduced-motion: reduce` → jump instantly.
   - The click handler must not interfere with the existing `results` click handler (`onResultsClick`): stop propagation from the box click.

3. **Styles** (`src/styles.css`):
   - `.sticky-q` as above; `.sticky-q-box`: looks like `.question` (same left border color, radius, padding, font) but with an **opaque** background (layer `var(--q-bubble-bg)` over `var(--bg)`, e.g. `background: linear-gradient(var(--q-bubble-bg), var(--q-bubble-bg)), var(--bg);`), a subtle shadow so it reads as floating, `cursor: pointer`, `white-space: pre-wrap`, and **2-line clamp** (`display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden;`).
   - On `.sticky-q-box:hover`: remove the clamp (`-webkit-line-clamp: unset; display: block;`) and cap height to `max-height: 60vh; overflow-y: auto;` so long questions expand over the answer without moving layout.
   - Hidden state: `.sticky-q-box[hidden] { display: none; }`.
   - Margin: make the box span the content width of the container (left/right 0 relative to the overlay, which sits inside the container padding).
   - Do not change existing rules except what is strictly needed for `.turn` (it should be a plain block with no extra spacing; keep current spacing between turns identical).

4. **`SPEC.md`** — add a row `질문 고정` (Korean): 대화를 스크롤하면 지금 보고 있는 답변의 질문이 대화 영역 맨 위에 붙어 보인다(다음 질문 구간에 들어서면 밀려나며 교체, 위로 올리면 이전 질문). 붙은 질문은 두 줄로 줄이고(말줄임) 마우스를 올리면 전체를 펼쳐 답변 위에 겹쳐 보인다. 누르면 그 질문 위치로 200ms 동안 부드럽게 이동(동작 줄이기 설정이면 즉시). 원래 자리의 질문은 전체 표시. 새 대화·히스토리 대화 모두. 구현: 턴마다 `.turn`으로 묶고, 스크롤 영역마다 높이 0의 sticky 오버레이 하나가 현재 질문 텍스트를 보여 줌(레이아웃 이동 없음).

### Constraints
- Do not modify, create, or delete any file not listed above.
- Never rewrite or regenerate a whole file; make targeted edits.
- Use `textContent` only for user text (no innerHTML).
- Do not touch the user's real app data folder. Do not run the release build.

### Done when
- `npm run build` passes.
- Report the files changed, how you verified the sibling-walking code paths still work, and anything you could not verify (GUI is checked later).

## Review 1
- 판정: PASS (GUI 확인은 사용자)
- 확인 내용: send()·renderMessages()가 질문·메타·답변을 `.turn`으로 묶음. answer.after로 붙는 미리보기·출처·버튼·상태 줄은 같은 턴 안에 들어가 형제 탐색 코드 그대로 동작. 오버레이는 컨테이너 첫 자식으로 lazily 재삽입(history.ts 수정 없음). 현재 턴 판정·밀어내기·200ms ease-out 이동·휠 취소·reduced-motion·stopPropagation 확인. 이동 목표를 오버레이 기준선에 맞춘 변경은 타당. `npm run build` 통과(coder 보고).
- 직접 수정(사용자 요청, 스타일): 붙은 질문을 두 줄 → **한 줄**로. `-webkit-line-clamp: 2` 대신 `white-space: nowrap; text-overflow: ellipsis`, 호버 시 `pre-wrap`으로 펼침. SPEC.md 문구도 한 줄로 수정.
- 문서: SPEC.md `질문 고정` 행 반영

## 사용자 확인 1 (2026-12-10) / 직접 수정 2 (스타일)
- 띠가 스크롤 영역 위 16px 여백 아래에 붙어 그 사이로 답변이 비침(의도 아님). `.sticky-q { top: -16px }`로 `#results`·`#history-view-body`의 padding-top 16px을 상쇄해 맨 위에 붙임. 띠를 얇게: padding 8px → 4px, 위쪽 모서리 각지게(아래만 둥글게).
