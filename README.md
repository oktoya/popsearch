# 팝써치(PopSearch)

하던 일을 끊지 않고 단축키 한 번으로 Claude와 대화하며 맥락을 쌓아 가고, 그 대화를 그대로 보존하는 데스크톱 검색창입니다.

> **무료 서비스가 아닙니다. 팝써치 자체는 무료지만, 답변은 본인의 Claude 계정으로 만들어집니다. CLI 방식은 Claude 구독(Pro/Max)의 사용량을, API 방식은 Anthropic API에 충전한 금액을 씁니다. 둘 중 하나가 있어야 쓸 수 있습니다.**

- Windows 10/11 지원
- macOS 지원 (Apple Silicon 맥 전용. 소스에서 빌드하거나 빌드한 앱을 복사해 씁니다 — [아래](#macos에서-빌드하기) 참고)
- [Tauri 2](https://tauri.app) 기반이라 가볍습니다 (설치 파일 약 3MB)

아이폰 동작 버튼으로도 쓸 수 있습니다. NAS 같은 내 서버에서 Docker로 웹 버전을 돌리고 Cloudflare Tunnel + Access로 본인만 접속하는 방식이며, 말로 묻고 소리로 들으며 대화할 수도 있습니다. 설치 방법은 [docs/iphone.md](docs/iphone.md)에 있습니다. 설치한 뒤에는 웹 설정의 **업데이트** 버튼 하나로 새 버전이 적용됩니다(같은 문서 6장).

## 화면

<p align="center"><img src="docs/images/screen-popup.png" width="720" alt="팝업 검색창: 질문과 코드·표가 있는 답변"></p>

<p align="center">
  <img src="docs/images/screen-settings.png" width="360" alt="설정 화면">
  <img src="docs/images/screen-history.png" width="360" alt="히스토리 화면">
</p>

<p align="center"><sub>왼쪽부터 설정 화면(F5), 히스토리(Ctrl+H). 화면 속 내용은 예시 데이터입니다.</sub></p>

## 주요 기능

- **전역 단축키**(기본 `Ctrl+Shift+Space`, macOS는 `Cmd+Shift+Space`)로 열기. 다시 누르거나 다른 곳을 클릭하면 숨고, `Esc`로 닫으면 대화가 초기화됩니다.
- **두 가지 연결 방식**
  - **CLI**: 설치된 Claude Code CLI로 질문합니다. Claude 구독(Pro/Max) 사용량을 씁니다.
  - **API**: 본인의 Anthropic API 키로 질문합니다. 쓴 만큼만 과금됩니다.
- **모델 선택**: 기본은 Haiku. 질문 앞에 `/s`(Sonnet), `/o`(Opus), `/h`(Haiku)를 붙이면 그 질문만 다른 모델로 보냅니다. 한/영 전환 없이 `/ㄴ` `/ㅐ` `/ㅗ`도 됩니다. `Alt+↑`/`Alt+↓`로도 이번 질문의 모델을 한 단계씩 올리고 내릴 수 있습니다. 기본 모델은 설정에서 바꿀 수 있습니다.
- **결과 보기와 복사**: 마크다운과 코드 강조로 보여 줍니다. `전체 복사`와 블록별 `복사` 버튼이 있고, 복사 내용은 웹페이지를 복사할 때처럼 서식 있는 형식과 일반 텍스트가 함께 들어가 워드·엑셀·메모장에 알맞게 붙습니다. 코드 블록은 코드 본문만 복사됩니다.
- **웹 검색**: 설정에서 켜면 두 방식 모두 필요한 질문에서 웹을 검색하고, 검색 결과에 있는 실제 링크를 답변에 넣습니다. API 방식은 답변 아래에 출처 목록도 붙습니다. 검색하는 질문은 몇 초 더 걸립니다. 켬/끔 상태는 대화마다 기억합니다(그 대화의 마지막 질문을 따름). 새 대화는 설정값으로 시작하고, 대화를 다시 열면 그 상태로 돌아옵니다. 데스크톱에서는 켜져 있으면 모델 표시에 🌐가 붙습니다.
- **링크 미리보기**: 답변 속 유튜브 링크는 썸네일 카드로, 이미지 링크는 작은 미리보기로 답변 아래에 보여 줍니다.
- **이어서 묻기**: 한 창에서 대화가 이어집니다. 모델을 바꿔도 앞 대화를 이어받습니다. 답이 나오는 동안에도 다음 질문을 써 둘 수 있습니다(보내기는 답이 끝난 뒤). 답변 중 `Esc`를 누르면 답변만 멈추고 바로 이어서 물을 수 있으며, 받은 데까지의 답에는 `(중단된 답변입니다)`가 붙습니다.
- **히스토리**: 모든 질문과 답이 저장됩니다. `🕘` 또는 `Ctrl+H`(macOS는 `Cmd+H`, 한국어 입력기에서도 동작)로 검색하고 다시 열 수 있으며(목록에서는 `Tab`/`↓`로 내려가 `Enter`로 엽니다), 연 상태에서 질문하면 그 대화에 이어서 묻습니다. 각 답변 위에는 어느 모델이 답했는지와 웹 검색을 켰는지가 표시됩니다. 📌로 대화를 상단에 고정할 수 있고, 고정한 대화끼리는 꾹 눌러 끌어서(키보드는 `Alt+↑`/`↓`) 순서를 바꿉니다. 대화를 Markdown 파일로 저장할 수 있고, 코드 울타리(```` ``` ````)가 겹쳐 깨지지 않게 자동 보정합니다.
- **첨부**: 붙여넣기(`Ctrl+V`)나 끌어다 놓기로 첨부합니다. 한 질문에 최대 5개입니다.
  - 끌어다 놓을 때는 파일을 마우스로 끄는 중에 단축키로 팝써치를 띄우고 그 위에 놓으세요. 팝써치를 먼저 띄우면 파일을 누르는 순간 창이 숨습니다.
  - 이미지(png, jpg, gif, webp), PDF, 텍스트 파일(md, txt, csv, json, 코드 등)은 그대로 보냅니다.
  - 워드·엑셀·파워포인트·한글(`.docx` `.xlsx` `.pptx` `.hwpx`)은 앱이 글과 표만 뽑아서 보냅니다. 그림과 서식은 빠집니다.
  - `.doc` `.xls` `.hwp` 같은 예전 형식은 지원하지 않습니다.
- **음성 입력**: 입력창 오른쪽의 마이크 버튼(<picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/mic-dark.svg"><img src="docs/images/mic-light.svg" height="18" alt="마이크 버튼" align="absmiddle"></picture>)으로 음성 입력(Windows `Win+H` / macOS 받아쓰기 사용, 마이크가 있을 때만 표시). macOS는 받아쓰기 단축키(키보드의 마이크 키 또는 `Control` 두 번 — 시스템 설정 → 키보드 → 받아쓰기에서 변경)로도 켤 수 있습니다.
- **말로 읽어주기**: 질문에 "말로 설명해줘", "읽어줘", "소리로 들려줘"처럼 듣고 싶다는 말을 넣으면, 답은 평소대로 보여 주고 따로 다듬은 몇 문장을 소리로 읽어 줍니다. `■`(웹)나 `Esc`로 멈추고, 답 아래 `🔊 듣기`로 다시 듣습니다.
  - **음성 대화**(웹 버전): 마이크로 물어 답을 소리로 들으면 그 뒤로는 "말로 읽어줘" 없이도 읽어 주고, 다 읽으면 마이크가 저절로 켜져 말로만 이어 갈 수 있습니다.
  - **자연스러운 음성**(웹 버전, 선택): 시스템 음성 대신 Microsoft Azure나 Google Cloud의 목소리를 고를 수 있습니다. 키를 만들고 넣는 방법은 [docs/iphone.md](docs/iphone.md) 5-8에 있습니다.
- **선택한 텍스트 가져오기**: 다른 앱에서 글을 선택한 채 단축키를 누르면 그 글이 입력창에 들어갑니다. 글과 그림을 함께 선택하면 그림도 첨부됩니다. ([아래 주의 사항](#선택한-텍스트-가져오기에-대해) 참고)
- **로그인 시 자동 실행** (설정에서 끌 수 있음)

## 필요한 것

### WebView2 런타임 (Windows)

팝써치는 화면을 그리는 데 Microsoft **WebView2 런타임**을 씁니다.

- **Windows 11**: 기본 포함되어 있습니다.
- **Windows 10**: 대부분 Edge와 함께 이미 설치되어 있습니다. 다만 LTSC 판이나 Edge를 제거한 PC에는 없을 수 있습니다.
- **설치 여부 확인**: 앱을 실행했는데 창이 뜨지 않거나 WebView2 관련 오류가 나면 없는 것입니다. 이때는 [Microsoft WebView2 다운로드 페이지](https://developer.microsoft.com/microsoft-edge/webview2/)에서 **Evergreen Bootstrapper**를 받아 설치하세요.
- **설치 파일(`-setup.exe`) 사용 시**: WebView2가 없으면 설치 과정에서 자동으로 내려받습니다. 인터넷 연결이 필요합니다.

### CLI 방식을 쓸 때

- [Claude Code](https://docs.claude.com/en/docs/claude-code) CLI를 설치하고 한 번 로그인해 두어야 합니다.
  ```
  npm install -g @anthropic-ai/claude-code
  claude
  ```
  (`claude`를 처음 실행하면 로그인 안내가 나옵니다.)
- 로그인이 만료되면 팝써치 창의 [다시 로그인] 버튼으로 브라우저 로그인을 할 수 있습니다.
- 팝써치는 `PATH`에서 `claude.exe`를 찾습니다. npm으로 설치했다면 자동으로 찾습니다. 다른 곳에 있다면 환경 변수 `POPSEARCH_CLAUDE_BIN`에 `claude.exe`의 전체 경로를 지정하세요.
- **macOS**: 공식 설치 스크립트(`curl -fsSL https://claude.ai/install.sh | bash`)로 설치해도 됩니다. Finder·Dock·로그인 시 자동 실행으로 뜬 앱은 셸의 `PATH`를 물려받지 못하므로, 팝써치는 `PATH`에서 `claude`를 못 찾으면 `~/.local/bin`, `~/.claude/local`, `/opt/homebrew/bin`, `/usr/local/bin`을 차례로 찾습니다.
- 질문은 구독의 사용 한도에서 차감됩니다. Claude Code로 하는 다른 작업과 한도를 함께 씁니다.

### API 방식을 쓸 때

- [Claude 개발자 플랫폼](https://platform.claude.com)에서 API 키를 발급받고 크레딧을 충전하세요. 선불이며 최소 $5입니다.
- 팝써치 설정(`F5`)에서 공급자를 **API**로 바꾸고 키를 붙여넣은 뒤 `저장`을 누르세요.
- **웹 검색**을 켜면 API 방식은 검색 비용이 별도로 붙습니다. (CLI 방식은 Claude Code의 검색 도구를 쓰며 구독 사용량에서 차감됩니다.)

## 설치

둘 중 하나를 고르세요.

| 방식 | 파일 | 특징 |
|---|---|---|
| 설치 파일 | `PopSearch_<버전>_x64-setup.exe` | 내 계정에만 설치(관리자 권한 불필요). 시작 메뉴·제거 항목 생성 |
| 실행 파일만 | `popsearch.exe` | 설치 없이 실행. 고정된 폴더(예: `C:\Tools\PopSearch\`)에 두고 쓰세요 |

실행 파일만 쓸 때는 **처음 실행한 위치로 자동 실행이 등록**됩니다. 나중에 파일을 옮겼다면 옮긴 위치에서 한 번 실행한 뒤, 설정의 자동 실행을 껐다 켜서 경로를 다시 등록하세요.

실행하면 트레이(작업 표시줄 오른쪽 아래)에 아이콘이 생기고 창은 숨어 있습니다. 단축키로 여세요. 트레이 아이콘을 눌러도 열 수 있습니다. macOS는 [아래](#macos에서-빌드하기)를 참고하세요.

## 사용법

| 키 | 동작 |
|---|---|
| `Ctrl+Shift+Space` | 열기 / 숨기기 (설정에서 변경). macOS는 `Cmd+Shift+Space` |
| `Enter` | 질문 보내기 |
| `Shift+Enter` | 줄바꿈 |
| `Esc` | 열린 패널 닫기 → 답변 중이면 답변과 읽기 중지 → 읽어 주는 중이면 읽기만 중지 → 그 밖에는 대화 초기화 후 숨기기 |
| `F5` | 설정 |
| `Ctrl+H` | 히스토리 (macOS는 `Cmd+H`, 한국어 입력기에서도 동작) |
| `/s` `/o` `/h` (`/ㄴ` `/ㅐ` `/ㅗ`) + 공백 | 이번 질문만 Sonnet / Opus / Haiku |
| `Alt+↑` / `Alt+↓` | 이번 질문만 더 성능 좋은 모델 / 더 빠른 모델로 (Haiku ↔ Sonnet ↔ Opus) |
| `Alt+Enter` | 웹 검색 상태를 뒤집어서 보내기(켜져 있으면 끄고, 꺼져 있으면 켜고). 바뀐 상태는 그 대화에 계속 유지됩니다. 한글 조합 중에 눌러도 조합 중인 글자를 확정한 뒤 바로 보냅니다. macOS에서는 `Option+Enter` 또는 `Cmd+Enter`. macOS 한국어 입력기는 조합 중 `Option+Enter`를 한자 변환에 쓰므로 macOS에서는 `Cmd+Enter`를 권장 |

입력창 오른쪽의 모델 표시를 보면 다음 질문이 어느 모델로 가는지 알 수 있습니다.

### 선택한 텍스트 가져오기에 대해

1. 먼저 Windows 접근성 기능(UI Automation)으로 선택된 글을 직접 읽습니다. 이 단계에서는 **클립보드를 건드리지 않습니다.**
2. 그렇게 읽을 수 없는 앱이거나 그림을 함께 가져와야 할 때는, 앱이 `Ctrl+C`를 대신 눌러 복사합니다. 복사한 뒤 **원래 클립보드 내용으로 되돌립니다.** 클립보드 백업에 실패하면 아무 키도 보내지 않습니다.
3. 터미널과 코드 에디터에서는 `Ctrl+C`가 "실행 중지"나 "현재 줄 복사"로 동작할 수 있어서 2번을 하지 않습니다. 대상은 Windows Terminal, 명령 프롬프트, PowerShell, Git Bash, VS Code, Cursor, JetBrains 계열 등이며, 목록은 `src-tauri/src/selection.rs`에 있습니다.
4. 섞인 선택에 포함된 웹 이미지는 이미지 주소에서 내려받아 첨부합니다. 첨부된 것은 보내기 전에 ✕로 뺄 수 있습니다.

**macOS**에서는 1·3번 없이, 앱이 `Cmd+C`를 대신 눌러 복사한 텍스트만 가져옵니다(그림은 가져오지 않음). 입력기(한글/영어)와 상관없이 C 키 자체를 보내고, 팝써치가 이미 앞에 나와 있으면 복사하지 않습니다. 원래 클립보드 내용은 되돌리지 않습니다.

이 기능이 필요 없다면 설정에서 `단축키로 열 때 선택한 텍스트 가져오기`를 끄세요.

## 데이터와 개인정보

| 항목 | 저장 위치 |
|---|---|
| 설정 | `%APPDATA%\com.popsearch.app\settings.json` (macOS: `~/Library/Application Support/com.popsearch.app/settings.json`) |
| 히스토리 | `%APPDATA%\com.popsearch.app\history.db` (SQLite) (macOS: `~/Library/Application Support/com.popsearch.app/history.db`) |
| API 키 | Windows 자격 증명 관리자 (`PopSearch` 항목), macOS는 키체인. 파일로 저장하지 않습니다 |

- 질문, 첨부 파일, 이어서 묻기용 이전 대화는 선택한 방식에 따라 Anthropic으로 전송됩니다. CLI 방식은 Claude Code를 거치고, API 방식은 Anthropic API로 바로 갑니다.
- 말로 읽어주기는 기본으로 기기의 시스템 음성을 씁니다. 웹 버전에서 Azure나 Google 목소리를 고르면 소리로 읽을 글이 Microsoft나 Google로 전송됩니다.
- 히스토리에는 이미지 축소본과 첨부 파일 이름만 저장되고, 파일 내용은 저장되지 않습니다.
- 앱을 지워도 위 데이터는 남습니다. 완전히 지우려면 `%APPDATA%\com.popsearch.app` 폴더와 자격 증명 관리자의 `PopSearch` 항목을 삭제하세요. macOS는 `~/Library/Application Support/com.popsearch.app` 폴더, 키체인 접근의 `PopSearch` 항목, 자동 실행 항목 `~/Library/LaunchAgents/PopSearch.plist`를 삭제하세요.

## 알려진 제한

- **macOS**: Apple 개발자 서명·공증이 없어서, 다른 맥에서 처음 열 때 막힐 수 있습니다([아래](#다른-맥에서-쓰기) 참고). 선택 텍스트는 `Cmd+C`로만 가져오고 클립보드를 되돌리지 않으며, 그림은 가져오지 않습니다. Apple Silicon 전용이며 Intel 맥은 지원하지 않습니다.
- **워드·엑셀 등**: 텍스트와 표만 전달합니다. 문서 속 그림, 차트, 서식은 빠집니다.
- **CLI 방식**: 모델마다 별도 프로세스를 쓰므로, 처음 쓰는 모델은 첫 응답이 1~2초 늦습니다.
- **기록에서 이어서 묻기**: 이전 대화를 텍스트로 함께 보내므로, 이전 대화의 이미지는 "(이미지 첨부됨)"이라는 표시로만 전달됩니다.

## 소스에서 빌드하기

필요한 것: Node.js 20 이상, Rust(stable, MSVC), Visual Studio 2022 Build Tools(C++ 워크로드), WebView2 런타임.

```
npm install
npm run tauri dev      # 개발 모드 (코드 수정 시 자동 반영)
npm run tauri build    # 설치 파일 생성 → src-tauri/target/release/bundle/nsis/
```

- 테스트: `cargo test --manifest-path src-tauri/Cargo.toml`
- 개발 모드에서는 자동 실행 설정이 OS에 적용되지 않습니다(설치본·릴리스 빌드에서만 적용).
- 설계 문서는 [SPEC.md](SPEC.md), 작업 기록은 [orders/](orders/)에 있습니다.

### macOS에서 빌드하기

필요한 것: Node.js 20 이상, Rust(stable), Xcode 명령줄 도구(`xcode-select --install`).

```
npm install
npm run tauri build -- --bundles app   # → src-tauri/target/release/bundle/macos/PopSearch.app
```

- 만든 `PopSearch.app`을 `/Applications`(응용 프로그램)로 옮긴 뒤 실행하세요. 처음 실행할 때 로그인 시 자동 실행이 `~/Library/LaunchAgents/PopSearch.plist`로 등록되므로, 시스템 설정의 "로그인 시 열기"에 따로 추가하지 마세요(두 번 실행됨).
- 메뉴 막대(화면 오른쪽 위)에 아이콘이 생기고 창은 숨어 있습니다. `Cmd+Shift+Space`로 여세요.
- API 키를 저장한 뒤 처음 열 때 키체인 접근 확인 창이 뜨면 맥 로그인 암호를 넣고 **항상 허용**을 누르세요. 개발 모드(`npm run tauri dev`)에서는 다시 빌드할 때마다 다시 묻습니다.
- 다시 빌드했다면 `/Applications`의 앱을 새 앱으로 바꿔 넣으면 됩니다.
- `npm install` 뒤 프론트 빌드가 `@rolldown/binding-darwin-arm64`를 못 찾는다며 실패하면, `node_modules`를 지우고 `npm install`을 다시 실행하세요(npm 선택적 의존성 문제).

#### 다른 맥에서 쓰기

빌드한 `PopSearch.app`을 다른 Apple Silicon 맥의 `/Applications`로 복사해서 쓸 수 있습니다.

- AirDrop·메신저·웹 다운로드로 옮기면 처음 열 때 "확인되지 않은 개발자"라며 막힙니다(USB 등으로 복사하면 대개 막히지 않습니다). 둘 중 하나로 허용하면 이후로는 그냥 실행됩니다.
  - 한 번 열어 본 뒤 **시스템 설정 → 개인정보 보호 및 보안** 아래쪽의 **그래도 열기**를 누릅니다. (macOS 15부터는 우클릭 → 열기로는 풀리지 않습니다.)
  - 또는 터미널에서 `xattr -dr com.apple.quarantine /Applications/PopSearch.app`
- CLI 방식을 쓰려면 그 맥에도 Claude Code를 설치하고 로그인해 두세요. API 방식은 설정에 키를 넣으면 됩니다.
- 자동 실행은 그 맥에서 처음 실행할 때 등록됩니다.

## 라이선스

누구나 무료로 쓸 수 있습니다. 개인용도 업무용도 되고, 내가 쓰려고 고쳐도 됩니다. 팔거나, 다른 곳에 다시 올리거나, 팝써치의 이름과 아이콘을 다른 제품에 쓰는 것은 허락이 필요합니다. 자세한 조건은 [LICENSE](LICENSE)에 있습니다.

팝써치에 들어 있는 오픈소스와 각 라이선스는 [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)에 있습니다. 팝써치는 Anthropic이 만들거나 보증하는 제품이 아닙니다.

웹 버전이 쓰는 Claude Code는 팝써치의 일부가 아니라 Anthropic의 소프트웨어이며 [Anthropic의 약관](https://code.claude.com/docs/en/legal-and-compliance)을 따릅니다. 쓰려면 본인의 Claude 계정이 필요합니다. 2026년 12월 30일까지 만든 Docker 이미지에는 고치지 않은 Claude Code가 들어 있고, 그 뒤에 만든 이미지는 처음 켤 때 Anthropic이 올린 것을 내려받습니다.
