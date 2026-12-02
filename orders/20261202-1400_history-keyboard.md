# 20261202-1400_history-keyboard

Power: full

## 요약
- 히스토리 목록 화면에서 검색칸에 있다가 Tab을 누르면 목록 항목으로 가지 않고 목록 영역 전체가 선택(포커스 테두리)된다. 원인: 항목(`div.history-item`)은 포커스를 받을 수 없고, 스크롤되는 목록 상자(`#history-list`)를 Chromium(WebView2)이 키보드 포커스 대상으로 삼는다. 각 항목의 ✕ 버튼도 Tab 순서에 끼어 있다.
- 키보드로 목록을 다룰 수 있게 한다: 검색칸에서 Tab 또는 ↓ → 첫 항목, 항목에서 ↑/↓(Tab/Shift+Tab도) 이동, Enter로 그 대화 열기, 첫 항목에서 ↑ → 검색칸. 포커스된 항목은 마우스를 올렸을 때처럼 강조.

## Order 1
Target files: `src/history.ts`, `src/styles.css`, `README.md`, `SPEC.md`

### Changes
1. `src/history.ts` `refreshList()`:
   - Each `.history-item` row gets `tabIndex = 0`.
   - The row's delete button gets `tabIndex = -1` (not in Tab order; still clickable).
   - Row `keydown`: `Enter` → `openConversation(it.id)` (preventDefault); `ArrowDown` → focus next row (if any, preventDefault); `ArrowUp` → focus previous row, or the search box if this is the first row (preventDefault).
2. `src/history.ts`: search box `keydown`: `ArrowDown` (no modifiers, not while IME composing: skip if `e.isComposing || e.keyCode === 229`) → focus the first row if one exists (preventDefault). Tab from the search box naturally reaches the first row once rows are focusable — make sure nothing else gets in between (the list container must not be a tab stop: set `#history-list` element `tabIndex = -1` once at init).
3. `src/styles.css`: `.history-item:focus` (or `:focus-visible`) gets the same background as `.history-item:hover`, `outline: none`; also show the delete button when the row is focused (same rule as hover). Make sure `#history-list:focus` shows no outline.
4. Do not change: typing letters while a row is focused still goes to the search box (existing window keydown redirect handles non-INPUT focus — verify it still works), clicking rows, ✕ delete, Esc closing the panel, Ctrl+H toggling.
5. Docs: `README.md` 히스토리 bullet — add a short phrase: "목록에서는 `Tab`/`↓`로 내려가 `Enter`로 엽니다". `SPEC.md` 히스토리 row — same in brief.

### Constraints
- Do not modify, create, or delete any file not listed above.
- Never rewrite or regenerate a whole file; targeted edits only.
- Do not run the app.

### Done when
- `npm run build` passes.
- Code trace: search box → Tab → first row focused (highlighted); ↓/↑ move; Enter opens the conversation (and existing behavior then focuses the main input); ↑ on the first row returns to the search box; ✕ buttons are skipped by Tab.

## Review 1
- 판정: PASS
- 확인 내용: diff 대조 — 행 tabIndex 0, ✕ tabIndex -1, 목록 상자 tabIndex -1, 행 keydown(Enter 열기, ↓/↑ 이동, 첫 행 ↑→검색칸, `e.target !== row` 가드), 검색칸 ↓→첫 행(조합 중·수식키 무시), 포커스 행 강조·✕ 표시, 목록 상자 outline 없음. 다른 Tab 처리 코드 없음 확인. README·SPEC 반영. `npm run build`·release 빌드 성공.
- 직접 수정: 없음
- 참고: GUI 실측은 사용자 확인. 항목에서 스페이스를 누르면 기존 규칙대로 검색칸으로 입력이 옮겨 간다.
