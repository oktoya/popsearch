# 팝써치 (PopSearch) 설계

전역 단축키로 바로 띄우는 AI 검색창. Windows 먼저, macOS 공용 구조(Apple Silicon 전용, 빌드·동작 확인. Apple 개발자 서명·공증 없는 `.app` 번들 — 다른 맥은 첫 실행 때 Gatekeeper 허용 필요, Intel 맥은 대상 아님).

## 확정 사항
| 항목 | 결정 |
|---|---|
| 스택 | Tauri 2 + Vite + TypeScript (프레임워크 없는 vanilla) |
| 백엔드 | Rust. AI 호출·키 저장·히스토리·단축키·클립보드는 모두 Rust 쪽 |
| 인증 | 두 가지 공급자, 설정에서 선택: **API**(API 키) / **CLI**(Claude Code CLI, 구독) |
| 기본 모델 | Haiku (`claude-haiku-5-5`, CLI는 `haiku` 별칭). effort `low` |
| 대화 | 이어서 묻기 가능. 답이 나오는 중에도 입력창은 열려 있어 글쓰기·붙여넣기·첨부·마이크를 쓸 수 있고 보내기만 막는다: `Enter`를 누르면 글과 첨부를 그대로 둔 채 `답변이 끝나면 보낼 수 있습니다. (Esc: 답변 중지)`(터치 기기 웹은 괄호 없이)를 잠깐 보여 주고, 나중에 자동으로 보내지 않는다. 답변 중 `Esc`(웹은 보내기 자리의 ■ 버튼도)는 답변만 멈춘다: 창·대화·입력창의 글과 첨부는 남고 바로 이어 물을 수 있다. 설정·기록이 열려 있으면 그것부터 닫고, 답이 끝난 뒤의 `Esc`는 대화 종료다. 받은 데까지의 답을 화면과 기록에 남기고 끝에 `(중단된 답변입니다)`를 붙인다(한 글자도 없으면 이 문구만, 열린 코드 울타리는 먼저 닫음). 답이 끝난 뒤 0.5초 동안의 `Esc`와 웹 보내기 버튼 누름은 무시한다. CLI는 프로세스를 끝내지 않고 중단 요청(`interrupt`)만 보내 문맥을 유지하며, 2초 안에 끝나지 않으면 세션을 끝내고 다음 질문에 대화 전체를 담는다(`done`의 `sessionLost`). API는 요청을 중단한다. 답이 끝날 때 다른 곳(기록 검색칸 등)에 있는 포커스나 선택 중인 글자는 빼앗지 않는다. Esc로 닫으면 초기화. 단축키로 숨기거나 다른 곳을 클릭해 숨으면 대화 유지 |
| 웹 검색 | 두 방식 모두 켜고 끌 수 있음. API는 `web_search`·`web_fetch` 서버 도구(페이지 열기), CLI는 켜면 Claude Code의 WebSearch/WebFetch 도구 사용(끄면 도구 없음; 설정을 바꾸면 CLI 세션을 다시 띄움). 검색 중에는 답변 아래에 `🔎 웹 검색 중…`/`🌐 페이지 읽는 중…` 상태 줄 표시(답변·복사·히스토리에 포함 안 됨). 시스템 프롬프트 규칙: 사실·이름·관계를 지어내지 말고 어떤 사실이든 확실하지 않으면 확실하지 않다고 말하며 필요하면 웹 검색을 권함. 검색했으면 검색 결과에 나온 URL만 본문에 마크다운 링크로 넣고 URL을 지어내지 않으며, 이미지·영상 요청에는 찾은 페이지·영상 링크를 직접 제시하고, 따로 요청하지 않아도 가장 관련 있는 결과 페이지를 fetch 도구로 열어 이미지·영상 직접 주소를 제시(사람·사물·장소 사진은 위키백과보다 기사·프로필 페이지 우선, fetch 도구에 og:image와 본문 이미지(img src) 주소를 캡션과 함께 그대로 나열하도록 명시적으로 요청, 쓸 만한 주소가 없으면 다음 결과를 열어 최대 4페이지까지 시도; API `web_fetch` max_uses 5), 특정 페이지 속 이미지·파일·링크 요청에는 fetch 도구(API `web_fetch`, CLI `WebFetch`)로 그 페이지를 열어 본문 속 주소를 그대로 제시(`//`는 https:, 상대경로는 페이지 origin으로 보완). 웹 검색 켬/끔은 대화 단위로 기억한다: 대화의 상태 = 마지막 질문의 웹 검색 여부, 새 대화는 설정값, 히스토리에서 열거나 이어 열면 그 대화 마지막 질문의 상태. 히스토리에서 대화를 보기만 하고 닫으면 진행 중 대화의 상태로 되돌림(이어 물을 때만 그 대화 상태를 씀). 입력창 Alt+Enter는 상태를 뒤집어서(켜져 있으면 끄고, 꺼져 있으면 켜고) 보내며 뒤집힌 상태를 유지함. 데스크톱은 켜져 있으면 모델 알약에 🌐를 표시함(macOS는 Cmd+Enter도 같음 — 조합 중 Option+Enter는 한국어 입력기의 한자 변환이 가져감). 한글 조합 중에 눌러도 조합 중인 글자를 확정한 뒤 바로 상태를 뒤집어 보냄(Windows에서 조합 중이면 입력창 포커스를 잠깐 옮겨 조합을 확정한 뒤 보냄; CLI는 모델별 웹 켬 세션을 따로 띄움). |
| 단축키 | 기본 `Ctrl+Shift+Space` (macOS `Cmd+Shift+Space`), 설정에서 변경. Windows: WebView2 브라우저 기본 단축키(Ctrl+J 다운로드, Ctrl+P 인쇄, Ctrl+R·F5 새로고침, Ctrl+F 찾기, 개발자 도구 등)를 끈다(AreBrowserAcceleratorKeysEnabled=false). 편집 키와 앱 단축키는 그대로. 등록 실패(다른 프로그램이 사용 중) 시 창과 설정을 열어 알림. F5 = 설정 열기/닫기. macOS에서는 창이 모든 공간에 함께 있고 전체화면 앱 위에도 뜨도록(CanJoinAllSpaces + FullScreenAuxiliary) 설정함. macOS에서는 메인 창을 NSPanel(앱을 활성화하지 않는 패널)로 바꿔 전체화면 앱 위에서도 뜨고 키 입력을 받음 |
| 복사 | 전체 복사 + 블록별 복사. 클립보드에 HTML과 일반 텍스트를 함께 넣음 (웹페이지 복사와 같음). 코드 블록의 텍스트는 울타리 없는 본문만 |
| 결과 미리보기 | 답변 완료 후, 답변 속 유튜브 링크는 썸네일 카드로, 이미지 링크는 작은 미리보기로 답변 아래에 표시(복사 대상 아님). 답변 속 마크다운 이미지는 화면 폭에 맞춤, 깨진 이미지는 숨김. 답변 본문 속 일반 웹 링크(최대 4개, 경로가 `/search`로 시작하는 것 제외)는 앱(Rust `page_og_image`, ureq 6초·최대 1MiB)이 HTML을 받아 og:image(없으면 twitter:image)를 꺼내 카드로 표시하고 클릭 시 기사를 열며, 히스토리에서 다시 열 때도 동일 |
| 답변 메타 | 각 답변 바로 위에 회색 한 줄로 실제로 답한 모델과 버전(예: `Sonnet 5.6`; API는 응답의 model, CLI는 stream-json의 본 응답 모델)과 웹 검색을 켜고 보냈는지(` · 🌐 웹 검색`) 표시. 질문을 보낼 때는 계열 이름만 바로 나타나고 답변이 끝나면 갱신. 히스토리에 `model_id`로 저장해 다시 열어도 메시지별로 표시(예전 기록은 계열 이름만). MD 저장에도 반영. 복사 대상 아님 |
| 질문 고정 | 대화를 스크롤하면 지금 보고 있는 답변의 질문이 대화 영역 맨 위에 붙어 보인다(다음 질문 구간에 들어서면 밀려나며 교체, 위로 올리면 이전 질문). 붙은 질문은 한 줄로 줄이고(말줄임, 줄바꿈은 공백으로) 마우스를 올리면 전체를 펼쳐 답변 위에 겹쳐 보인다. 누르면 그 질문 위치로 200ms 동안 부드럽게 이동(동작 줄이기 설정이면 즉시). 원래 자리의 질문은 전체 표시. 새 대화·히스토리 대화 모두. 구현: 턴마다 `.turn`으로 묶고, 스크롤 영역마다 높이 0의 sticky 오버레이 하나가 현재 질문 텍스트를 보여 줌(레이아웃 이동 없음) |
| 답변 따라가기 | 답변이 나오는 동안 맨 아래를 따라가되, 위로 스크롤하면 멈추고 맨 아래로 내려오면 다시 따라간다. 새 질문을 보내면 따라가기로 시작한다. |
| 웹 검색 출처 | API 모드 웹 검색 시 답변 아래에 출처(제목·도메인) 표시, 클릭 시 브라우저. 히스토리·MD 저장에 포함, 복사 대상 아님 |
| 히스토리 | 로컬 SQLite(앱 데이터 폴더 `history.db`). 대화를 핀으로 상단 고정(`conversations.pin_order`, NULL=고정 안 함, 작을수록 위) — 목록은 핀 대화(사용자 순서) 다음 최근 순, 검색 결과도 핀이 위, 새 핀은 핀 묶음 맨 위. 명령 `history_pin`, `history_reorder_pins`(데스크톱·웹 서버 공통). 목록·검색(부분 일치 LIKE — FTS5 기본 토크나이저는 한국어 부분 검색이 안 됨)·다시 열기(키보드: 검색칸에서 Tab/↓로 목록 항목, ↑/↓ 이동, Enter로 열기, 첫 항목에서 ↑로 검색칸)·삭제, MD 파일로 저장(답변마다 모델·웹 검색 여부 한 줄 포함). 목록 UI: 핀 버튼(호버 시 표시, 고정된 항목은 항상 표시), 핀 묶음 아래 구분선, 핀 항목끼리 끌어서 순서 변경(Pointer Events, 마우스 250ms·터치 400ms 누르고 있으면 끌기 시작, 8px 넘게 움직이면 취소, Esc 원래대로, 목록 가장자리 자동 스크롤), Alt+↑/↓로 한 칸 이동, 웹 버전에서 끌기 중 페이지 스와이프 안 됨. 검색어가 있을 때는 순서 변경 안 됨(검색에 안 걸린 핀의 위치가 바뀌지 않게). 메시지별로 모델과 웹 검색 여부(`web`)를 저장하며 예전 기록은 웹 검색 표시 없음으로 읽는다. 기록을 연 채 질문하면 그 기록을 텍스트로 첫 질문 앞에 붙여 이어서 묻고, 같은 기록에 계속 저장. 단축키 Ctrl+H(macOS는 Cmd+H, 물리 키 H로 판별해 한국어 입력기에서도 동작). macOS 앱 메뉴는 Tauri 기본 메뉴에서 Hide(Cmd+H)만 뺀 명시적 메뉴(앱·Edit)를 사용 |
| 모델 선택 | 입력 맨 앞 `/s ` = Sonnet, `/o ` = Opus, `/h ` = Haiku (이번 질문만; 라틴 문자 h/s/o가 먼저 적용되고(대소문자 무관), 라틴이 아닌 자판 배열이면 물리 키 위치(`KeyboardEvent.code`)로 판정하며, 붙여넣은 한글 `/ㄴ`·`/ㅐ`·`/ㅗ`는 마지막 대체 규칙). 프리픽스가 없으면 설정의 **기본 모델**(Haiku/Sonnet/Opus, 기본 Haiku)을 쓰며 CLI 예열도 기본 모델로 한다. 입력창의 모델 표시(작은 알약)가 다음 질문에 쓸 모델을 보여 주고, 프리픽스 입력 중에는 `모델 (이번만)`으로 강조한다. `Alt+↑/↓`로 이번 질문의 모델을 한 단계 올리거나 내림(접두어가 우선, 전송·Esc 후 기본으로 복귀). 맥락별(API는 공유 대화 하나, CLI는 모델별 프로세스)로 아직 못 본 이전 대화를 텍스트 프리픽스로 따라잡아 보낸다. API의 Sonnet/Opus는 서버 측 거절 폴백(`fallbacks: "default"`)을 쓴다 |
| API 모델 버전 | API 방식은 Models API(`models.list`)로 쓸 수 있는 모델을 받아(24시간 캐시, 키 저장 시 갱신) 설정의 버전 선택(자동=계열별 최신, 또는 5.6·5.5 등; 5.5 미만 제외)으로 Haiku·Sonnet·Opus의 실제 ID를 정한다. 해당 계열에 그 버전이 없으면 그 이하 최신. 목록을 못 받으면 내장 ID(5.5). 새 모델이 요청 형식을 400으로 거절하면 글자가 나오기 전이면 그 질문만 내장 ID로 한 번 재시도. CLI는 별칭(sonnet/opus/haiku)이라 Claude Code 버전을 따름. |
| 첨부 | 붙여넣기(Ctrl+V)·드래그 앤 드롭. Claude가 그대로 읽는 형식만 변환 없이 전달: 이미지(png/jpeg/gif/webp, 미리보기 칩), PDF(document base64, 최대 25MB), UTF-8로 읽히는 모든 텍스트 파일(document text, 최대 2MB). 그 외 형식은 거부 안내. 최대 5개. API·CLI 모두(CLI document 블록 2026-11-17 실측). 히스토리에는 이미지 축소본과 파일명만 저장. docx/xlsx/pptx/hwpx는 앱에서 텍스트(마크다운)만 추출해 텍스트 첨부로 보냄(그림·서식 제외). doc/xls/hwp는 미지원. |
| 음성 입력 | 입력창의 마이크 버튼(단색 선 아이콘)(마이크 장치가 있을 때만 표시, `enumerateDevices`로 확인·권한 요청 없음)을 누르면 입력창에 커서를 둔 채 OS 받아쓰기를 켠다: Windows `Win+H`(enigo `Key::Other(VK_H)` — raw()는 스캔 코드라 쓰지 않음), macOS `startDictation:` 액션. 받아쓴 글자는 OS가 입력창에 직접 넣고 자동 전송하지 않음(웹의 마이크는 읽어 달라는 말로 끝나면 자동 전송한다, 아래 '웹 버전'). 누를 때마다 Win+H(맥은 받아쓰기)만 보내며 열기·닫기는 OS 창이 맡는다(OS 창이 닫혔는지 앱이 알 수 없어 상태 표시를 두지 않음). 누른 직후 2초만 포커스를 잃어도 창을 숨기지 않고, 아이콘은 잠깐 강조색으로 표시. 한국어 지원 여부와 품질은 OS 설정에 따름(Windows 10 일부 에디션은 미지원일 수 있음). 이후 Whisper 내장으로 엔진만 바꿀 수 있게 화면 동작은 분리 |
| 말로 읽어주기 | 질문에 소리로 듣고 싶다는 뜻이 있을 때만(단어 목록 없이 모델이 시스템 프롬프트 규칙으로 판단. 웹의 음성 대화는 예외, 아래 '웹 버전') 답 맨 앞에 `<popsearch-voice>…</popsearch-voice>`로 다듬은 2~4문장을 먼저 쓰고 평소의 답을 이어 쓴다. 데스크톱·웹, API·CLI 모두. 태그 부분은 답에서 분리해 이벤트 `popsearch://voice` `{ text }`(턴당 최대 1번, API는 `onVoice`)로 보내며 화면·복사·기록에는 나오지 않는다(답이 음성 부분뿐이면 그 글을 답으로도 표시, API 방식의 대화 문맥에는 받은 그대로 둠). 음성 부분을 받는 동안에도, 끝난 문장을 `popsearch://voice-part` `{ text }`(API는 `onVoicePart`)로 먼저 보낸다(두 분리기 `provider_cli.rs`·`src/voice_split.ts` 공통): 문장 끝은 `src/speak.ts`와 같고(줄바꿈, 또는 `. ! ? 。 …` 뒤의 공백), 12자 미만인 첫 문장은 다음 문장까지 기다리며, 한 delta에서 끝난 문장들은 한 조각이다. 조각을 차례로 이으면 최종 글(앞뒤 공백 제거)의 앞부분과 정확히 같고, `popsearch://voice`는 그대로 전체 글을 조각들 뒤에 보낸다. 중지 중에는 보내지 않는다. 조각은 웹에서 클라우드 음성을 골랐을 때만 쓰며(시스템 음성과 데스크톱은 무시), 첫 조각에서 읽기를 시작해(아래 자동 읽기 조건과 같음) 뒤 조각을 덧붙이고 최종 글의 나머지를 더해 마친다. 최종 글 전에 사용자가 멈췄으면 다시 시작하지 않고, 최종 글 없이 턴이 끝나면 받은 데까지만 읽는다(이때 `🔊 듣기` 버튼은 없음). 받는 즉시 브라우저 음성 합성으로 문장 단위로 읽는다(`src/speak.ts`, 이어 보기 턴, 중지 중인 턴, 웹 마이크가 켜져 있는(켜는 중·듣는 중) 동안 도착한 글은 자동으로 읽지 않음). 답 아래 `전체 복사` 옆 `🔊 듣기` 버튼(읽는 중에는 `■ 그만`, 기록에서 연 답에는 없음). 새 질문·새 대화·기록 이어 열기·마이크 켜기·답변 중지가 읽기를 멈추고, 창을 숨기거나 다른 화면을 봐도 계속 읽고, 페이지를 벗어나면(`pagehide`) 멈춘다. `Esc`: 답변 중이면 답변과 읽기를 멈추고, 읽는 중이면 읽기만 멈춘다(창·대화 유지, 읽기가 저절로 끝난 뒤 0.5초 동안의 `Esc`는 무시). 웹(iOS)은 질문을 보내는 누름 안에서 소리 없는 발화를 한 번 해 자동 읽기를 미리 열어 둔다. 사용자의 누름이 없는 때(`navigator.userActivation.isActive`가 `false`, 자동 보내기 등)에는 이 발화를 하지 않고 했다고 기억하지도 않는다 |
| 선택 텍스트 | 다른 앱에서 선택한 채 단축키 → 입력창에 넣음. Windows: ① UI Automation(TextPattern)으로 선택 텍스트를 직접 읽음(클립보드 무관) ② 실패하면 Ctrl+C로 복사해 텍스트·이미지(비트맵)를 읽고 원래 클립보드를 모든 형식 그대로 되돌림. 이미지만 선택한 경우 첨부 이미지로 붙음, 글·그림을 섞어 선택하면 ①이 텍스트만 줌. 터미널·코드 에디터(목록은 selection.rs)에서는 Ctrl+C가 명령 중단·줄 복사가 될 수 있어 ②를 쓰지 않는다. 클립보드 백업에 실패하면 키를 보내지 않는다. 복사 결과에 "빈 선택에서 줄 복사" 표식(MSDEVLineSelect, VisualStudioEditorOperationsLineCutCopyClipboardTag, vscode-editor-data의 isFromEmptySelection)이 있으면 선택 없음으로 본다. UIA로 텍스트를 얻어도 (제외 앱이 아니면) 복사→HTML에서 <img>를 찾아 data:/file:/http(s) 이미지를 최대 5장 내려받아 뒤이어 첨부한다(창은 먼저 뜬다). macOS는 아직 Cmd+C 방식(복원 없음)이며, 입력기와 무관하게 물리 C 키코드로 Cmd+C를 보내고 팝써치 자신이 활성 앱이면 복사하지 않는다. 설정에서 끌 수 있음(기본 켬). 입력창은 여러 줄(Enter 전송, Shift+Enter 줄바꿈) |
| 자동 실행·설치 | 설치본(NSIS, 사용자 단위 설치)에서 로그인 시 자동 실행(설정에서 끄기 가능, 기본 켬). 개발 빌드는 자동 실행 항목을 건드리지 않음. macOS: `npm run tauri build -- --bundles app`으로 만든 `.app`을 `/Applications`에 두고 실행하면 LaunchAgent(`~/Library/LaunchAgents/PopSearch.plist`)로 등록. Dock에 뜨지 않는 Accessory 앱(메뉴 막대 아이콘), API 키는 키체인 |

