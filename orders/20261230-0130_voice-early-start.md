# 첫 소리를 더 빨리: 구글 스트리밍, 첫 문장부터 읽기, 목소리 네 개 (웹)

Power: full

## 요약
- 사용자 결정: 구글은 여자 Erinome, 남자 Zubenelgenubi만 남긴다. Azure Hyunsu, SoonBok은 그대로. 이름은 `Hyunsu (Azure)`, `Erinome (Google)`처럼 쓴다.
- 구글은 첫 소리까지 오래 걸린다 → 문장의 소리를 다 만든 뒤 받는 방식(REST) 대신, 만드는 대로 받는 스트리밍(gRPC)으로 바꾼다. 안 되면 지금 방식으로 되돌아간다.
- 읽을 글을 다 쓸 때까지 기다리지 않고, 첫 문장이 나오자마자 읽기 시작한다(두 회사 모두, 웹의 클라우드 목소리만. 시스템 음성과 데스크톱은 그대로).
- 확인한 것: 도쿄 서버가 gRPC와 API 키를 받는다(가짜 키로 "API key not valid" 응답). 메시지 번호는 구글이 공개한 `cloud_tts.proto`에서 확인.
- 미확인: 실제 스트리밍의 지연과 소리 형식.

## Order 1 (server: `server/` and docs only)

1. Voices: Google keeps only Erinome (female) and Zubenelgenubi (male). Lists in `SPEC.md` and `docs/iphone.md` too.
2. `server/src/tts/google.rs`: synthesize with gRPC `POST /google.cloud.texttospeech.v1.TextToSpeech/StreamingSynthesize` on the same host.
   - HTTP/2 needs reqwest's `http2` feature. The shared `app.http` client must stay HTTP/1.1 (`http1_only`), so that nothing else changes; Google gets a client of its own that speaks HTTP/2 (tests: prior knowledge without TLS). No other new dependency; encode and decode the few protobuf fields by hand.
   - Headers: `x-goog-api-key`, `content-type: application/grpc`, `te: trailers`, `user-agent`.
   - Messages, each framed by a zero byte and a 4-byte big-endian length: first `StreamingSynthesizeRequest{ streaming_config=1: { voice=1: { language_code=1, name=2 }, streaming_audio_config=4: { audio_encoding=1: PCM(7), sample_rate_hertz=2: 24000, speaking_rate=3: double } } }`, then `StreamingSynthesizeRequest{ input=2: { text=1 } }` for each text of `pack()` (at most 5000 bytes each; together at most 10000 bytes, which 3000 characters keep to), then the end of the request.
   - Answer: frames, cut anywhere across HTTP chunks, each `StreamingSynthesizeResponse{ audio_content=1: bytes }`; unknown fields are skipped, compressed frames are an error. Pass every piece on at once. In case the first piece starts with `RIFF`, drop the WAV header.
   - A failure before any sound (HTTP status, `grpc-status` in the headers, an end without sound, a broken answer): log the status only, and use the present REST way, which stays as the fallback. After sound has begun, a failure ends the stream with an error.
   - After a stream has failed this way, the next requests go to REST directly for 10 minutes.
   - Warm: one cheap GET with the HTTP/2 client (one connection is enough now).
3. Azure SSML: `xmlns:mstts="https://www.w3.org/2001/mstts"` and, inside `<voice>` before the text, `<mstts:silence type="Leading-exact" value="0ms"/><mstts:silence type="Tailing-exact" value="150ms"/>`. The page will ask for a reading in several requests, and the built-in silence would make gaps and delay the first sound.
4. Tests with a local mock only: encoding as bytes, frames cut across chunks, first piece passed on before the end, fallback to REST and its 10 minutes, other clients still HTTP/1.1.
5. `SPEC.md`: only the parts on the server's services.

Constraints: another coder works on Order 2 at the same time, in `src/`, `src-tauri/` and other parts of `SPEC.md`: do not touch those files, use small edits in `SPEC.md` and `docs/iphone.md`, no `git stash`/`checkout`/`restore`. Never rewrite or regenerate a whole file. No secrets, no call to the real services. The Docker build (`Dockerfile`, Alpine or Debian as it is) must still work with the new feature. Verify `cargo test --manifest-path server/Cargo.toml` only. Do not commit. When done, list the files you changed and anything done differently.

