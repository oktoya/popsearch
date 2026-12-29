# 말로 물을 때 자동 보내기와 띠딩 소리 (웹)
Power: full

## 요약

웹의 마이크로 물을 때 화면을 덜 누르게 한다. 데스크톱은 바뀌지 않는다.

- 마이크로 말한 질문이 "말로 읽어줘", "소리로 들려줘"처럼 읽어 달라는 말로 끝나고 1.5초 동안 새 글자가 없으면 저절로 보낸다. 말을 이어 가거나 입력창을 고치면 보내지 않는다. 답이 나오는 중이면 보내지 않고 글만 남긴다.
- 작은 띠딩 소리: 마이크가 준비됐을 때, 마이크로 물은 질문의 답이 끝났을 때(읽는 중이면 다 읽은 뒤). 글로 물은 질문, 직접 중지한 답에는 나지 않는다.
- 웹 설정에 "알림 소리" 켜기/끄기(기본 켜짐, 기기별 저장).
- 자동 보내기는 누르는 순간이 아니므로, iOS가 소리를 막지 않게 마이크를 누를 때 소리를 미리 켜 둔다.
- 아이폰에서 소리를 낸 뒤 음성 인식이 멈춘다는 WebKit 보고(321436)가 있어 실기기 확인이 필요하다. 그래서 끄는 설정을 둔다.

## Order 1

All of it is web only (`IS_WEB` / `src/web/`).

1. New `src/web/chime.ts` with Web Audio (no `<audio>` element, no asset):
   - `unlockChime()`: called synchronously in a user gesture; creates the `AudioContext` once and resumes it. Never throws.
   - `playChime()`: two short soft sine notes rising (about 880 Hz then 1320 Hz, 90 ms each, peak gain about 0.08, smooth attack and decay so there is no click). Resumes the context if needed and gives up silently if it is not running within 300 ms, so a chime never comes late. Suspends the context about a second after the last chime, so the page does not hold the phone's audio.
   - `chimeEnabled()` / `setChimeEnabled(on)`: `localStorage` key `popsearch.chime`, default on, tolerant of missing storage. `playChime()` does nothing when off.
2. New `src/web/read_request.ts`: pure function `endsWithReadRequest(text: string): boolean`. After trimming spaces and closing punctuation (`. ? ! ~ … ,`):
   - a word `말로`, `말로도`, `소리로`, `소리 내서`, `소리 내어`, `소리내서`, `소리내어`, `음성으로`, `목소리로` at the start or after a space, then up to 12 more characters, ending in `줘`, `줘요`, `줘라`, `주세요`, `줄래`, `줄래요`, `주라`; or
   - ending in `읽어` or `들려` + optional space + one of those endings.
   - The endings may be written with a space before them (`읽어 줘`, `설명해 주세요`).
   - True: "광합성이 뭐야 말로 읽어줘", "환율 말로 떠먹여 줘.", "소리로 들려줘", "뉴스 읽어 주세요". False: "떠먹여줘", "설명해줘", "한국말로 번역해줘", "존댓말로 바꿔줘", "말로 읽어줘 그리고", "읽어줘를 영어로".
3. `src/web/init.ts`, voice session:
   - On the mic tap (synchronously, before the recognition starts): `unlockSpeech()` and `unlockChime()`. Also `unlockChime()` when the send button is tapped. Keep the current order rule: stop a reading before `unlockSpeech()`.
   - When the session becomes ready (`markReady`, first time only): `playChime()`.
   - Auto-send: whenever `onText` brings changed text, clear the timer; if the whole input then ends with a read request, start a 1500 ms timer. When it fires, and the session is still the same, the text unchanged, the input not disabled and no answer in progress, call `actions.submit()`. If the recognition ends by itself while the timer is pending, the timer still applies (same conditions). Typing, tapping the mic to stop, opening a panel, hiding the page, a new conversation and any other `abortListening` cancel it.
   - Track whether the input's text came from the mic: set when a session wrote text, cleared when it is sent, or the input becomes empty. `WebBar.takeDictated(): boolean` returns it and clears it.
4. `src/main.ts`: `send()` stores `spoken` in `pendingSave` from `webBar?.takeDictated()` (called before the session or input is cleared). When such a turn ends by itself (done without a stop, or an error), play the chime: at once if nothing is being read, otherwise when that reading ends by itself. No chime when the user stopped the answer or the reading, on a replay with `🔊 듣기`, or for a resumed turn. `src/main.ts` must not pull web-only code into a side effect on the desktop.
5. Web settings: a row `알림 소리` with the same kind of control as the other on/off rows, with the note `마이크가 준비되거나 말로 물은 답이 끝나면 띠딩 소리가 납니다`. Only on the web. Turning it on plays the chime once as a sample.
6. Docs:
   - `SPEC.md`: web section (auto-send rule and conditions, chime rules, storage key, unlock on the mic tap); fix the sentences that say dictated text is never sent automatically.
   - `docs/iphone.md`: 5-5 (step 4 and the chime), 5-8 (auto-send: "마이크로 말하고 '말로 읽어줘'로 끝내면 저절로 보냅니다"), and the setting. If the mic stops working after the chime, turn off 알림 소리.

Constraints:
- Never rewrite or regenerate a whole file. No new dependencies. No Rust changes.
- Verify in parallel: `npm run build` and `npm run build:web`; check `endsWithReadRequest` with the examples above in a temporary script and delete it.
- When done, list the files you changed and anything done differently. Do not commit.

## Review 1 — FAIL

- 두 빌드 성공. 브라우저 시험 `stub_c.mjs` 19개 중 18개 통과(자동 보내기와 취소 조건, 띠딩 시점, 설정).
- 실패 1개: 답이 끝나는 순간 다음 질문을 마이크로 말하는 중이면 띠딩 소리가 난다. 마이크에 섞이고 인식을 끊을 수 있다(WebKit 321436). 지시서에 빠져 있던 조건이다.

## Order 2

1. `src/main.ts`: the end-of-answer chime (both at once and after a reading) is skipped when `webBar?.isListening()` is true at the moment it would play. It is dropped, not postponed. The mic-ready chime is unchanged.
2. `SPEC.md`: add this case to the list of cases without a chime (`알림 소리` item).

Constraints:
- Only these edits. Never rewrite or regenerate a whole file. No new dependencies.
- Verify with `npm run build` and `npm run build:web` in parallel. Do not commit.

## Review 2 — PASS

- 마이크가 켜져 있으면 답 끝의 띠딩을 내지 않는다. 마이크 준비 소리는 그대로다.
- 두 빌드 성공. 브라우저 시험 모두 통과: `stub_c.mjs` 19개(자동 보내기·띠딩), `stub_v.mjs` 12개(읽어주기), `stub.mjs` 10개(중지). 가짜 음성 인식과 가짜 소리로 확인했다.
- 미확인: 아이폰 실기기에서 소리가 나는지, 띠딩 뒤에도 음성 인식이 이어지는지(WebKit 321436).
