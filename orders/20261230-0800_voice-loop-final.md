# 20261230-0800 음성 대화: 방식 2 확정, 소리 크기 일정하게
Power: full

## 요약
- 실제 아이폰 결과: 방식 3은 두 번째 마이크가 무음(`소리 -`), 방식 2(소리 장치 유지 + 세션 `play-and-record` 고정)는 계속 이어진다. 방식 2로 확정하고 방식 선택은 없앤다.
- 남은 문제: 읽는 소리와 띠딩이 커졌다 작아졌다 한다. 마이크를 켤 때마다 `echoCancellation`을 번갈아 바꾸는데, 켜지면 WebKit이 통화용 장치(VoiceProcessingIO)를 쓰고 이 장치가 다른 소리를 줄인다(`CoreAudioCaptureUnit::setupAudioUnit`의 ducking 설정).
- 고침: `echoCancellation`은 늘 끄고, `sampleRate`를 기기 값과 늘 다르게(보통 44100) 요청한다. 출시된 소스(`safari-7625.2.8.18-branch`, `safari-7626.1.17.18-branch`)의 `CoreAudioCaptureSource::initializeToStartProducingData`는 `sampleRate`만 달라도 장치를 다시 구성하고, 비교 기준은 마이크를 새로 열 때마다 기기 값으로 돌아간다.
- `음성 점검 기록`은 실기기 확인이 끝날 때까지 남긴다.

## Order 1
Web only.

1. `src/web/speech.ts` (corrected while in progress): always ask for `echoCancellation: false` and a `sampleRate` that differs from the device's: 44100, or 48000 when `audioContext()?.sampleRate` is 44100. NOT alternating: WebKit resets its unit's rate to the device's rate for every new capture (`BaseAudioCaptureUnit::prepareForNewCapture`), so only a rate that differs from the device's makes it rebuild the unit, every time. Remove `nextEchoCancellation`, `lastEcho` and its key; remove the stored `popsearch.mic-echo-cancellation` once, guarded; no new key. Update the comments: why the rate differs (WebKit bug 326069) and why echo cancellation stays off (iOS then uses its call audio unit, which turns other sounds down).
2. Remove the method choice: the select row, `trialMethod`, `setTrialMethod`, the storage key (delete `popsearch.voice-trial` once, guarded), the 1 s delayed start in `src/web/init.ts` (`pendingStart`, `LISTEN_AGAIN_MS`). Method 2 is the only behaviour: `keepAudio()` without a parameter always fixes the session type; simplify `keepTalkAudio` accordingly (call `keepAudio` directly if nothing else is left in it). The rules for keeping and letting go stay (voice conversation on, mic ready, reading starts / off, page hidden or left while not reading, 3 minutes idle); move the visibility handling out of the trial file to where it fits (e.g. `init.ts`).
3. The log stays in `src/web/voice_trial.ts` with the row `음성 점검 기록`. The line: drop `방식n`; show asked/got sample rate and the got echoCancellation, e.g. `#3 자동 읽기후 2 sr 48000/48000 ec=false muted=false 열림 …`. Give its button the same style as `미리 듣기` (`#web-voice-preview` in `src/styles.css`; share the rule).
4. Comments that describe the keeping: say why it is done (bug 326069: an audio session that never ends never stops the capture unit; "playback" would).
5. Docs: `SPEC.md`: replace the `시험 중` item by the decided behaviour in the voice conversation item (audio kept on, `play-and-record`, when it is let go; the temporary log is named as temporary), and correct the item about `getUserMedia` on iOS (a `sampleRate` that differs from the device's, `echoCancellation` off and why; the "9번 연속" result was measured with an alternating `echoCancellation`, so say that this variant still needs a check on the device). `docs/iphone.md`: only if something there no longer holds.

### Constraints
- Never rewrite or regenerate a whole file. Small edits only; match the surrounding style.
- Desktop unchanged. No new dependencies. Do not commit. Do not touch the real app data folder.
- Verify: `npm run build`, `npm run build:web`.

## Review 1
PASS. 지시(정정된 1번 포함)와 같다. 방식 선택·1초 지연·번갈아 바꾸기 코드가 남지 않음. 가짜 아이폰으로 대화 2번 × 4회 연속: 마이크가 바로 켜지고, 소리 장치를 끄지 않으며, 세션이 `play-and-record`로 고정되고, 새 대화와 가려진 페이지에서 놓는다. 에코 제거는 늘 꺼짐, 요청 샘플레이트는 늘 기기 값과 다름. 브라우저 시험 129개 통과.
미확인(실기기): 샘플레이트만으로 두 번째부터도 들리는지, 소리 크기가 일정한지. 확인되면 `음성 점검 기록`을 없앤다.
