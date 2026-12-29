# 20261230-0230 음성 대화 이어 가기, 전송 안내 문구
Power: full

## 요약
- 설정의 전송 안내: `시스템`이면 보이지 않고, 목소리를 고르면 그 회사에 맞춰 `음성 생성을 위해 글이 Microsoft로 전송됩니다` / `음성 생성을 위해 글이 Google로 전송됩니다`로 보인다.
- 음성 대화(웹): 마이크로 물은 질문의 답을 소리로 받으면 그 대화는 음성 대화가 된다. 그 뒤로는 "말로 읽어줘"를 붙이지 않아도 답을 읽어 주고, 마이크로 말한 글은 1.5초 쉬면 저절로 보낸다. 글로 쓴 질문의 답도 읽어 준다.
- 끝나는 때: ■ 버튼·`■ 그만`·Esc로 멈춤, 새 대화, 기록의 대화 이어 열기. 마이크를 켜거나 새 질문을 보내서 읽기가 멈춘 것은 끝내지 않는다. 설정의 미리 듣기도 상관없다.
- 같은 대화를 다시 열면(페이지 새로 고침) 음성 대화가 유지된다.
- Claude에게 보내는 글 끝에만 표시(`<popsearch-spoken/>`)를 붙인다. 화면·기록·이전 대화 문맥에는 나오지 않는다. 데스크톱 동작은 그대로다.

## Order 1

### Settings note (`src/web/cloud_speech.ts`)
1. In `initVoiceSetting`, replace the fixed note text. Add a helper that finds the chosen voice in `offered` and shows the note only when a cloud voice is in use: service `Azure` → `음성 생성을 위해 글이 Microsoft로 전송됩니다`, `Google` → `음성 생성을 위해 글이 Google로 전송됩니다`. Hidden (`web-hidden`) for the system voice, for a saved voice that is not offered, and when none are offered. Call it on the select's `change` and after the voices have loaded.

### System prompt (`src-tauri/src/provider_cli.rs`, `SYSTEM_PROMPT`)
2. Directly before the last sentence "Never use the tag otherwise.", insert a rule with this meaning: a message that ends with the marker `<popsearch-spoken/>` comes from a spoken conversation; answer that message with the spoken version as described, even if it does not ask to hear the answer, unless it asks for text only. The marker is added by the app, applies only to the message that carries it, and must never be mentioned. The existing "only when the user asks" and "The request must say…" sentences must not contradict this: adjust their wording minimally (e.g. "only when the user asks to hear the answer (…) or the message carries the marker described below"). Extend the test `prompt_names_the_tag` to check that the marker is in the prompt.

### Voice conversation (`src/main.ts`, web only)
3. Add state `voiceTalk: boolean` (false by default) with one small setter that also keeps `localStorage` `popsearch.voice-talk`: the id of the conversation while on and the id is known; removed when off. Storage errors are ignored, as elsewhere in the web code.
4. ON: at the first voice event of a turn (the first `onVoicePart`, or `onVoice` when no part came first) when `IS_WEB`, `pendingSave.spoken`, not `resumed`, not `stopping` and `canReadAloud()`. It turns on even if the text is not read because the mic is listening. Later parts of the same turn must not turn it on again.
5. The id: after a turn is saved (`onDone`, both the `savedId` branch and the `addToHistory` branch, inside the epoch check) store the id if `voiceTalk` is on.
6. Marker: in `buildProviderText`, append `"\n\n<popsearch-spoken/>"` to the end of the returned text (both return paths) when `voiceTalk` is on. This covers CLI, API and the "session-lost" retry. Nothing else changes: `pendingSave.text`, the displayed question, `transcript`, `record.question` and the history must not contain it. The state read must be the one at the time of sending: `send()` calls `stopReading()` first, which must not turn the mode off.
7. OFF:
   - In `stopAnswer()` when `answering` or `readingVoice` is set (checked before `stopReading()`), including when it only stops a reading. A settings preview alone must not turn it off.
   - `■ 그만` in `addListenButton` (the branch where the voice is being read).
   - Escape while reading (the keydown branch that calls `stopReading()`), when `readingVoice` is set.
   - `resetAll()` and `continueFrom()`.
   - `onDeleted` for the current conversation.
   Not off: `stopReading()` itself, the mic, a new question, an error, a natural end of the reading.