## Order 2 (spoken text sentence by sentence: `src/`, `src-tauri/src/provider_cli.rs`)

1. While the first voice block is still being received, both splitters (`provider_cli.rs` and `src/voice_split.ts`) give its finished sentences as parts: a sentence ends as in `sentences()` of `src/speak.ts` (a line break, or `. ! ? 。 …` followed by whitespace). A first sentence shorter than 12 characters waits for the next one. Several finished sentences in one delta are one part. The parts in order are an exact prefix of the final spoken text (which is trimmed). The final voice event with the whole text stays exactly as it is, and comes after them.
   CLI: event `popsearch://voice-part` `{ text }`, under the same conditions as `popsearch://voice` (not while stopping); the status line is cleared as for `voice`. API: `handlers.onVoicePart`, optional.
   `provider_cli.rs` stays free of `tauri`. Tests in Rust next to the present ones, with cuts at every position.
2. `src/web/cloud_speech.ts`: a reading whose text comes bit by bit: open, add text, finish; `speakCloud(text)` is that with one text.
   - The first text is requested at once. Texts added while a request is still receiving are collected and requested together as soon as that answer has been received in full (not when it has been played). All sound goes one after the other on the same timeline, without gaps when it arrives in time.
   - The end (`onEnd`) comes only after `finish` and when all sound has been heard. Waiting for more text is not an end and not an underrun error.
   - The 2500 ms limit counts from the first text. Falling back to the system voice needs the whole text: it waits for `finish`, then reads all of it.
   - After sound has started, an error of a later request ends the reading after what is buffered.
   - Stop works at every moment: requests cut, silence at once, `onEnd` once.
3. `src/main.ts`, web with a cloud voice only: the first part of a turn starts the reading under the conditions of `onVoice` (not resumed, not stopping, mic not listening); later parts are added; the final voice event adds the rest and finishes. `currentVoice.text` is the whole text in the end. The listen button, `■ 그만`, Escape, the chime after a spoken turn (once, at the end), sending and the mic behave as for a reading started by `onVoice`.
   - Stopped by the user before the final event: not started again by it.
   - The turn ends without a final voice event (error, stop, lost connection): the reading is finished with what it has, or stopped where `stopReading` is called today. It never stays open.
   - If the first part was not read because of its conditions, the final event is handled as now.
   With the system voice and on the desktop, parts are ignored.
4. The voice select shows `name (service)` without the gender. Everything else in the settings stays.
5. `SPEC.md`: the parts on the voice event, the splitters and the playback. `docs/iphone.md` only if a sentence there becomes wrong.

Constraints: another coder works on Order 1 at the same time, in `server/` and the server parts of `SPEC.md` and in the voice table of `docs/iphone.md`: do not touch those, small edits in `SPEC.md`, no `git stash`/`checkout`/`restore`. Never rewrite or regenerate a whole file. No new dependencies. The desktop app must not change in behaviour. Verify `npm run build`, `npm run build:web`, `cargo test --manifest-path src-tauri/Cargo.toml`. Do not commit. When done, list the files you changed and anything done differently.

## Review 1 — PASS (Order 1, 2)

- 서버 시험 146개(`--locked`) 통과. 웹 빌드 성공. 데스크톱 빌드와 `src-tauri` 시험 82개는 구현자가 확인.
- 브라우저 시험 통과: 첫 문장부터 읽기 14개(첫 조각에서 시작, 전체 글이 빠짐·겹침 없이 한 번, 끝에 띠딩 한 번, 멈춘 뒤 다시 시작 안 함, 턴 오류, 되돌림은 전체 글을 기다림, 시스템 음성은 전과 같음, 마이크 중에는 읽지 않음), 음성 24개, 그 밖의 기존 57개.
- 참고: 스트림이 오류 없이 멈춰 있으면 2.5초 뒤 시스템 음성으로 읽는다. `http2` 기능 때문에 서버가 암호화 없는 HTTP/2 접속도 받는다(cloudflared 뒤에만 있어 영향 없음).
- 미확인: 실제 구글 스트리밍과 지연, Azure의 무음 태그가 SoonBok·Hyunsu에서 받아들여지는지, 문장 이음새가 자연스러운지, Docker 빌드(이번 푸시에서 확인).
