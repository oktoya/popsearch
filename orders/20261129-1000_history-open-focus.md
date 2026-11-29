# 20261129-1000_history-open-focus

Power: full

## 요약
- 히스토리 목록에서 대화 하나를 골라 열면(이어서 질문하려는 상태), 키보드 커서가 히스토리 검색칸에 남아 있다. 이때 메인 질문 입력창으로 커서를 옮겨 바로 이어서 입력할 수 있게 한다.
- 원인: `history.ts`의 `openConversation()`은 포커스를 건드리지 않고, `main.ts`의 `onViewChange(conv)`도 placeholder만 바꾼다. 기존 `focusQuery()`는 히스토리가 열려 있으면 아무것도 안 하므로 그대로 쓸 수 없다.

## Order 1
Target files: `src/main.ts`

### Changes
1. In `initHistoryPanel({... onViewChange: (conv) => { ... } })` (~line 332): when `conv` is non-null, after setting the placeholder, move focus to the main question input: `input.focus()` and put the caret at the end (`input.setSelectionRange(n, n)` with `n = input.value.length`). Do not call `focusQuery()` (it returns early while the history view is open).
2. When `conv` is null (back to list), keep the current behavior (the list's search box gets focus in `showList()`).

### Constraints
- Do not modify, create, or delete any file not listed above.
- Never rewrite or regenerate a whole file; targeted edits only.
- Do not change other focus behavior (history list open → history search box; closing history/settings → `focusQuery()`).
- Do not run the app.

### Done when
- `npm run build` passes.
- Code trace: click a history row → conversation view shown and the main input has focus with caret at end; typing goes straight into the input; Enter continues that conversation as before.

## Review 1
- 판정: PASS
- 확인 내용: diff 대조 — `onViewChange(conv)`에서 conv가 있을 때 placeholder 설정 뒤 `input.focus()` + 커서 끝. null(목록 복귀)은 기존대로 검색칸 포커스. 다른 포커스 경로 변경 없음. `npm run build`·release 빌드 성공.
- 직접 수정: 없음
- 참고: 답변 생성 중(입력창 disabled)에 기록을 열면 포커스가 가지 않는다(입력 가능해질 때 기존 enableInput이 처리). GUI 실측은 사용자 확인.
