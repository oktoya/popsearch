# 20261223-1920_stream-scroll-follow

Power: mid

## 요약
답변이 나오는 동안 글자가 붙을 때마다 화면이 맨 아래로 끌려가서, 위로 올려 처음부터 읽을 수가 없다. 사용자가 위로 스크롤하면 따라가기를 멈춰 화면을 그 자리에 두고, 직접 맨 아래까지 내려오면 다시 따라간다. 새 질문을 보내면 항상 따라가기로 시작한다. "맨 아래로" 버튼은 넣지 않는다(사용자 결정). 공통 화면 코드라 Windows·macOS 모두 적용.

## Order 1
Target files: `src/main.ts`, `SPEC.md`

### Background
`scrollToBottom()` (`results.scrollTop = results.scrollHeight`) is called unconditionally from `renderCurrent()` (every streamed chunk), `showStatus()`, `onDone()` and `send()`. `initStickyQuestion` animates `container.scrollTop` upward when the pinned question is clicked.

### Changes
1. `src/main.ts` — add a module-level "follow" state for `results` (initially true):
   - `send()`: set follow = true, then scroll to the bottom (forced, as today).
   - `renderCurrent()`, `showStatus()`, `onDone()`: scroll to the bottom only while follow is true. When follow is false the reading position must not move: in `renderCurrent()` save `results.scrollTop` before replacing `innerHTML` and restore it afterwards if it changed.
   - Turn follow OFF when the user moves up:
     - `wheel` on `results` with `deltaY < 0` (ignore when `ctrlKey`, and when the content is not scrollable), immediately, without waiting for the scroll event;
     - any `scroll` event where `scrollTop` decreased since the last known value and the view is not at the bottom. This covers scrollbar drag, touch, keys, and the pinned-question click animation.
   - Turn follow ON when a `scroll` event moved down (or stayed) and the view is at the bottom (distance `scrollHeight - scrollTop - clientHeight` within a small threshold, about 24px).
   - A downward or programmatic scroll that is not at the bottom must not turn follow off (content can grow between our scroll and its event).
   - macOS rubber-band bounce at the bottom (scrollTop going past the maximum and back) must not turn follow off: treat distance <= 1 as "at bottom".
   - Just before an automatic scroll, also compare the current `scrollTop` with the last known value, so an upward scrollbar drag whose event has not been delivered yet is not overridden.
   - Listeners are passive. Do not change `initStickyQuestion`.
   - The history view container keeps its current behavior.
2. `SPEC.md` — one Korean row or sentence next to the 질문 고정 row: 답변이 나오는 동안 맨 아래를 따라가되, 위로 스크롤하면 멈추고 맨 아래로 내려오면 다시 따라감. 새 질문을 보내면 따라가기로 시작.

### Constraints
- Do not modify, create, or delete any file not listed above.
- Never rewrite or regenerate a whole file; make targeted edits only.
- No new buttons or UI. Do not start a GUI instance. Do not commit.
- Delete any file you created for testing before finishing.

### Done when
- `npm run build` passes.
- Every automatic call site respects the follow state; only `send()` forces it.
- (GUI check by user: long answer streaming → scroll up: view stays put; scroll back to the bottom: following resumes; new question: starts at the bottom.)

## Review 1
- 판정: PASS (아래 직접 수정 반영 후)
- 확인 내용: Order 1 항목을 스냅샷과 대조함. 지시 외 변경 없음, 기존 변경 손실 없음. `send()`만 따라가기를 강제하고 나머지 자동 스크롤은 상태를 따름. `npm run build` 통과(수정 후 재실행). `src/main.ts`의 실제 따라가기 코드를 추출해 가짜 스크롤 컨테이너로 돌린 임시 스크립트(저장소 밖, 실행 후 삭제) 15개 시나리오 모두 통과: 휠 직후 늦게 온 자동 스크롤 이벤트, 이벤트 전달 전 스크롤바 끌기, 맨 아래 복귀, 내용 축소·상태 줄 제거, 맥 바운스, 결과 영역 숨김, Ctrl+휠, 질문 고정 클릭 애니메이션 등. GUI는 실행하지 않음(사용자 확인 필요).
- 직접 수정: `src/main.ts`의 `syncFollow`·`scroll` 리스너. Order 문구("moved down (or stayed)")와 다르게 **실제로 아래로 움직였을 때만** 따라가기를 다시 켬(1단계 결정). `scrollToBottom`이 `lastScrollTop`을 즉시 갱신하므로 늦게 온 자동 스크롤 이벤트는 "그대로"로 보여, 원래 코드에서는 휠 한 칸이 무시될 수 있었음. 또한 켜기 판정을 `syncFollow`로 옮겨, `showStatus`·`onDone`이 스크롤 이벤트보다 먼저 아래 이동을 소비해도 따라가기가 재개되게 함(`scroll` 리스너는 `syncFollow`만 호출).
- 문서: `SPEC.md`에 "답변 따라가기" 행 추가 확인.
- 참고:
  - 화면이 실제로 움직이지 않는 위쪽 휠(펼친 고정 질문 상자 안에서 휠, 가로 트랙패드 스와이프의 미세한 음수 deltaY)도 따라가기를 끔. 다시 켜려면 아래로 스크롤해 맨 아래에 닿아야 함.
  - 답변이 빠르게 늘어나는 중에는 한 번의 아래 스크롤이 24px 안에 못 닿아 한 번 더 내려야 할 수 있음.