8. Reload: in `showResumed`, if the stored id equals `conversation.id`, turn it on. If a different conversation is resumed, leave it off (do not delete the stored id there).
9. Pass a new action `voiceTalk: () => voiceTalk` to `initWeb`.

### Auto-send (`src/web/init.ts`)
10. `WebActions` gets `voiceTalk: () => boolean`. In `scheduleAutoSend`, the condition becomes: not `stoppedByTap`, text not blank, and (`endsWithReadRequest(text)` or `actions.voiceTalk()`). Everything else (1.5 s, cancelling, no send while answering) stays.

### Docs
11. `SPEC.md`: update the "말로 읽어주기" row or, better, add a short `음성 대화` item in the web section next to `자동 보내기` (marker, on/off rules, `popsearch.voice-talk`), adjust the `자동 보내기` item, and the note in the `읽어 주는 목소리` item.
12. `docs/iphone.md` 5-8: add a `**이어서 대화하기**` bullet after `저절로 보내기` in the same friendly style (what starts it, that typed questions are read too, what ends it), and mention in `멈추기` that pressing stop also ends the voice conversation. In 5-5 step 4, one short clause at most.

### Constraints
- Never rewrite or regenerate a whole file. Small edits only; match the surrounding style (short English comments, only where needed).
- Desktop behaviour must not change (`IS_WEB` guards), apart from the shared system prompt.
- `provider_cli.rs` stays free of `tauri`. No new dependencies.
- Do not commit. Do not touch the real app data folder.
- Verify: `npm run build`, `npm run build:web`, `cargo test --manifest-path src-tauri/Cargo.toml`, `cargo test --locked --manifest-path server/Cargo.toml`.

## Review 1
FAIL. 코드와 문서는 지시대로다. 브라우저 시험 `t_e` 23개, 기존 `t_a`·`t_b`·`t_c`·`t_d`·`m1_b` 통과. 실제 `claude` 시험에서 표시가 붙은 "파이썬으로 피보나치 함수 짜줘"에 음성 부분이 없었다(설명 질문 둘은 있음, "글로만 답해줘"는 없음이 맞음). 시스템 프롬프트의 규칙을 분명히 해야 한다.

## Order 2
In `src-tauri/src/provider_cli.rs` `SYSTEM_PROMPT` only, replace the sentence that starts "A message that ends with the marker <popsearch-spoken/>" up to "unless it asks for text only." with:

`A message that ends with the marker <popsearch-spoken/> comes from a spoken conversation, where the user is listening: your reply to it must always begin with the voice part, whatever the message is about, unless it asks for text only. This holds for short answers, follow-up questions and requests for code, tables or lists too: then the voice part says in plain words what you made or found, and the written answer gives the rest.`

Keep the next sentence ("The app adds the marker; …") as it is.

### Constraints
- Never rewrite or regenerate a whole file. Nothing else changes. Do not commit.
- Verify: `cargo test --manifest-path src-tauri/Cargo.toml`, then `cargo build --locked --manifest-path server/Cargo.toml`.

## Review 2
PASS. 실제 `claude`(Haiku) 시험을 두 번 돌려 모두 통과: 표시가 붙은 설명·코드·이어 묻기·표·짧은 계산에 음성 부분 있음, 표시 없는 질문과 "글로만 답해줘"에는 없음, 표시를 언급하지 않음. server 146개 통과. 설정 화면 390px 확인.
참고: 음성 대화 중에는 마이크로 말하다 1.5초 쉬면 보내므로, 말을 길게 끊으면 중간에 보내질 수 있다.
