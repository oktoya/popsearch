# 20261230-0600 음성 대화 두 번째부터 받아쓰기 안 됨: 방식 비교 시험판
Power: full

## 요약
- 증상(실제 아이폰): 음성 대화에서 다 읽은 뒤 마이크가 저절로 켜지는 것이 한 번은 되고, 그다음부터 받아쓰기가 안 된다.
- 배경: iOS 27 WebKit 326069. 인식이 끝난 뒤 오디오 세션이 꺼지면 캡처 장치가 멈추는데 WebKit은 켜져 있다고 기억해 다음 인식이 무음이 된다. 지금 우회책(`echoCancellation`을 번갈아 마이크 열기)은 누름으로 켤 때만 9/9 확인했다. 예전 시험의 다른 방법 F(소리 장치를 계속 켜 둠)도 9/9였다.
- 시험판: 설정에 `이어 듣기 방식 (시험)`을 두어 세 방식을 비교하고, 마이크를 켤 때마다의 기록을 `음성 점검 기록`에 남겨 복사할 수 있게 한다. 결과가 나오면 한 방식만 남기고 둘 다 없앤다.
  - 방식 1(기본): 음성 대화 동안 소리 장치를 계속 켜 둔다(들리지 않는 소리).
  - 방식 2: 방식 1 + 오디오 세션을 음성 대화 동안 `play-and-record`로 고정.
  - 방식 3: 지금 방식 그대로, 다만 다 읽고 1초 쉬었다가 마이크를 켠다.
- 기록에는 받아쓴 글을 넣지 않는다(글자 수와 시간만).

## Order 1
Web only; desktop unchanged. Temporary code: keep it in one new file where possible so that it can be removed.

### `src/web/voice_trial.ts` (new)
1. `trialMethod(): 1 | 2 | 3` from `localStorage` `popsearch.voice-trial` (default 1; bad values → 1; storage errors → this page's memory).
2. A log: ring of the last 30 lines in memory, `logMic(line: string)` prefixed with the local time `HH:MM:SS`. Never any recognised text.
3. `initVoiceTrial()`: appends to `#settings`, after the reading speed row and before the server update row if that is simple (otherwise at the end): a row `이어 듣기 방식 (시험)` with a select (`1 소리 장치 유지`, `2 유지 + 세션 고정`, `3 1초 쉬고 켜기`) using the same row and select styles as `web-voice-rate` (class `web-reading-row`), then a row `음성 점검 기록` with a button `복사` (same button style as `미리 듣기`) that writes the log to the clipboard and shows `복사됨` for 1.5 s, and under it a small block (class `setting-msg setting-note`, `white-space: pre-wrap`, `overflow-wrap: anywhere`, text selectable) with the lines, newest last, refreshed when a line is added; `기록 없음` when empty. Only shown when `speechSupported()`. Wide enough for 390 px without horizontal scrolling.

### `src/web/audio.ts`
4. `keepAudio(fixed: boolean)` / `letAudioGo()`: idempotent. `keepAudio` does nothing without a context. It takes a `holdAudio()` hold and runs one inaudible source (oscillator 30 Hz through a gain of 0.0001 to the destination), and resumes the context. With `fixed`, `setSessionType` uses `"play-and-record"` instead of whatever it is asked for, from then until `letAudioGo`, which stops the source, releases the hold and sets `"auto"`. A call while already kept restarts an idle limit of 3 minutes, after which it lets go by itself. The kept context must also survive the end chime's own `suspend()` logic (`audioHeld()` already guards it).

### `src/main.ts` and `src/web/init.ts`
5. Methods 1 and 2: `keepAudio(method === 2)` when `setVoiceTalk(true)` runs, at each mic ready (`markReady`) while `actions.voiceTalk()` is on, and when a reading starts in a voice conversation. `letAudioGo()` when `setVoiceTalk(false)` runs, and when the page is hidden or left (`visibilitychange` hidden, `pagehide`) unless something is being read. Method 3 never keeps.
6. Method 3: `listenAgain()` returns true under the same conditions but starts the mic 1000 ms later; when the time comes the conditions are checked again and it silently does not start if they fail or `actions.voiceTalk()` is off. `startListening` and `abortListening` cancel a pending start.
7. Changing the method while kept: let go at once; the new method applies from the next event.

### `src/web/speech.ts`
8. Log one line per session when it is over (or replaced), built from: running number since the page load, `탭` or `자동` (pass it in from `startListening(byTap)` through an optional field of the callbacks or a second parameter), `방식 n`, ms since the last reading ended (or `-`), the asked `echoCancellation`, the opened track's `getSettings()` echoCancellation / sampleRate and `muted`, ms from the start to: the microphone open (`열림`), `audiostart` (`시작`), the first `soundstart`/`speechstart` (`소리`), the first text (`글자`), and the end; the number of characters; how it ended (`end`, `error:<code>`, `abort`, `stop`, `getUserMedia:<name>`); and at the start: `audioContext()?.state` and `navigator.audioSession?.type`. Missing values as `-`. Example: `#3 자동 방식1 읽기후 12 ec true/true 48000 muted=false 열림 310 시작 352 소리 - 글자 - 끝 8400 0자 stop ctx=running ses=auto`.
   Also one line when a reading ends in a voice conversation and the mic is not opened (the reason, e.g. `안 켬: 가려짐`).
   The logging must not change what recognition does: only listeners and reads; every extra read inside try/catch.

### Docs
9. `SPEC.md`: one short temporary item (`시험 중`) in the voice conversation part naming the setting, the three methods and that it is to be removed. `docs/iphone.md`: nothing.

### Constraints
- Never rewrite or regenerate a whole file. Small edits only; match the surrounding style.
- Do not change the `echoCancellation` alternation. No new dependencies. Do not commit. Do not touch the real app data folder.
- Verify: `npm run build`, `npm run build:web`.

## Review 1
PASS (시험판). 코드가 지시와 같다. 가짜 아이폰(UA·마이크·오디오 세션)으로 세 방식 각각 4번 연속 이어지고, 방식 1·2는 그동안 소리 장치를 끄지 않으며, 방식 2는 세션이 `play-and-record`로 고정되고, 방식 3은 1초 뒤 켜며, 새 대화에서 모두 놓는다. 기록에 말한 글이 없다. 390px 화면 확인. 기존 브라우저 시험도 통과(시험의 띠딩 세기에서 들리지 않는 소리를 빼도록 고침. `stub`의 한 항목은 동시 실행 중 한 번 실패했고 혼자 세 번 돌려 모두 통과).
WebKit 326069는 가짜 환경으로 재현되지 않으므로 어느 방식이 되는지는 실제 아이폰 결과로 정한다.