## 구조
```
src/            프론트엔드 (TS) — 입력창, 결과 렌더링, 복사, 히스토리, 설정 화면
  provider_api.ts   API 공급자 — 프론트에서 공식 TS SDK(@anthropic-ai/sdk)로 호출
src-tauri/src/  Rust
  provider_cli.rs   CLI 공급자 — claude.exe를 stream-json 모드로 상주시켜 사용
  settings.rs       설정(JSON, 앱 설정 폴더) 저장, API 키는 OS 자격 증명 저장소(keyring)
  history.rs        SQLite (rusqlite bundled), LIKE 검색
  history_commands.rs  히스토리의 Tauri 명령
  ...
src/platform.ts, src/web/  웹 빌드 전용: 웹 판별, @tauri-apps/* 대체 모듈, 웹 화면 초기화
  web/audio.ts        알림 소리와 클라우드 음성이 함께 쓰는 AudioContext
  web/cloud_speech.ts 클라우드 음성 재생과 목소리 설정
server/         웹 서버 (popsearch-server, Rust). provider_cli·history·og·office를 src-tauri와 공유
  src/tts.rs          클라우드 음성 중계 (목소리 목록, Azure Speech)
  src/tts/google.rs   Google Cloud Text-to-Speech
web-public/     웹 매니페스트와 아이콘
Dockerfile, compose.yaml, .env.example  NAS 배포
.github/workflows/docker.yml  웹 서버 이미지 빌드(GHCR)
LICENSE, THIRD-PARTY-NOTICES.txt  사용 조건, 오픈소스 고지
scripts/notices.mjs  오픈소스 고지 만들기(`npm run notices`)와 목록 확인(`npm run notices:check`)
```
두 공급자는 같은 이벤트를 프론트로 보낸다: `chunk {text}`, `done {usage?}`, `error {message}`.

