# 답변 중에도 입력창 열어 두기
Power: full

## 요약

지금은 질문을 보내면 답이 끝날 때까지 입력창이 통째로 잠긴다(데스크톱·웹 공통). 보내기만 막고 쓰는 것은 허용한다.

- 답변 중에도 글쓰기, 붙여넣기, 첨부, 마이크를 쓸 수 있다. 쓴 글과 첨부는 답이 끝난 뒤에도 남는다.
- 답변 중에 Enter를 누르면 보내지 않고 글을 그대로 둔 채 "답변이 끝나면 보낼 수 있습니다."를 잠깐 보여 준다. 자동으로 나중에 보내지 않는다.
- 웹의 보내기 버튼은 답변 중에 흐리게 보인다.
- 아이폰에서는 지금처럼 보내면 키보드가 내려간다(답이 가려지지 않게).
- 답이 끝날 때 다른 곳(기록 검색칸 등)에 있는 포커스나 선택 중인 글자를 빼앗지 않는다.
- 이번 범위가 아닌 것: 답변 중지 버튼, 답변 중 새 질문 보내기, Esc 동작 변경.

## Order 1

Today `input.disabled` doubles as "an answer is in progress". Separate the two. All line numbers are for the current `src/main.ts`.

1. `src/main.ts`: add a module state `let answering = false` with one setter (e.g. `setAnswering(on)`) that also calls `webBar?.refresh()` on the web, so the send button follows it.
   - `send()` (line 896) and `showResumed()` (line 1014): set answering instead of `input.disabled = true`.
   - `send()` must also leave the input enabled (see the history path below). On the web with `matchMedia("(pointer: coarse)").matches`, call `input.blur()` so the on-screen keyboard closes as it does today. Otherwise focus the input if the history path had locked it.
   - `showResumed()` must neither change the focus nor touch text already in the input.
2. End of an answer: every current `enableInput` caller must clear answering and leave the input enabled.
   - In `onDone` / `onError`, focus the input only when all of these hold: the current caller would have focused it (not resumed); the focus is nowhere (`document.activeElement` is null or `document.body`); no panel or history page is open; the document selection is collapsed; and it is not a web page with a coarse pointer. Never move the caret or change the value or attachments.
   - Keep `onDone` clearing answering only at its end, after the `history_add` await, as now: a question sent earlier could miss `conversationId`.
   - The login button path and `resetAll` keep their current behaviour (`resetAll` still clears text and attachments).
3. `submitQuery()`: after the "nothing to send" check and before `abortListening`, if answering: call `showAttachError("답변이 끝나면 보낼 수 있습니다.")` and return. Text, attachments, prefix/model state and a running voice session stay as they are. This must also cover the case where a past conversation is being viewed, and Alt/Cmd+Enter.
   - In the `resuming.then` callback (line 1445), call `submitQuery` only if neither answering nor `input.disabled`, silently as now.
   - Line 1456 (history view, waiting for `continueFrom`): KEEP `input.disabled = true` for this short window, because `send()` clears the input afterwards. `send()` unlocks it.
4. `src/web/init.ts`: add `answering: () => boolean` to `WebActions` and implement it in `main.ts`. The send button is disabled when there is no content or while answering. Leave the other `input.disabled` checks (mic, paste, send click) as they are; they now only cover the short lock.
   - An answer that ends must not abort a voice session or change the text being dictated.
5. Check for anything else that relied on the input being locked during an answer: `addFiles`, the `popsearch://shown` and `popsearch://selection-image` handlers, `src/web/inbox.ts`, `src/web/paste.ts`, the swipe pages, `cycleModel` / `stepModel`, `continueFrom` callers. Fix only what would actually break the answer in progress, and report what you found.
6. Docs:
   - `SPEC.md`: state the rule once in the desktop/common table (row "대화") and fix the web section where it says the send button is disabled only without content. Fix the paste-button sentences about the input being disabled if they are now wrong.
   - `README.md`: one short sentence in the feature list where it fits.
   - `docs/iphone.md` 5-4: the send-button row (dim while an answer is coming; text can be written meanwhile).

Constraints:
- Never rewrite or regenerate a whole file.
- No stop button, no queueing, no change to Esc, no Rust changes.
- Do not touch the real app data folder.
- Verify: `npm run build` and `npm run build:web` pass.
- When done, list the files you changed and the findings of item 5. Do not commit.

## Review 1

PASS (1단계 직접 검수).
- Code: `answering` is separate from `input.disabled`; the lock remains only while a past conversation is being opened. `submitQuery` is the only guarded path and covers the history view and Alt/Cmd+Enter. `resetAll` and errors clear the state.
- `npm run build` and `npm run build:web` pass.
- UI test: web build in headless Edge against a stub server, 12 checks pass. Sending, Enter while answering, draft kept after done and error, focus and selection kept, new conversation, resumed answer, touch emulation (keyboard closes, no focus at the end).
- Not run: the Tauri desktop window, a real iPhone, voice input during an answer, continuing from the history view.
- 참고: calling the popup again with selected text replaces a draft written during an answer (same as when idle).
- 참고: finishing the CLI login while another answer is running re-enables sending. This path existed before.
