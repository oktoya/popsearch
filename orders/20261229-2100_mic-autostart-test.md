# 페이지를 열자마자 마이크가 켜지는지 시험 (임시 페이지)
Power: full

## 요약

동작 버튼으로 웹을 열자마자 누르지 않고 말할 수 있는지, 아이폰에서 먼저 시험한다. 앱 화면은 바꾸지 않는다.

- 임시 페이지 `/mic-test.html`을 둔다. 열리면 누름 없이 마이크 → 음성 인식 → 띠딩 소리 → 읽어주기를 차례로 해 보고 결과를 한국어로 크게 보여 준다.
- 모두 되면 "열자마자 마이크 켜기" 설정을 만든다. 안 되면 여기서 마무리한다. 어느 쪽이든 시험 페이지는 지운다.
- 페이지는 아무것도 서버로 보내거나 저장하지 않는다(마이크 설정값 하나만 앱과 같은 localStorage 키를 쓴다).

## Order 1

New file `web-public/mic-test.html` only: one self-contained Korean page (inline CSS and script, no build imports, `lang="ko"`, mobile viewport, title `마이크 자동 시작 시험`, light and dark via `color-scheme`). Plain vanilla JS.

Behaviour, with no tap at any point (start when the page is visible: at once, or on the first `visibilitychange` to visible):

1. Show a list of result lines, each `⏳`, `✅` or `❌`, a label and the detail (error name/message, elapsed ms since start):
   - `누르지 않고 열림` — `navigator.userActivation?.hasBeenActive` at the start (✅ when false or undefined; when true the detail says that the test does not count).
   - `마이크 열기` — `getUserMedia({audio:{echoCancellation, sampleRate:44100}})`. `echoCancellation` alternates exactly as in `nextEchoCancellation()` of `src/web/speech.ts` with the same key `popsearch.mic-echo-cancellation`. ❌ after 15 s without an answer (`권한 창이 떠 있거나 응답 없음`), but a later answer still continues the test.
   - `음성 인식 시작` — `SpeechRecognition ?? webkitSpeechRecognition`, `continuous`, `interimResults`, `ko-KR`; started while the mic tracks are live; ✅ on `audiostart`, then stop the tracks. If opening the mic failed, still try the recognition alone.
   - `띠딩 소리` — at `audiostart`: `AudioContext` created and resumed there, ✅ if `state === "running"` within 300 ms, then the two notes as in `src/web/chime.ts`.
   - `말 받아쓰기` — ✅ on the first text; the live transcript is shown in large type under the list, with the prompt `지금 아무 말이나 하세요` from `audiostart` on. ❌ after 10 s without text.
   - `읽어주기` — 2 s after the last change of the text: stop the recognition, wait for its end (at most 1.5 s, then abort), then speak `읽어주기 시험입니다. 잘 들리나요?` in `ko-KR` with `speechSynthesis`; ✅ on `start`, ❌ on `error` or nothing within 5 s.
2. At the end show a summary line: `모두 됐습니다` or `안 된 것: <labels>`, plus `소리가 실제로 들렸는지도 알려 주세요`.
3. Every step catches its errors and the later steps still run where they can. On `pagehide`: stop the tracks, abort the recognition, cancel the speech.
4. Put text in the page with `textContent` only.

Constraints:
- No other file changes. No network requests from the page.
- Verify `npm run build:web` succeeds and `dist-web/mic-test.html` exists. Do not commit.

## Review 1 — PASS

- 코드 검토: 누름 없이 차례로 진행하고, 한 단계가 실패해도 다음 단계로 간다. 네트워크 요청 없음, 글은 `textContent`로만 넣는다. 웹 빌드 성공.
- 실제 브라우저에서는 돌려 보지 않았다(아이폰에서 하는 것이 이 시험의 목적). 결과를 받은 뒤 이 페이지를 지운다.

## 결과 — 마무리 (만들지 않음)

- 아이폰, 단축어로 열기, 누름 없음: 마이크·음성 인식·띠딩 소리·받아쓰기는 됨. 읽어주기(`speechSynthesis`)는 안 됨.
- 사용자 결정: 열자마자 마이크 켜기는 만들지 않는다. 시험 페이지를 지우고 앱을 5756184 상태로 되돌렸다.