## 라이선스와 오픈소스 고지
- 팝써치는 무료로 공개한다. 사용 조건은 `LICENSE`(무료 사용과 자기 사용을 위한 수정 허용, 판매·재배포·이름과 아이콘 사용은 허락 필요).
- `THIRD-PARTY-NOTICES.txt`는 Windows·macOS 앱과 웹 서버의 Rust 라이브러리, 화면 코드의 npm 라이브러리를 담는다. `scripts/notices.mjs`가 만들며 손으로 고치지 않는다. 라이선스 파일이 없는 라이브러리의 원문은 `scripts/notices/`에 둔다. 라이선스를 알 수 없거나 GPL 계열만 쓰는 라이브러리가 있으면 멈춘다.
- 고지는 화면에 넣지 않고 파일로만 함께 준다(2026-12-30 결정): 설치본은 설치 폴더, macOS는 앱 안의 `Contents/Resources`(`bundle.resources`), 포터블은 릴리스 페이지, Docker 이미지는 `/usr/share/doc/popsearch/`(고지 때문에 웹 이미지를 새로 빌드하지 않으며, 웹에 다른 변경이 있어 빌드할 때 함께 들어간다).

## CLI 공급자 메모 (2026-11-17 실측)
- 실행 인자: `-p --model <m> --tools "" --strict-mcp-config --setting-sources "" --disable-slash-commands --no-session-persistence --system-prompt <p> --input-format stream-json --output-format stream-json --include-partial-messages --verbose`
- 이 인자면 사용자 `CLAUDE.md`·MCP·도구가 빠지고 입력은 약 1천 토큰. `--bare`는 OAuth(구독)를 쓰지 않아 사용 불가.
- Windows에서 `claude.cmd`를 셸로 실행하면 빈 문자열 인자(`""`)가 사라진다 → **실제 `claude.exe`를 직접 실행**한다. npm 설치 시 위치: `%APPDATA%\npm\node_modules\@anthropic-ai\claude-code\bin\claude.exe`. `POPSEARCH_CLAUDE_BIN` 환경 변수로 경로를 지정할 수 있다. macOS/Linux에서는 PATH에 없으면 `~/.local/bin`, `~/.claude/local`, `/opt/homebrew/bin`, `/usr/local/bin`도 찾는다(Finder·Dock으로 실행한 앱은 PATH가 최소이기 때문).
- 입력 한 줄: `{"type":"user","message":{"role":"user","content":"..."}}`
- 출력: `stream_event`(`content_block_delta`)로 글자 조각, `result`로 한 턴 종료.
- 실측: 시작 포함 첫 응답 1.7초, 상주 상태 0.6초. 같은 프로세스는 대화를 기억 → 새 대화는 프로세스 교체 (다음 프로세스를 미리 띄워 둔다).
- 이미지: `content`를 배열로 `[{"type":"image","source":{"type":"base64","media_type":"image/png","data":"..."}},{"type":"text","text":"..."}]` 보내면 인식됨 (2026-11-17 실측).
- 로그인 만료: CLI 로그인 오류(`failed to authenticate`, `auth login` 등)를 감지하면 오류 대신 한국어 안내와 [다시 로그인] 버튼을 보여 주고, 버튼을 누르면 팝써치가 `claude auth login`을 대신 실행(브라우저 로그인)한다. 끝나면 `claude auth status --json`의 `loggedIn`으로 확인하고 CLI 세션을 재시작한다. 브라우저에 코드 붙여넣기를 요구하는 환경이면 5분 제한 후 터미널 안내를 보여 준다.
- 모델은 프로세스 시작 시 고정 → `/s`·`/o`는 해당 모델 프로세스를 따로 띄운다.

## 백틱(코드 울타리) 처리
- 시스템 프롬프트: 코드 안에 ``` 가 있으면 바깥 울타리를 더 길게 쓰라고 지시.
- 렌더링: CommonMark 파서(markdown-it). 스트리밍 중 닫히지 않은 울타리도 깨지지 않게.
- 저장·복사: 코드 안 최장 백틱 연속 길이 + 1 (최소 3)로 울타리를 다시 계산.

## 웹 버전 (아이폰)
아이폰 동작 버튼(단축어)으로 쓰는 웹 버전. 설치 안내는 [docs/iphone.md](docs/iphone.md).

### 구성
```
아이폰 Safari → Cloudflare Access → Cloudflare Tunnel → cloudflared → popsearch-server(:8080) → claude CLI / Anthropic API
```
- 대상은 Synology DS920+(x86-64, AVX 없음). `compose.yaml`은 포트를 열지 않는다.
- 이미지는 GitHub Actions(`.github/workflows/docker.yml`)가 linux/amd64로 빌드해 `ghcr.io/oktoya/popsearch`에 올린다. 태그는 main 푸시마다 `latest`와 `sha-<짧은 해시>`, `v*` 태그를 올리면 `1.2.3`·`1.2`가 붙는다. NAS는 이 이미지를 내려받고, compose에는 `build:`가 없다. `popsearch`에는 `pull_policy: always`(`.env`의 `POPSEARCH_PULL_POLICY`로 바꿈)가 있어 `up`(Container Manager의 빌드·시작 버튼 포함) 때마다 GHCR에서 새 이미지를 확인한다. 직접 빌드할 때는 이미지에 `:local` 태그를 붙이고 `POPSEARCH_TAG=local`과 `POPSEARCH_PULL_POLICY=never`를 넣는다.
- 프론트는 데스크톱과 같은 코드를 `vite build --mode web`(`npm run build:web`, 출력 `dist-web/`)으로 빌드하며 `@tauri-apps/*`만 `src/web/`으로 바꾼다.
- 서버는 `provider_cli.rs`·`history.rs`·`og.rs`·`office.rs`를 `#[path]`로 공유한다(이 4개는 `tauri`를 참조하지 않는다).
- 단축어는 Safari에 `<주소>` 탭이 있으면 그 탭으로 전환하고, 없으면 `https://<주소>/`를 새 탭으로 연다. 홈 화면 웹앱은 단축어로 열 수 없다(`webapp://`는 주소와 상관없이 다른 웹앱을 열었다, 2026-12-28 실측). 페이지는 하던 대화를 이어서 보여 준다(아래 "이어 보기").
- `https://<주소>/#q=<인코딩된 질문>[&web=1][&m=h|s|o]` 링크도 된다. 조각(fragment)이라 질문이 Cloudflare·서버 로그에 남지 않고, 읽자마자 주소에서 지운 뒤 새 대화로 보낸다(이때는 이어 보기를 하지 않는다).

### 업데이트 버튼
- 설정 화면 맨 아래 "서버 업데이트" 줄(`src/web/update.ts`, 웹에만 있음)은 버전(`팝써치 <버전> · <커밋 7자> · <빌드 날짜>`), [업데이트] 버튼, 상태 줄을 보여 준다. 버튼은 `popsearch` 컨테이너를 새 이미지로 다시 띄운다. 실행 중인 커밋이 바뀌면 페이지를 새로고침한다.
- `compose.yaml`의 `updater` 사이드카(`docker:27-cli`)가 일을 한다. 프로젝트 이름은 `popsearch`로 고정하고, `/project`에 `compose.yaml`이 없으면 `docker-compose.yml`을 쓴다(Container Manager 프로젝트).
- 서버와 updater는 공유 볼륨 `/update`의 파일로만 대화한다.
  - `request`: 서버가 쓴다(`request.tmp` 뒤 이름 바꾸기, 내용은 요청 시각). updater는 3초마다 보고, 있으면 지우고 실행한다.
  - `status`: updater가 쓴다. 한 줄 `상태<TAB>유닉스초<TAB>메시지`. 상태는 `pulling` → `uptodate` | `restarting` → `done`, 실패는 `error`. 파일이 없거나 깨졌으면 `idle`.
- 명령: `web_update_status`(`{enabled, version, revision, built, state, at, message}`), `web_update_start`(인자 없음; updater가 없거나 이미 요청·진행 중이면 오류. 10분이 지난 `pulling`/`restarting`은 진행 중으로 보지 않는다).
- 환경 변수: `POPSEARCH_UPDATE_DIR`(없으면 기능 끔), `POPSEARCH_REVISION`(기본 `dev`)·`POPSEARCH_BUILT`(이미지를 만들 때 Actions가 넣는 커밋과 빌드 시각).
- 보안: 웹 서버에는 Docker 소켓이 없고 요청 파일만 쓴다. 소켓을 받는 updater에는 네트워크가 없다(`network_mode: none`, 이미지는 Docker 데몬이 받는다). 요청에는 인자가 없어, 버튼으로 할 수 있는 일은 정해진 이미지를 받고 `popsearch`만 다시 만드는 것뿐이다.

### 화면
- 입력 막대는 한 줄과 그 아래 얇은 줄(28px)이다(데스크톱 막대는 그대로). 첫 줄: 카메라, 입력창(남은 폭 전체, 최대 6줄), 붙여넣기(입력창에 글이 없을 때), 새 대화, 마이크, 보내기(항상 오른쪽 끝). 얇은 줄: 왼쪽에 모델 버튼(모델 표시를 감싼 것), 가운데에 페이지 점 3개(대화·기록·설정, 실제 버튼, 현재 것은 채움, `aria-current`), 오른쪽 끝에 웹 검색 토글. 기록·설정 아이콘 버튼은 숨긴다. 입력 막대는 모든 페이지에서 보인다. 첫 줄 버튼은 입력창이 늘어나도 아래쪽에 붙는다. 320px 폭에서도 가로로 넘치지 않는다.
- 마이크와 보내기는 서로 다른 고정 버튼이다. 마이크는 음성 인식을 지원하고 마이크 장치가 있으면 입력·첨부·대화 상태와 상관없이 보인다. 보내기는 항상 보이며 글도 첨부도 없으면 비활성(흐리게)이다. 답이 나오는 중에는 같은 버튼이 채운 네모(■)의 `답변 중지` 버튼이 되어 입력창의 내용과 상관없이 눌린다(누를 때 포커스·키보드와 음성 입력은 그대로). 답이 끝난 뒤 0.5초 안의 누름은 무시한다. 답이 끝난 뒤에도 소리로 읽는 중이고 보낼 것(글·첨부)이 없으면 같은 ■ 버튼이 `읽기 중지`가 되며, 보낼 것이 있으면 보내기 버튼이고 보내면 읽기가 멈춘다(읽기가 끝난 뒤 0.5초 안의 누름도 무시). 그래서 글이나 첨부가 생기고 없어져도 입력창 오른쪽의 버튼은 움직이지 않는다.
- 웹 검색 토글(지구본 아이콘 + `웹 검색`, `aria-pressed`, 누를 수 있는 영역은 높이 36px·폭 64px 이상)은 다음 질문에 웹 검색을 쓸지 보여 주고 바꾼다. 누르면 입력창 포커스와 키보드는 그대로이고, 답이 나오는 중에도 누를 수 있으며 다음 질문부터 적용된다. 설정 값을 바꾸거나 서버를 부르지 않는다(설정 변경은 CLI 세션을 다시 띄운다).
  - 누르기 전에는 설정의 웹 검색 값을 따른다. 누른 값은 설정보다 우선한다(설정이 켜져 있어도 끌 수 있다). 새 대화를 시작하거나 설정의 웹 검색 값 자체를 바꾸면 다시 설정을 따른다.
  - 토글은 대화의 상태다. 질문을 보내면 그 질문의 웹 검색 여부가 상태가 된다. 이어 보기에서는 답이 나오는 중인 턴, 없으면 마지막 메시지의 웹 검색 여부를 따르고, 기록을 열면 그 대화 마지막 메시지를 따른다. `#q=...&web=1`은 그 새 대화에서 토글을 켠다. 열어 본 기록에 이어서 물을 때는 보이는 상태 그대로다.
  - 하드웨어 키보드의 `Alt+Enter`/`Cmd+Enter`는 상태를 뒤집어서 보내며, 토글도 뒤집힌 상태로 유지된다.
- 모델 버튼(`#web-model-btn`, `aria-label`은 `모델 바꾸기 (지금 <모델>)`, 누를 수 있는 영역은 높이 36px·폭 56px 이상)은 누를 때마다 Haiku → Sonnet → Opus → Haiku로 바꾼다. 다음 질문부터 그 대화 동안 적용되고, 설정 값을 바꾸거나 서버를 부르지 않는다.
  - 새 대화를 시작하거나 설정의 기본 모델 값 자체를 바꾸면 다시 설정을 따른다. 이어 보기에서 아직 누른 값이 없으면 답이 나오는 중인 턴, 없으면 마지막 메시지의 모델을 따른다.
  - 접두어(`/s ` 등)·`Alt+↑/↓`·`#q=...&m=`은 그 질문에만 적용되며 버튼 값보다 우선한다. 버튼을 누르면 보이는 모델의 다음 것이 되고 대기 중인 `Alt+↑/↓` 선택은 지운다.
- 보내기(테두리 있는 엔터 아이콘)·카메라·새 대화(연필이 있는 네모)·붙여넣기(클립보드)는 마이크와 같은 선 아이콘이다. 입력창의 안내 문구는 좁으면 말줄임표로 잘라 한 줄로 둔다.
- 마이크 버튼은 누른 뒤 소리가 들어오기 전(`audiostart` 전)에는 강조색 반투명으로 보이고(`마이크 켜는 중 (눌러서 취소)`, `aria-pressed="true"`, 다시 누르면 취소), `audiostart`부터 깜박인다(`듣기 중지`). `audiostart`를 알리지 않는 브라우저는 첫 글자에서 바뀐다.
- 터치 기기(`(pointer: coarse)`, 키를 누를 때 판별)에서는 `Enter`가 줄바꿈이고 보내기 버튼으로만 보낸다. `Alt+Enter`/`Cmd+Enter`(웹 검색), `Ctrl+Enter`(전송), `Shift+Enter`(줄바꿈), 한글 조합 중 처리는 그대로다. 데스크톱 앱과 PC 브라우저는 `Enter`로 보낸다. 터치 기기에서는 질문을 보내면 화면 키보드를 내린다(답이 가려지지 않게).
- 붙여넣기 버튼: 입력창의 글이 비어 있을 때만 보인다(첨부는 상관없음). `navigator.clipboard.read`가 없으면 만들지 않는다. 클립보드는 이 버튼을 누를 때만 읽고(페이지를 열 때는 읽지 않음), Safari가 요구하는 대로 클릭 처리기에서 곧바로 `read()`를 부른다. 읽는 동안의 추가 클릭은 무시하고, 입력창이 비활성인 동안(기록의 대화에 이어 물어 그 대화를 여는 짧은 순간)은 누르지 않은 것으로 친다. 누르면 음성 입력은 멈추며 입력창에 포커스를 주지 않는다.
  - 항목마다 첫 이미지는 `붙여넣은 이미지.<확장자>` 파일로 첨부 경로(축소·개수 제한)를 거친다. `text/plain`은 입력창 끝에(기존 글이 있으면 띄어서, 줄바꿈 유지) 넣는다. 이미지와 함께 온 글이 URL뿐이면 버린다. 이미지도 글도 없고 `text/uri-list`만 있으면 첫 주소를 넣는다. `text/html`은 무시한다.
  - 자동 전송하지 않는다. 읽는 사이 질문을 보냈어도 글은 넣어 다음 질문에 남긴다. 확인을 닫은 경우(`NotAllowedError`)는 조용히 넘어가고, 쓸 것이 없으면 `붙여넣을 글이나 이미지가 없습니다.`, 그 밖의 오류는 `붙여넣지 못했습니다. 입력창을 길게 눌러 붙여넣으세요.`를 보여 준다. 클립보드 내용은 기록(log)하지 않는다.
- 페이지는 대화 → 기록 → 설정 순서다. 막대 아래 영역에서 왼쪽으로 밀면 다음, 오른쪽으로 밀면 이전이며 끝에서 되돌아 돌지 않는다. 열어 본 기록은 기록 안의 한 단계다(오른쪽: 목록, 왼쪽: 설정). 설정에서 돌아오면 목록이다. 구현은 `src/web/swipe.ts`(터치 이벤트).
  - 10px 이상 움직인 첫 이벤트에서 방향을 정하고 |dx| > |dy|이면 가로로 잡는다. 그때 취소할 수 없는 `touchmove`라도 `touchstart` 뒤로 세로 스크롤 위치가 바뀌지 않았으면 포기하지 않는다. 폭의 20% 넘게 밀거나, 전체 이동이 30px 넘고 마지막 100ms의 속도가 같은 방향으로 0.3px/ms를 넘으면 넘어간다. `prefers-reduced-motion`이면 애니메이션이 없다.
  - 스와이프를 받는 화면 요소는 `touch-action: pan-y pinch-zoom`이고(코드·표의 스크롤 영역은 `auto`), `touchmove`를 취소할 수 있게 시작할 때 `document.body`에 non-passive 리스너를 하나 걸어 둔다.
  - 웹에서는 완성되었거나 불러온 답의 표를 `overflow-x: auto`인 `div`로 감싸 표만 좌우로 스크롤한다. 표의 복사 버튼은 스크롤 영역 밖에 있고, 복사되는 내용은 감싸지 않은 것과 같다.
  - 가로로 스크롤되는 요소(코드, 넓은 표), 입력 요소에서 시작한 것, 글자를 선택한 상태, 손가락 두 개는 무시한다.
  - 웹에서는 페이지를 열거나 닫을 때 입력창에 포커스를 주지 않는다(아이폰 키보드). 설정 화면에서 질문을 보내면 대화 화면으로 돌아온다.
- 새 대화는 같은 문서에서 비운다(이동·`pushState`·새로고침 없음, 브라우저 뒤로 가기 기록을 만들지 않는다). 답을 받는 중이었다면 그때까지의 답에 `(새 대화를 시작해 중단된 답변입니다)`를 붙여 같은 대화의 기록으로 저장한다(CLI는 서버가, API는 페이지가 저장).
- 사진 버튼(`사진 넣기`, 카메라 아이콘)은 숨긴 `<input type="file" accept="image/jpeg,image/png,image/gif,image/webp" multiple>`을 탭 안에서 바로 연다(`capture` 없음: iOS가 사진 보관함·사진 찍기·파일 선택을 띄우고 HEIC는 JPEG로 바꿔 준다). 고른 사진은 붙여넣기 등과 같은 첨부 경로(축소, 최대 5개)를 거치며 자동 전송하지 않는다.
- PC 브라우저(주 포인터가 터치가 아니고 `getUserMedia`와 `videoinput` 장치가 있을 때)에서는 사진 버튼이 `카메라로 찍기`/`사진 고르기` 메뉴를 연다(바깥 클릭·`Esc`·버튼 재클릭으로 닫힘, ↑/↓ 이동). `카메라로 찍기`는 브라우저 카메라 미리보기 창(`찍기`·Enter / `취소`·`Esc`, `src/web/camera.ts`)을 띄워 찍은 `사진.jpg`를 첨부에 넣고 자동 전송하지 않는다. 창이 닫히면 카메라를 끄고, 열려 있는 동안 앱 단축키는 동작하지 않는다.

### HTTP 계약 요약
- 페이지마다 무작위 `clientId`. SSE를 뺀 `/api/*`는 `X-PopSearch-Client` 헤더가 없으면 403. CORS 헤더는 보내지 않는다.
- `POST /api/invoke/<cmd>`: 본문은 Tauri `invoke` 인자 JSON 그대로. 실패는 400 `{"error"}`.
- `ask`에는 웹 전용 필드가 둘 더 있다. `record: {conversationId, question, images, seen}`는 서버가 턴을 저장할 때 쓰는 값이고, `seen`은 이 턴이 끝난 뒤의 `seenCounts`(`api` 제외)다. 서버는 `seen`을 해석하지 않으며, 넘겨받기(`reset: true`)면 물은 컨텍스트(`<model>` 또는 `<model>:web`) 항목만 남긴다.
- `stop_answer {}`: 소유자의 답이 나오는 중일 때만 CLI에 중단을 요청하고 `null`을 돌려준다(그 밖에는 아무 일도 안 함). 페이지는 그 턴의 `ask` 요청이 끝난 뒤에 보낸다. 중단된 턴은 안내를 담은 `popsearch://chunk`와 `popsearch://done`(`stopped: true`)으로 끝난다. 2초 안에 끝나지 않으면 세션을 끝내고 `sessionLost: true`를 붙이며, 서버는 그 세션의 소유 내용을 비우고 페이지는 다음 질문에 대화 전체를 담는다.
- `resume {}`: 페이지를 불러올 때 한 번. `null` 또는 `{conversation, seen, running: null | {question, images, model, web}}`(아래 "이어 보기").
- CLI의 `popsearch://done`에는 저장한 대화의 `conversationId`가 붙는다. 없으면(저장 실패) 페이지가 `history_add`로 저장한다.
- `GET /api/events?client=&last=`: SSE. 첫 프레임 `hello`(서버 시작마다 바뀌는 `boot`), 이후 id가 증가하는 `popsearch://*` 이벤트. 클라이언트별 현재 턴을 버퍼에 두고 재접속 때 다시 보낸다. 15초 keep-alive.
- `/api/anthropic/v1/messages`·`/v1/models`: 서버의 키를 붙여 스트리밍 중계. 다른 경로는 404.
- `POST /api/tts`·`/api/tts/warm`: 클라우드 음성(아래 '자연스러운 음성').
- `/healthz`: 인증 없이 200.

### CLI 세션 소유권
- CLI 세션 묶음은 하나이고 소유자(`clientId`)도 하나다.
- 소유자의 `ask`는 이어서 묻고, 소유자가 아닌데 `takeover`면 새 대화를 시작해 소유자가 된다(이전 소유자가 답을 받는 중이면 중단 안내). `takeover`가 아니면 409 `session-lost`이고, 클라이언트는 전체 대화를 담아 `takeover`로 한 번 다시 보낸다.
- CLI 프로세스는 기본으로 계속 켜 둔다(`POPSEARCH_CLI_IDLE_MINUTES=0`). 이때 공급자가 `cli`면 서버 시작 때 미리 띄운다. 0보다 크면 그 시간(분) 동안 쓰지 않을 때 프로세스를 끝내고 소유자를 비운다. 정수가 아닌 값이면 시작을 거부한다.
- 6시간 넘게 끊긴 클라이언트의 버퍼는 버린다(위 설정과 무관).

### 이어 보기
- 서버는 현재 대화 `{conversationId, at}`를 `/data/current.json`에 둔다(임시 파일 + 이름 바꾸기). 턴을 저장할 때마다(서버 또는 `history_add`) 갱신하고, 어느 페이지에서든 `new_conversation`을 부르거나 그 대화를 삭제하면 지운다.
- `resume`:
  - 답이 나오는 중이면 CLI 세션은 건드리지 않고 소유권과 현재 턴의 버퍼를 호출한 페이지로 옮긴다(SSE가 처음부터 다시 보낸다). 이전 페이지에는 `다른 창에서 이어서 보고 있습니다.`를 보낸다.
  - 아니면 현재 대화의 `at`이 1시간 이내일 때 그 대화를 준다. CLI 세션이 아직 그 대화를 가지고 있으면 소유권도 옮기고 `seen`을 준다(다음 질문에 이전 대화를 다시 보내지 않는다). 아니면 `seen`은 `{}`이고 다음 질문에 대화 전체를 담는다.
  - 그 밖에는 `null`.
- `seen`은 그것을 만든 세션이 살아 있는 동안만 유효하다(`new_conversation`, 세션 재시작, 유휴 종료, 넘겨받기에서 지운다). 오류로 끝난 턴은 `seen`을 바꾸지 않는다.
- 페이지는 `#q=` 조각이 없을 때 설정을 읽은 뒤 `resume`을 부르고, 대화를 보여 준 뒤 끝으로 스크롤한다(입력창에 포커스를 주지 않는다). 응답 전(최대 5초)의 전송은 기다리고, 실패하면 조용히 빈 화면이며, 그사이 새 대화를 시작했으면 응답을 버린다.

### 공유 받은 편지함
아이폰 공유 메뉴의 단축어가 올린 것을 화면의 첨부·입력창에 넣는다(`server/src/inbox.rs`, `src/web/inbox.ts`, 웹에만 있음). 설치는 [docs/iphone.md](docs/iphone.md) 5-6.
- 엔드포인트: `POST /api/inbox`. `multipart/form-data`의 `file`·`text` 필드(개수·순서 자유), 또는 그 밖의 본문(항목 하나를 그대로. 단축어가 쓰는 방식. 파일 이름은 `x-popsearch-filename` 헤더를 퍼센트 디코드). 성공은 `{"ok":true,"count":n}`, 실패는 400 `{"ok":false,"error"}`이며 하나라도 거부되면 아무것도 저장하지 않는다. 형식은 Content-Type과 확장자로 정하고, 둘 다로 알 수 없으면 파일 앞부분(PNG·JPEG·GIF·WebP·HEIC·AVIF·PDF)을 보고 알맞은 확장자를 붙인다. 그것도 아닌데 Content-Type과 확장자가 없는 UTF-8(NUL 없음)은 글로 받는다. 거부한 파일은 오류 메시지와 로그에 받은 Content-Type·확장자를 적는다. 저장하면 모든 페이지에 SSE `inbox` 이벤트를 보낸다.
- multipart가 아닌 본문: `text/*`이거나, Content-Type이 없거나 `application/octet-stream`이면서 파일 이름 확장자와 알려진 앞부분이 없는 UTF-8(NUL 없음)은 글로 보고 앞뒤 공백을 지운다. `application/x-webarchive`이거나 `bplist00`으로 시작하면 plist의 `WebMainResource` → `WebResourceURL`을 글로 저장한다(내려받지 않음, 읽지 못하면 형식 오류). 나머지는 위의 파일 판별을 거친다.
- HTML: 원본 본문이나 multipart `text`가 HTML(`text/html`·`application/xhtml+xml`, 또는 `<!doctype html`·`<html`로 시작하거나 `<`로 시작하면서 앞 1KiB에 `<head`·`<meta` 태그가 있음)이면 `og:url`, `canonical`, `twitter:url` 순으로 절대 http(s) 주소를 찾아 그 주소만 글로 저장한다(내려받지 않음). 없으면 400 "링크 페이지에서 주소를 찾지 못했습니다."이며 HTML 자체는 저장하지 않는다. 글 판별보다 먼저 적용한다. 요청의 `x-popsearch-url` 헤더(선택, UTF-8 그대로이며 퍼센트 디코드하지 않음)에 절대 http(s) 주소가 있으면(공백·줄바꿈으로 여러 개면 첫 번째) HTML 본문에는 그 주소를 `og:url` 등보다 먼저 쓴다. HTML이 아닌 본문에서는 이 헤더를 무시하며, 주소는 로그에 적지 않는다.
- 주소 처리: 원본 본문이나 multipart `text`의 글이 http(s) 주소 하나뿐이면 서버가 내려받는다. 구글 `/imgres` 링크는 `imgurl`을 대상으로 한다. 제한 8초, 리다이렉트 따름, 20MiB까지. 응답이 이미지(Content-Type 또는 앞부분)면 파일로 저장하고(이름은 주소의 마지막 부분에 이미지 확장자가 있으면 그것, 아니면 `공유한 이미지.<확장자>`), 그 밖(HTML·실패 포함)은 원래 주소를 글로 저장한다.
- SSRF 방지: 루프백·사설·링크 로컬·유니크 로컬 등 공인이 아닌 주소로 풀리는 대상은 리다이렉트를 포함해 접속하지 않으며, 환경 변수의 프록시를 쓰지 않는다. 로그에는 Content-Type·종류·크기만 적는다.
- 인증: 다른 `/api/*`와 같이 `X-PopSearch-Client` 헤더와 Access JWT 검사를 거친다. 단축어는 Safari 로그인을 못 쓰므로 Access 서비스 토큰(`CF-Access-Client-Id`·`CF-Access-Client-Secret`, Service Auth 정책)을 쓴다.
- 제한: 최대 5개(넘치면 오래된 것부터 버림), 10분이 지나면 삭제(접근할 때와 30초마다), 이미지(AVIF 포함) 20MB, PDF 25MB, 텍스트 파일 2MB, docx/xlsx/pptx/hwpx 25MB, 글 100,000자. 서버 메모리에만 두고 디스크나 로그에 내용·파일명을 남기지 않는다.
- 가져가기: `inbox_take`는 전부를 오래된 것부터 돌려주고 지운다(`inbox_count`는 개수만). 히스토리에는 다른 첨부처럼 축소본과 파일명만 남는다.
- 페이지: 처음 화면(이어 보기 또는 `#q=`)을 보인 뒤와 `visibilitychange`(보임)·`pageshow`·`focus`·SSE `inbox` 때, 화면이 보일 때만 가져온다(한 번에 하나). 기록·설정 화면이면 대화 화면으로 바꾼다. 파일은 붙여넣기와 같은 첨부 경로를 거치고(HEIC/HEIF·AVIF처럼 바로 첨부할 수 없는 이미지는 먼저 JPEG로 변환), 글은 입력창 끝에 붙인다. 입력창에 포커스를 주지 않고 자동 전송하지 않으며, 가져오기 실패는 알리지 않는다.

### 마이크 신호
아이폰 동작 버튼 단축어로 열 때만 마이크를 저절로 켠다(`server/src/mic.rs`, `src/web/mic_signal.ts`, 웹에만 있음). 설치는 [docs/iphone.md](docs/iphone.md) 5-2.
- 엔드포인트: `POST /api/mic`. `/api/inbox`와 같은 인증(Access JWT, `X-PopSearch-Client` 헤더). 본문과 다른 헤더는 읽지 않는다. 요청 시각 하나를 서버 메모리에 두고(새 요청이 바꿈) 모든 페이지에 SSE `mic` 이벤트(`null`)를 보낸 뒤 `{"ok":true}`로 답한다. 로그에 헤더 값은 적지 않는다.
- 가져가기: `mic_take`는 30초 이내의 신호가 기다리면 `true`를 한 번 돌려주고 지운다. 아니면 `false`.
- 페이지: 터치 기기(`(pointer: coarse)`)만 묻는다(PC에 띄워 둔 화면의 마이크가 켜지지 않게). 처음 화면을 보인 뒤와 `visibilitychange`(보임)·`pageshow`·`focus`·SSE `mic` 때, 화면이 보일 때만 묻는다(한 번에 하나, 실패는 알리지 않음). `true`이고 화면이 여전히 보이면 듣기를 시작한다.
- 설정: `동작 버튼으로 열 때 마이크 저절로 켜기`(기본 켜짐, 기기별 `localStorage` `popsearch.auto-mic`, 저장소가 없으면 그 페이지의 메모리). 터치 기기이면서 음성 인식을 지원할 때만 보인다. 끄면 `mic_take`를 부르지 않는다.
- 시작: 마이크 버튼을 누른 것처럼 동작한다(읽기를 멈추고, 답이 나오는 중에도 되며, 써 둔 글은 남는다). 이미 듣는 중이거나, 음성 인식을 지원하지 않거나, 입력창이 비활성이면 아무것도 하지 않는다. 기록·설정 화면이면 대화 화면으로 바꾼다. 누름이 없으므로 음성 합성은 미리 켜지 않는다: 새로 연(또는 iOS가 다시 불러온) 페이지에서는 시스템 음성의 읽어주기가 막힐 수 있고, 그때는 `🔊 듣기`를 한 번 눌러야 한다.

### 자연스러운 음성
읽어 주기를 Azure Speech나 Google Cloud Text-to-Speech(Chirp 3 HD)의 음성으로 한다(`server/src/tts.rs`, `server/src/tts/google.rs`, `src/web/cloud_speech.ts`, 웹에만 있음. 데스크톱은 시스템 음성 그대로). 설치는 [docs/iphone.md](docs/iphone.md) 5-8.
- 환경 변수: `POPSEARCH_AZURE_SPEECH_KEY`, `POPSEARCH_AZURE_SPEECH_REGION`(기본 `koreacentral`, `[a-z0-9]+`가 아니면 시작을 거부), `POPSEARCH_GOOGLE_TTS_KEY`, `POPSEARCH_GOOGLE_TTS_REGION`(기본 `asia-northeast1`, `global`이면 앞머리 없는 `texttospeech.googleapis.com`, 그 밖에는 `https://<region>-texttospeech.googleapis.com`, `[a-z0-9-]+`가 아니면 시작을 거부). 서비스마다 키가 없으면 그 서비스만 꺼지고 각각 혼자서도 동작한다. 키는 `POPSEARCH_API_KEY`처럼 시작할 때 환경에서 지운다. 키와 읽을 글은 로그에 남기지 않는다.
- 명령 `tts_voices`: 키가 있는 서비스의 목소리 `[{id, name, service: "Azure"|"Google", gender: "female"|"male"}]`, Azure가 먼저(없으면 `[]`).
- `POST /api/tts` `{text, voice: <id>, rate?}`: 인증과 `X-PopSearch-Client` 헤더는 다른 `/api/*`와 같다. 키가 있는 서비스가 없으면 404, 글이 비었거나 3000자를 넘거나, 모르는 목소리이거나 그 서비스에 키가 없으면 400. `rate`는 읽는 속도로 0.5~2.0의 수(그 밖은 400), 없으면 1.0이며, 1.0이 아니면 SSML에서 글을 `<prosody rate="+20%">`(부호를 붙인 반올림 퍼센트)로 감싼다. `https://<region>.tts.speech.microsoft.com/cognitiveservices/v1`에 SSML(글은 XML 이스케이프, XML 1.0이 허용하지 않는 문자는 뺌)을 보내고 출력은 `raw-24khz-16bit-mono-pcm`. SSML에는 `xmlns:mstts="https://www.w3.org/2001/mstts"`를 두고 `<voice>` 안 글 앞에 `<mstts:silence type="Leading-exact" value="0ms"/><mstts:silence type="Tailing-exact" value="150ms"/>`를 넣는다(한 읽기를 여러 요청으로 나눠 받을 때 앞뒤 무음이 틈과 첫 소리 지연을 만들지 않게). 200이면 받는 대로 `application/octet-stream`으로 넘기고(페이지가 끊기면 받기도 멈춤), 아니면 502(로그에는 상태 코드만).
- Google 요청(gRPC 스트리밍): `POST <host>/google.cloud.texttospeech.v1.TextToSpeech/StreamingSynthesize`를 HTTP/2로(Google 전용 클라이언트. 다른 곳이 함께 쓰는 클라이언트는 HTTP/1.1 그대로). 헤더 `x-goog-api-key`, `content-type: application/grpc`, `te: trailers`, `user-agent`. 본문은 gRPC 메시지(0 바이트 + 4바이트 big-endian 길이)로, 먼저 `streaming_config`(목소리 `language_code`·`name`, `streaming_audio_config`는 `PCM`·24000Hz·`speaking_rate`), 이어 글마다 `input.text`(각 5000바이트 이하), 그리고 요청 끝. protobuf는 직접 쓰고 읽는다. 답의 `audio_content`는 오는 대로 넘기고(첫 조각이 `RIFF`면 WAV 머리를 뺌), 모르는 필드는 건너뛰며 압축된 메시지는 오류다. 소리가 나오기 전의 실패(HTTP 상태, 헤더의 `grpc-status`, 소리 없는 끝, 깨진 답)는 상태만 로그에 남기고 REST로 되돌아가며, 그 뒤 10분 동안의 요청은 곧바로 REST로 간다. 소리가 시작된 뒤의 실패(트레일러의 `grpc-status` 포함)는 거기서 오류로 끊는다. 페이지가 끊기면 스트림을 멈춘다.
- Google REST(되돌림): `POST <host>/v1/text:synthesize`, 키는 `x-goog-api-key` 헤더(주소에 넣지 않음), 본문 `{input: {text}, voice: {languageCode, name}, audioConfig: {audioEncoding: "LINEAR16", sampleRateHertz: 24000, speakingRate}}`. 답은 base64 `audioContent`(WAV)이며 청크를 따라가 `data`의 PCM을 꺼낸다(16비트 모노 24000Hz가 아니면 오류). 소리를 다 만든 뒤에 답하므로 첫 문장(문장 끝은 `src/speak.ts`와 같음, 12자 미만이면 다음 문장까지)과 나머지를 동시에 따로 요청하고 순서대로 이어 보낸다. 요청당 5000바이트 제한 때문에 필요할 때만 더 나누며 동시에 4개까지. 첫 부분이 실패하면 502, 뒤 부분이 실패하면 거기서 오류로 끊는다. 페이지가 끊기면 모든 요청을 멈춘다.
- `POST /api/tts/warm` `{voice?: <id>}`: 곧바로 204(본문이 없거나 모르는 목소리면 아무것도 하지 않음). 뒤에서 그 목소리의 서비스에 연결을 미리 열어 둔다: Azure는 `/cognitiveservices/voices/list`, Google은 `/v1/voices?languageCode=ko-KR`를 HTTP/2 클라이언트로 한 번(연결 하나면 충분) 끝까지 읽는다. 서비스마다 30초에 한 번까지, 연결은 90초 이상 유지. 페이지는 클라우드 목소리를 고른 상태에서 질문을 보낼 때, 마이크를 켤 때, 설정 화면을 열 때, 목소리를 바꿀 때 부른다.
- 목소리 id와 이름(글의 언어는 `src/speak.ts`와 같은 방식으로 정함). Azure는 `azure-hyunsu`(남), `azure-soonbok`(여):

| 언어 | `azure-soonbok` | `azure-hyunsu` |
|---|---|---|
| ko-KR | `ko-KR-SoonBokNeural` | `ko-KR-HyunsuNeural` |
| ja-JP | `ja-JP-NanamiNeural` | `ja-JP-KeitaNeural` |
| 그 밖(en-US) | `en-US-JennyNeural` | `en-US-GuyNeural` |

- Google은 `google-<이름 소문자>`이고 목소리 이름은 `<언어>-Chirp3-HD-<Name>`. 여: Erinome. 남: Zubenelgenubi.
- 설정: `읽어 주는 목소리` `시스템`(기본), 그다음 서비스별 묶음(`optgroup`)에 `Hyunsu (Azure)`·`SoonBok (Azure)`, `Erinome (Google)`·`Zubenelgenubi (Google)` 꼴(기기별 `localStorage` `popsearch.voice`에 id, 예전 값 `female`은 `azure-soonbok`, `male`은 `azure-hyunsu`, 저장소가 없으면 그 페이지의 메모리). 저장한 목소리가 지금 목록에 없으면 시스템 음성을 쓰되 저장 값은 둔다. 목록이 비어 있지 않을 때만 보이며 다음 읽기부터 적용. 목소리를 고른 동안에만 칸 아래에 `음성 생성을 위해 글이 Microsoft로 전송됩니다`(Azure) 또는 `음성 생성을 위해 글이 Google로 전송됩니다`(Google)를 보인다(시스템 음성이나 목록에 없는 저장 값이면 숨김).
- `미리 듣기`(목소리 칸 옆, 좁으면 선택 칸 아래): 정해 둔 짧은 글을 고른 목소리와 속도로 읽는다(누름 안에서 `🔊 듣기`와 같이 준비). 읽는 동안 `그만`. 다른 읽기를 멈추며, 다른 읽기·마이크·보내기·설정 화면 벗어나기가 이것을 멈춘다. 띠딩은 없고 답의 읽기 버튼에는 영향이 없다. 끝난 뒤에 `첫 소리 640ms`, 시스템 음성으로 되돌아갔으면 `시스템 음성으로 읽었습니다`를 작게 보인다(시스템 음성을 골랐으면 없음).
- 설정: `읽는 속도` `1.0배`·`1.1배`·`1.2배`(기본)·`1.3배`·`1.5배`·`1.7배`(기기별 `localStorage` `popsearch.voice-rate`, 모르는 값은 기본값, 저장소가 없으면 그 페이지의 메모리). 소리로 읽을 수 있으면(음성 합성 지원 또는 `tts_voices`가 비어 있지 않음) 보이며 다음 읽기부터 적용. 클라우드 음성은 `/api/tts`의 `rate`로, 시스템 음성(되돌림 포함)은 `utterance.rate`로 쓴다. 데스크톱은 속도 설정이 없다. 목소리·속도 선택 칸은 API 모델 `버전` 선택과 같은 모양이다.
- 재생: 받는 대로 Web Audio(`src/web/audio.ts`의 `AudioContext`를 알림 소리와 함께 씀)로 이어 붙인다. 약 120ms를 모으면 시작하고, 끊기면 지금보다 조금 뒤에서 이어 간다. 재생하는 동안 `navigator.audioSession`은 `"playback"`(무음 모드에서도 남), 끝나거나 멈추면 `"auto"`. 읽는 동안과 받는 동안에는 `AudioContext`를 멈추지 않는다. 마지막 조각이 끝나면 읽기가 끝난다. 글이 조각으로 올 때(`popsearch://voice-part`)는 첫 글을 곧바로 요청하고, 요청을 받는 동안 더해진 글은 모아 그 답을 다 받은 뒤(다 들은 뒤가 아님) 한 번에 요청하며, 소리는 모두 한 줄로 이어 붙인다. 끝은 글이 다 왔고 소리를 다 들은 때이며, 글을 기다리는 것은 끝도 오류도 아니다. 중지하면 모든 요청을 끊고 곧바로 조용해진다.
- 시스템 음성으로 되돌림: 첫 글을 받은 때부터 2.5초 안에 소리가 시작되지 않으면(요청 오류, 데이터 없음, 소리 장치의 시계가 흐르지 않음) 요청을 끊고 글이 다 온 뒤 시스템 음성으로 전체를 읽는다(오류·데이터 없음은 바로 끊음). 소리가 시작된 뒤의 오류(뒤따르는 요청 포함)는 받은 데까지 읽고 끝낸다.
- 비용: Azure는 무료 등급(F0) 월 50만 자(HD 음성은 쓰지 않는다). Google Chirp 3 HD는 월 100만 자 무료, 넘으면 100만 자당 US$30.

### 인증 (두 겹)
1. Cloudflare Access: 본인 이메일만 허용. 터널 경로의 **Protect with Access**를 켜면 `cloudflared`도 서버에 넘기기 전에 토큰을 검사한다.
2. 서버: 정적 파일을 포함한 모든 요청의 `Cf-Access-Jwt-Assertion`을 검증(RS256, `kid`, `aud`, `iss`, `exp`, `nbf`). `CF_ACCESS_TEAM_DOMAIN`·`CF_ACCESS_AUD`가 없으면 시작을 거부한다(`POPSEARCH_INSECURE_NO_AUTH=1`은 로컬 시험용).

### 키 처리
- API 키는 `POPSEARCH_API_KEY`로 서버에만 있고 브라우저로 보내지 않는다(`get_api_key`는 `server` 또는 `null`).
- `ANTHROPIC_API_KEY`라는 이름은 쓰지 않는다(`claude` 자식 프로세스가 API로 과금하게 된다). 서버는 시작할 때 두 변수를 환경에서 지운다.
- CLI 토큰은 `CLAUDE_CODE_OAUTH_TOKEN`(`claude setup-token`). Claude Code는 2.1.358로 고정하고 자동 업데이트를 끈다. 공개 이미지에는 넣지 않고(Anthropic의 소프트웨어라서), 컨테이너가 켜질 때 `server/start.sh`가 없으면 npm에서 받아 `/data/claude-code/<버전>/`에 둔다. 서버는 기다리지 않고 바로 시작하며, 상태(`/data/claude-code/state`: `downloading`·`no-token`·`cannot-run`·`failed`)에 따라 CLI 질문에 안내를 돌려준다. 토큰이 없으면 받지 않고, 받기에 실패하면 간격을 늘려 다시 시도하고, 받은 것이 실행되지 않으면 세 번까지만 다시 받는다(CPU가 지원하지 않는 경우는 바로 그만둔다). `compose.yaml`은 그대로라 업데이트 버튼만으로 적용된다. NAS에서 잘 도는 버전이면 최신이 아니어도 그대로 쓰고, 새 모델이나 오류 때문에 필요할 때만 `Dockerfile`의 `CLAUDE_CODE_VERSION`을 바꾼다(2026-12-30 결정).
- `POPSEARCH_AZURE_SPEECH_KEY`·`POPSEARCH_GOOGLE_TTS_KEY`(클라우드 음성)도 서버에만 있고 시작할 때 환경에서 지운다.
- 질문·답·키·토큰은 로그에 남기지 않는다.

### 기록
- 서버의 `/data`(Docker 볼륨)에 `history.db`·`settings.json`·`current.json`을 둔다. 데스크톱 기록과 합치지 않는다.
- CLI 턴은 서버가 저장한다. `done`이면 이벤트를 보내기 전에 질문·이미지·답 전체·모델·웹 검색 여부·모델 ID를 저장하므로 페이지가 모두 닫혀 있어도 남는다. `error`면 저장하지 않는다. 사용자가 중지한 턴도 `done`으로 끝나므로 `(중단된 답변입니다)`를 붙인 답이 저장된다.
- 도중에 끊긴 CLI 턴은 그때까지의 답에 안내를 붙여 한 번만 저장한다: 새 대화(세션 재시작 포함) `(새 대화를 시작해 중단된 답변입니다)`, 넘겨받기 `(다른 창에서 새 질문을 시작해 중단된 답변입니다)`, 서버 종료 `(서버가 종료되어 중단된 답변입니다)`.
- API 턴은 페이지가 `history_add`로 저장한다.

### 제한
- 전역 단축키, 선택 텍스트 가져오기, 자동 실행, API 키 입력은 웹에 없다. 선택 텍스트 가져오기는 iOS가 허용하지 않아, 공유 메뉴의 단축어(받은 편지함)로 보내거나, 복사한 뒤 붙여넣기 버튼을 누르는 것으로 대신한다.
- 마이크 버튼은 브라우저 음성 인식(`SpeechRecognition`, iOS Safari는 `webkitSpeechRecognition`)을 쓴다(`src/web/speech.ts`). 지원하고 마이크 장치가 있을 때만 보인다. 말을 잠시 멈춰도 마이크가 켜진 채로 계속 듣는다: 한 번 누르면 `continuous=true`인 인식 하나가 이어지고, 결과 전체를 순서대로 이어 붙이되 확정된 결과 뒤에 공백이 없으면 하나를 넣는다. 세션은 마이크를 다시 누름, 입력·붙여넣기·새 대화·페이지 열기·페이지 숨김·보내기, 브라우저가 스스로 인식을 끝냄, 오류(`no-speech`는 안내 없음), 또는 8초 동안 새 글자가 없을 때(첫 `audiostart`부터, 그 뒤에는 마지막으로 글자가 바뀐 때부터. `audiostart`를 알리지 않는 브라우저는 첫 글자부터) 끝난다. 듣기를 멈춘 뒤(8초 만료 포함) 1.5초 안에 종료 신호가 없으면(Safari) 인식을 중단하고 그때까지의 글자를 남긴다. 첨부가 있어도 말로 질문할 수 있고, 첨부를 넣거나 빼도 세션은 끝나지 않는다. 받아쓴 글자는 기존 입력 뒤에 붙이며, 아래의 자동 보내기에 해당할 때만 저절로 보낸다. Safari의 음성 인식은 음성을 Apple로 보낼 수 있다.
- 마이크 누름과 소리: 마이크를 눌러 듣기를 시작할 때 인식을 시작하기 전에, 그 탭 안에서 읽기를 멈춘 다음 음성 합성과 알림 소리를 미리 켠다(자동 보내기는 누르는 순간이 아니라 iOS가 소리를 막기 때문). 알림 소리는 보내기 버튼을 누를 때도 켜고, 마이크가 준비됐을 때 소리를 내기 직전에도 켠다(누름이 없으면 iOS는 마이크를 쓰는 동안에만 소리를 허용한다). 마이크 신호로 시작하거나 음성 대화에서 저절로 켤 때는 누름이 없으므로 음성 합성도 알림 소리도 미리 켜지 않으며, 알림 소리는 마이크가 준비됐을 때 켠다.
- 자동 보내기: 마이크가 받아쓴 글자로 입력창이 바뀔 때마다 대기를 지우고, 입력창 전체가 읽어 달라는 말로 끝나면(음성 대화 중이면 글이 비어 있지 않기만 하면) 1.5초 대기를 새로 시작한다(`src/web/read_request.ts`). 끝의 공백과 `. ? ! ~ … ,`는 빼고 본다. 해당: `말로`·`말로도`·`소리로`·`소리 내서`·`소리 내어`·`소리내서`·`소리내어`·`음성으로`·`목소리로`(처음 또는 공백 뒤) 다음 12자 안에 `줘`·`줘요`·`줘라`·`주세요`·`줄래`·`줄래요`·`주라`로 끝나거나, `읽어`·`들려` + (공백) + 그 끝말로 끝남. "떠먹여줘", "설명해줘", "한국말로 번역해줘"는 해당하지 않는다. 대기가 끝났을 때 글이 그대로이고 입력창이 비활성이 아니며 답이 나오는 중이 아니면 보낸다(아니면 글만 남는다). 단, 음성 대화 중에 답이 아직 나오는 중이면 버리지 않고 300ms마다 다시 보며 답이 끝나기를 기다렸다가 보낸다. 그 사이 음성 대화가 끝나면 보내지 않고 글만 남긴다(기다리지 않았고 읽어 달라는 말로 끝나는 글은 음성 대화가 끝났어도 보낸다). 인식이 스스로 끝나도(8초 만료 포함) 대기는 이어진다. 입력, 마이크를 눌러 멈춤, 마이크를 다시 켬, 붙여넣기·새 대화·페이지 열기·페이지 숨김 등 음성 세션을 중단하는 동작, 인식 오류는 대기를 취소한다. 눌러서 멈춘 뒤에 오는 마지막 결과로는 대기를 시작하지 않는다.
- 음성 대화: 마이크로 물은 질문의 답에서 음성 부분을 처음 받으면(소리로 읽을 수 있을 때. 마이크가 듣는 중이라 읽지 않아도 켜진다. 이어 받은 답, 중지 중인 턴 제외) 그 대화는 음성 대화가 된다. 음성 대화 중에는 `claude`·API에 보내는 글 끝에만 `<popsearch-spoken/>` 표시를 붙여(화면·기록·이전 대화 문맥에는 없음) "말로 읽어줘" 없이도, 글로 쓴 질문에도 음성 부분을 받아 읽는다(글로만 답해 달라고 하면 제외). 끝: 읽기나 답변을 ■ 버튼·`■ 그만`·`Esc`로 멈춤, 새 대화, 기록의 대화 이어 열기, 현재 대화 삭제. 읽기가 저절로 끝남, 마이크, 새 질문, 오류, 설정의 미리 듣기는 끝내지 않는다. 대화 id를 `localStorage` `popsearch.voice-talk`에 두어(끝나면 지움) 같은 대화를 다시 열면(새로 고침) 유지된다. 음성 대화 중에 마이크로 물은 질문의 답의 자동 읽기가 스스로 끝나면(발화가 시작된 경우만) 마이크가 누름 없이 저절로 켜진다. 이때 읽기 끝 소리는 내지 않고 마이크 준비 소리만 난다. 마이크가 이미 켜져 있음, 음성 인식 미지원, 마이크 장치 없음, 입력창 비활성, 입력창에 글이 있음, 페이지가 가려짐, 기록·설정 화면이 보임 중 하나면 켜지 않고 읽기 끝 소리만 낸다(듣는 중이면 그 소리도 없음). 글로 쓴 질문, `🔊 듣기`, 멈춘 읽기, 오류가 난 턴에서는 켜지 않는다. 8초 동안 말이 없으면 마이크만 꺼지고 음성 대화는 이어진다. 답이 아직 나오는 중에 말한 질문은 답이 끝나면 저절로 보낸다(위 자동 보내기). 음성 대화 동안에는 들리지 않는 소리로 소리 장치를 켜 두고 `navigator.audioSession.type`을 `play-and-record`로 고정한다(`src/web/audio.ts`의 `keepAudio`): 끝나지 않는 오디오 세션은 캡처 장치를 멈추지 않아 다음 인식이 소리를 듣는다(WebKit 326069; `playback`이면 멈춘다). 음성 대화가 켜질 때, 마이크가 준비됐을 때, 읽기를 시작할 때 켜 두고, 음성 대화가 끝나거나, 읽는 중이 아닐 때 페이지가 가려지거나 벗어나거나, 3분 동안 다시 부르지 않으면 놓는다. 웹 전용이며 데스크톱은 그대로다.
- 알림 소리(`src/web/chime.ts`, Web Audio로 만든 약 880Hz→1320Hz의 작은 두 음, 각 90ms)는 두 때만 울리며 끄는 설정은 없다: 마이크가 준비됐을 때(세션마다 한 번), 그리고 마이크로 받아쓴 글이 든 질문의 자동 읽기가 스스로 끝났는데 마이크를 저절로 켜지 않을 때(실제로 발화가 시작된 경우만, 화면의 답이 끝나기를 기다리지 않음. 음성 대화에서 마이크가 켜지면 준비 소리 한 번만 난다). 읽지 않는 답, 글로만 물은 질문, `🔊 듣기`로 다시 듣기, 중지한 읽기, 이어 받은 답, 오류가 난 턴에는 울리지 않는다. 울릴 때 마이크가 듣는 중이어도 울리지 않는다(나중에 울리지도 않는다. 마이크가 준비됐을 때의 소리는 그대로). 글이 비워지거나 보내지면 받아쓴 표시는 지워진다. 마이크 준비 소리는 300ms 안에 낼 수 없으면 버린다. 읽기 끝 소리는 최대 3초 동안 150ms마다 다시 시도하며(`running`이고 `currentTime`이 흘러야 낸다. `running`인데 600ms 동안 시계가 멈춰 있으면 한 번 `suspend()`하고 계속한다), 마이크를 켜거나 새로 보내거나 다른 읽기를 시작하면 취소한다. 읽기 끝 소리는 무음 모드에서도 난다: 시도하는 동안 `navigator.audioSession`이 있으면 `type`을 `"playback"`으로 두고, 소리를 낸 약 400ms 뒤·포기·취소 때 `"auto"`로 돌린다(`"playback"`인 동안에는 마이크가 열리지 않는다). 마지막 소리 약 1초 뒤에는 `AudioContext`를 멈춘다. 아이폰에서 소리를 낸 뒤 음성 인식이 멈춘다는 WebKit 보고(321436)가 있었으나, 음성 대화를 이어서 할 때 소리와 받아쓰기가 모두 되는 것을 2026-12-30에 사용자가 실제 아이폰에서 확인했다.
- iOS·iPadOS에서는 음성 인식 전에 탭 안에서 `getUserMedia`로 마이크를 먼저 열고, 트랙이 살아 있는 동안 인식을 시작한 뒤 `audiostart`에서 트랙을 모두 끈다(세션이 끝나거나 실패·정지·중단돼도 끈다). 이유: iOS 27 WebKit은 인식이 끝나 캡처 장치가 멈춰도 실행 중으로 표시해 두어 다음 인식이 무음을 듣는다(bugs.webkit.org 326069). 다른 설정으로 마이크를 열면 장치를 다시 구성한다. WebKit은 새 캡처마다 장치의 `sampleRate`를 기기 값으로 되돌리므로, 기기 값과 다른 `sampleRate`를 요청하면 매번 다시 구성한다: 44100을 요청하고, `AudioContext`의 `sampleRate`가 44100이면 48000을 요청한다. `echoCancellation`은 늘 끈다: 켜면 iOS가 통화용 장치를 써서 다른 소리(읽는 소리·알림 소리)를 줄인다. 마이크 권한 거부·장치 없음은 안내를 보여 주고, 그 밖의 `getUserMedia` 오류는 마이크를 열지 않고 인식을 시작한다. iOS 27.2.1에서 9번 연속 9번 성공한 결과는 `echoCancellation`을 번갈아 바꾸던 방법으로 잰 것이라, 지금 방법은 2026-12-30에 사용자가 실제 아이폰의 음성 대화에서 확인했다.
- API 답변은 브라우저가 중계를 직접 받으므로 Safari를 벗어나면 끊길 수 있다. CLI 답변은 서버가 버퍼에 두어 같은 페이지로 돌아오거나 새로 연 페이지에서 이어진다.
- Access 로그인이 만료된 상태로 연 링크의 질문은 사라진다.
- 사용자 한 명을 전제로 한다.
