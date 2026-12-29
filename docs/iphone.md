# 아이폰에서 쓰기 (NAS 웹 버전)

앱과 NAS의 주인이 처음 설치할 때 보는 안내입니다. SSH는 익숙하고 Cloudflare Tunnel/Access는 처음이라고 가정합니다.

본문의 `<주소>`(예: `search.<내 도메인>`), `<내 이메일>`, `<계정>`, `<NAS주소>`는 본인 값으로 바꿔 넣으세요.

## 1. 무엇을 얻게 되나

- 아이폰 동작 버튼을 누르면 Safari에서 팝써치 화면이 열립니다. 하던 대화가 이어서 보이고, 말하거나 입력해서 묻습니다.
- NAS(Docker)에서 팝써치 서버와 `cloudflared`가 돕니다. NAS의 포트는 열지 않습니다.
- 밖에서는 Cloudflare Access를 통과한 본인만 접속할 수 있습니다.
- 질문은 CLI(Claude 구독) 또는 API(충전 금액) 방식으로 답합니다. 둘 중 하나만 있어도 됩니다.
- 기록은 NAS에 따로 쌓입니다. 데스크톱 팝써치의 기록과 합쳐지지 않습니다.

## 2. 준비

**CLI(구독) 방식**: 맥에서 아래 명령을 실행해 로그인하고, 마지막에 나오는 토큰을 복사해 둡니다.

```bash
claude setup-token
```

**API 방식(선택)**: Anthropic Console에서 API 키를 만듭니다.

토큰과 키는 NAS의 `.env` 파일에만 넣습니다. 메신저나 저장소에 올리지 마세요.

## 3. Cloudflare

Cloudflare 대시보드의 메뉴 이름은 아래 설명과 다를 수 있습니다. 비슷한 이름을 찾으세요.

**순서를 지키세요. Access 애플리케이션을 먼저 만든 다음에 공개 호스트 이름(public hostname)을 연결합니다.** 거꾸로 하면 인증 없이 주소가 열리는 시간이 생깁니다.

### 3-1. 터널 만들기

1. Zero Trust를 처음 쓰면 Zero Trust 대시보드에서 팀 이름과 요금제(Free) 설정을 먼저 합니다.
2. Cloudflare 대시보드의 **Networking → Tunnels → Create a tunnel**에서 **Cloudflared**를 고르고 이름(예: `popsearch`)을 정합니다.
3. 설치 명령이 나오면 실행하지 말고, 명령 안의 토큰(`eyJ...`로 시작하는 긴 문자열)만 복사합니다. 이것이 `TUNNEL_TOKEN`입니다.
4. 공개 호스트 이름 연결(Published application) 단계는 3-2를 마친 뒤에 합니다.

### 3-2. Access 애플리케이션 만들기

1. **Zero Trust → Access controls → Applications**에서 애플리케이션을 추가하고 **Self-hosted**를 고릅니다.
2. Public hostname에 `<주소>`를 넣습니다. 기존 DNS 레코드(DDNS 등)가 쓰지 않는 새 서브도메인을 고르세요.
3. 세션 기간(Session Duration)을 **1 month**로 합니다.
4. 정책을 추가합니다. Action **Allow**, Include **Emails**, 값은 `<내 이메일>` 하나만 넣습니다.
5. 저장합니다.

서버에 넣을 값 두 가지를 확인합니다.

- **팀 도메인**: Zero Trust **Settings**의 Team domain 항목. `<팀이름>.cloudflareaccess.com` 형태입니다. → `CF_ACCESS_TEAM_DOMAIN`
- **AUD 태그**: 방금 만든 애플리케이션의 설정 화면(Overview 또는 Additional settings)의 **Application Audience (AUD) Tag**. → `CF_ACCESS_AUD`

### 3-3. 공개 호스트 이름 연결

**Networking → Tunnels**에서 만든 터널을 열고 **Routes → Add route → Published application**을 고릅니다.

| 항목 | 값 |
|---|---|
| Subdomain / Domain | 3-2에서 넣은 `<주소>`와 똑같이 |
| Service Type | `HTTP` |
| URL | `popsearch:8080` |

같은 화면의 추가 설정(Additional application settings)에서 **Protect with Access**를 켜고 팀 이름(팀 도메인에서 `.cloudflareaccess.com` 앞부분)과 3-2의 AUD 태그를 넣습니다. 그러면 서버가 검사하기 전에 `cloudflared`가 한 번 더 확인합니다.

## 4. NAS

Container Manager(Docker)가 설치돼 있고 SSH가 켜져 있어야 합니다.

### 4-1. 소스 복사

NAS에는 `compose.yaml`과 `.env.example` 두 파일만 있으면 됩니다. NAS에 SSH로 접속해서 실행합니다.

```bash
mkdir -p /volume1/docker/popsearch
cd /volume1/docker/popsearch
curl -fsSLO https://raw.githubusercontent.com/oktoya/popsearch/main/compose.yaml
curl -fsSLO https://raw.githubusercontent.com/oktoya/popsearch/main/.env.example
```

`popsearch` 폴더에는 `compose.yaml`, `.env.example`, `.env`만 있으면 됩니다. 전에 그 폴더에 복사해 둔 소스 파일은 지워도 됩니다.

NAS에서 소스로 직접 빌드하려면 소스를 별도 폴더에 복사합니다. 맥의 팝써치 저장소 폴더에서 실행합니다. **커밋한 내용만** 복사됩니다.

```bash
git archive HEAD | ssh <계정>@<NAS주소> 'mkdir -p /volume1/docker/popsearch-src && tar x -C /volume1/docker/popsearch-src'
```

NAS에 SSH로 접속해 그 폴더에서 `local` 태그로 빌드합니다.

```bash
cd /volume1/docker/popsearch-src
sudo docker build -t ghcr.io/oktoya/popsearch:local .
```

그다음 `popsearch` 폴더의 `.env`에 `POPSEARCH_TAG=local`과 `POPSEARCH_PULL_POLICY=never`를 넣고(4-2) 적용합니다.

```bash
cd /volume1/docker/popsearch
sudo docker compose up -d
```

`POPSEARCH_PULL_POLICY=never`가 없으면 GHCR에 `local` 태그가 없어 실행이 실패합니다. `local`로 고정한 동안에는 업데이트 버튼이 GHCR에서 새 이미지를 받지 않습니다. `POPSEARCH_TAG`와 `POPSEARCH_PULL_POLICY`를 비우면 `latest`로 돌아옵니다.

NAS가 로그인 없이 이미지를 받으려면 GHCR 패키지가 공개(Public)여야 합니다. 처음 한 번 패키지 페이지(GitHub 프로필 > **Packages** > `popsearch` > **Package settings**)에서 visibility를 **Public**으로 바꿉니다. 비공개로 두려면 `read:packages` 권한 토큰으로 `sudo docker login ghcr.io`를 합니다.

### 4-2. `.env` 채우기

NAS에 SSH로 접속해서 실행합니다.

```bash
cd /volume1/docker/popsearch
cp .env.example .env
chmod 600 .env
vi .env
```

`CF_ACCESS_TEAM_DOMAIN`(`https://` 없이), `CF_ACCESS_AUD`, `TUNNEL_TOKEN`은 꼭 넣습니다. `CLAUDE_CODE_OAUTH_TOKEN`과 `POPSEARCH_API_KEY`는 쓰는 쪽만 넣고 나머지는 비워 둡니다.

### 4-3. 실행과 로그 확인

```bash
sudo docker compose pull
sudo docker compose up -d
sudo docker compose ps
sudo docker compose logs --tail=50 popsearch cloudflared updater
```

- 이미지는 GitHub Actions가 빌드해 두므로 내려받기만 합니다. NAS에서 직접 빌드하는 방법은 4-1에 있습니다.
- `popsearch` 로그에 `listening on 0.0.0.0:8080`이 보이고 상태가 `healthy`가 된 뒤 `cloudflared`가 시작됩니다.
- CLI 방식을 쓴다면 토큰이 되는지 확인합니다(구독 사용량을 조금 씁니다).

```bash
sudo docker compose exec popsearch claude -p "안녕" --model haiku
```

### 4-4. Container Manager 프로젝트로 관리 (선택)

DSM의 **Container Manager > 프로젝트 > 생성**에서 만듭니다.

- 프로젝트 이름: `popsearch` (반드시 이 이름이어야 같은 볼륨을 씁니다)
- 경로: `/volume1/docker/popsearch`
- 원본: 기존 compose 파일 사용

화면은 `compose.yaml`을 그대로 인식합니다. 폴더에 `compose.yaml`과 `docker-compose.yml`이 둘 다 있으면 `docker-compose.yml`을 지웁니다.

`compose.yaml`을 인식하지 못하고 `docker-compose.yml`만 받는 화면이라면 그때만 파일을 복사합니다.

```bash
cd /volume1/docker/popsearch
cp compose.yaml docker-compose.yml
```

업데이트 도우미는 두 파일 이름을 모두 처리합니다. 이렇게 복사해서 쓸 때는 두 파일의 내용을 똑같이 유지하세요. 업데이트하려고 `compose.yaml`을 다시 내려받았다면 `docker-compose.yml`에도 덮어씁니다.

SSH에서 이미 실행한 설치라면 먼저 `sudo docker compose down`으로 내린 다음 프로젝트를 만듭니다. `-v`는 절대 붙이지 마세요. 기록은 볼륨 `popsearch_popsearch-data`에 남습니다.

그 뒤에는 프로젝트 화면에서 시작·중지하고 로그를 봅니다. 업데이트 버튼은 그대로 동작합니다. 프로젝트의 빌드 버튼은 이제 NAS에서 빌드하지 않고 이미지를 내려받기만 합니다. `compose.yaml`의 `pull_policy` 덕분에 프로젝트의 빌드·시작 버튼은 GHCR의 최신 이미지를 확인해 받습니다.

## 5. 아이폰

### 5-1. 한 번 로그인

Safari에서 `https://<주소>`를 열고 `<내 이메일>`로 로그인합니다. 화면이 뜨면 질문을 하나 해 봅니다. API 방식만 쓴다면 설정 화면(왼쪽으로 두 번 밀기)에서 공급자를 **API**로 바꾸세요.

### 5-2. 단축어 만들기

Safari에 팝써치 탭이 이미 있으면 그 탭으로 돌아가고, 없을 때만 새 탭을 여는 단축어를 만듭니다. 그래야 버튼을 누를 때마다 탭이 쌓이지 않습니다.

**단축어** 앱에서 새 단축어를 만들고, 입력창에 이렇게 적으면 단축어 앱이 알아서 만들어 줍니다.

> 사파리에 '<주소>' url을 포함하는 기존탭이 있으면 그 탭으로 전환하고 없으면 새탭으로 열어줘

`<주소>`에는 `https://` 없이 주소만 넣습니다(예: `search.<내 도메인>`). 만들어진 단축어는 대략 이런 모양입니다. 직접 만들 때도 이렇게 넣으면 됩니다.

```
탭 찾기 (URL이 <주소>를 포함, 1개)
만약 탭 값이 있음
    탭 전환 (탭)
그렇지 않으면
    URL 열기 (https://<주소>/)
만약 끝
```

새 탭을 여는 주소는 반드시 `https://`여야 합니다. `http://`로는 화면이 동작하지 않습니다. 처음 실행할 때 Safari 접근을 물으면 허용합니다.

간단히 **URL 열기** 동작 하나(`https://<주소>/`)만 넣어도 동작합니다. 다만 그러면 누를 때마다 새 탭이 생기므로, Safari 설정 > 탭 > **탭 닫기**를 "하루 후"로 두는 것을 권합니다.

### 5-3. 동작 버튼에 지정

**설정 > 동작 버튼 > 단축어**에서 방금 만든 단축어를 고릅니다.

버튼을 누르면 이렇게 보입니다.

- 마지막으로 묻고 답한 지 1시간이 안 됐으면 그 대화가 보이고 이어서 물을 수 있습니다. 답이 나오는 중에 화면을 떠났다면 이어서 나옵니다.
- 1시간이 지났거나 새 대화를 시작한 뒤라면 빈 화면입니다.
- 관계없는 질문을 하려면 새 대화(연필이 있는 네모) 버튼을 먼저 누릅니다. 이전 대화는 기록에 남습니다.
- 마이크 버튼이나 입력창을 눌러 묻습니다. Safari는 페이지가 스스로 키보드나 마이크를 켜지 못하게 하므로 한 번은 눌러야 합니다.

#### 질문이 담긴 링크 (선택)

`https://<주소>/#q=<URL 인코딩한 질문>`을 열면 새 대화를 시작해 그 질문을 바로 보냅니다. 단축어에서 **텍스트 받아쓰기**나 **입력 요청** 뒤에 **URL 인코딩**, **URL 열기**를 이어 만들 수 있습니다. 옵션은 주소 끝에 덧붙입니다.

| 옵션 | 뜻 |
|---|---|
| `&web=1` | 이 질문을 웹 검색으로 보냄 |
| `&m=h` / `&m=s` / `&m=o` | 이 질문만 Haiku / Sonnet / Opus |

예: `https://<주소>/#q=<인코딩된 텍스트>&web=1&m=s`

#### 다른 앱에서 본 내용 묻기

iOS는 다른 앱에서 선택해 둔 글이나 이미지를 웹페이지가 저절로 가져가지 못하게 합니다. 그래서 복사한 뒤 붙여넣습니다.

1. 다른 앱에서 글이나 이미지를 **복사**합니다.
2. **동작 버튼**을 눌러 팝써치를 엽니다.
3. 입력창 오른쪽의 **붙여넣기 버튼**(클립보드 모양)을 누릅니다. 입력창에 글이 있으면 버튼이 보이지 않습니다.
4. iOS가 띄우는 **붙여넣기** 확인을 누릅니다.

글은 입력창에, 이미지는 첨부로 들어갑니다. 보내기 버튼을 누르기 전에는 아무것도 보내지 않으므로, 질문을 덧붙인 뒤 보내세요. 이미지를 넘겨주지 않는 앱도 있습니다.

### 5-4. 화면의 버튼

| 버튼 | 위치 | 하는 일 |
|---|---|---|
| 사진 (카메라 모양) | 입력창 왼쪽 | 사진 보관함에서 고르거나, 찍거나, 파일을 골라 첨부합니다(여러 장 가능, 최대 5개). 자동으로 보내지 않습니다. |
| 붙여넣기 (클립보드 모양) | 입력창 오른쪽, 새 대화 왼쪽 (입력창에 글이 없을 때) | 복사한 글은 입력창에, 이미지는 첨부로 넣습니다. iOS의 **붙여넣기** 확인을 한 번 눌러야 합니다. 자동으로 보내지 않습니다. |
| 마이크 | 입력창 오른쪽, 보내기 왼쪽 (항상) | 말한 내용을 입력창에 받아씁니다. 글이나 사진이 이미 있어도 됩니다(5-5). |
| 보내기 (테두리 있는 엔터 `⏎` 모양) | 오른쪽 끝 (항상) | 질문을 보냅니다. 글 없이 사진만 보낼 수도 있습니다. 글도 첨부도 없으면 흐리게 보이고 눌리지 않습니다. |
| 연필이 있는 네모 | 입력창 오른쪽 (마이크 왼쪽) | 새 대화. 같은 화면에서 비우고, 이전 대화는 기록에 남습니다. |
| 모델 이름 | 아랫줄 왼쪽 | 다음 질문에 쓸 모델을 보여 줍니다. 누를 때마다 Haiku → Sonnet → Opus 순서로 바뀝니다. |
| 웹 검색 (지구본) | 아랫줄 오른쪽 | 다음 질문부터 웹 검색을 켜거나 끕니다. 켜지면 파랗게 표시됩니다. 답이 나오는 중에도 누를 수 있습니다. |
| 점 3개 | 아랫줄 가운데 | 지금 보는 화면(대화·기록·설정)을 채운 점으로 보여 줍니다. 누르면 그 화면으로 갑니다(좌우로 미는 것과 같습니다). |

PC 브라우저(맥북 등)에서 카메라가 있으면 사진 버튼이 **카메라로 찍기** / **사진 고르기** 메뉴를 열고, 처음 찍을 때는 브라우저의 카메라 권한을 허용해야 합니다.

키보드의 엔터(return) 키는 줄바꿈이고, 질문은 보내기 버튼으로 보냅니다(외장 키보드를 연결해도 같습니다).

모델 버튼으로 바꾼 모델은 그 대화 동안 유지되고(새 탭에서는 마지막 질문의 모델을 따라갑니다), 새 대화를 시작하면 설정의 기본 모델로 돌아갑니다.

웹 검색 버튼으로 바꾼 상태는 그 대화 동안 유지되고(동작 버튼으로 새 탭을 열어도 마지막 질문을 따라갑니다), 새 대화를 시작하면 설정의 웹 검색 값으로 돌아갑니다.

기록과 설정은 입력 막대 아래를 좌우로 밀어서 엽니다. 화면 맨 가장자리는 Safari가 앞·뒤 페이지 이동에 쓰므로, 조금 안쪽에서 밀기 시작하세요.

| 동작 | 결과 |
|---|---|
| 왼쪽으로 한 번 밀기 | 기록 |
| 왼쪽으로 한 번 더 밀기 | 설정 |
| 오른쪽으로 밀기 | 이전 화면으로 돌아가기 (설정에서는 기록 목록, 열어 본 기록에서는 목록) |

코드 블록이나 넓은 표 위에서 밀면 화면이 넘어가지 않고 그 내용이 좌우로 움직입니다. 설정 화면에서 질문을 보내면 대화 화면으로 돌아옵니다.

답이 나오는 중에 새 대화를 시작하면, 그때까지 받은 답이 "중단된 답변" 표시와 함께 기록에 남습니다.

### 5-5. 화면의 마이크 버튼

화면에서 이어서 물을 때는 입력창 오른쪽의 마이크 버튼을 씁니다.

1. 마이크 버튼을 누릅니다. 버튼이 흐리게 보이는 동안은 마이크를 켜는 중입니다(다시 누르면 취소).
2. 버튼이 **깜박이기 시작하면** 말합니다. 아이폰에서는 처음 한 번은 1초쯤, 그 뒤에는 0.5초가 안 걸립니다.
3. 말을 잠시 멈춰도 마이크가 켜진 채로 계속 듣습니다. 다시 눌러 멈추거나, 8초 동안 말이 없으면 저절로 끝납니다.
4. 받아쓴 글자를 확인하고 보내기 버튼으로 보냅니다(자동으로 보내지 않습니다).

- 사진을 넣고 말로 질문할 수 있습니다. 입력창에 이미 글이 있으면 그 뒤에 이어 받아씁니다.
- Safari는 페이지를 새로 열면 마이크 권한을 다시 묻습니다. 묻지 않게 하려면 주소창의 페이지 메뉴 > **웹 사이트 설정 > 마이크**를 **허용**으로 바꿉니다. 음성 인식 권한을 물으면 허용하세요.
- iOS 설정에서 받아쓰기(설정 > 일반 > 키보드 > 받아쓰기 활성화)나 Siri가 켜져 있어야 합니다.
- 버튼이 보이지 않거나 동작하지 않으면 키보드의 마이크 키를 쓰세요.

### 5-6. 공유 메뉴에서 보내기 (자동 첨부)

다른 앱에서 **공유**를 눌러 보낸 이미지·글·주소(URL)·파일이 팝써치 입력창과 첨부에 저절로 들어가게 합니다. 붙여넣기 버튼을 누르지 않아도 됩니다. 단축어는 Safari의 로그인을 쓸 수 없으므로 Cloudflare Access의 **서비스 토큰**이 필요합니다.

#### 1) 서비스 토큰 만들기

1. **Zero Trust → Access controls → Service credentials**(Service Tokens)에서 토큰을 만듭니다.
2. 이름은 `popsearch-shortcut`, 기간은 만료 없음(Non-expiring) 또는 긴 기간으로 합니다.
3. **Client ID**와 **Client Secret**을 복사합니다. 한 번만 보여 줍니다. 단축어에만 넣고 다른 사람에게 보내지 마세요. 이 단축어를 공유하면 값도 함께 넘어갑니다.

#### 2) Access 정책 추가

**Access controls → Applications**에서 팝써치 애플리케이션을 열고 **Policies**에 정책을 추가합니다. Action은 **Service Auth**, Include 규칙은 **Service Token** = `popsearch-shortcut`입니다. 3-2에서 만든 **Allow** 정책은 그대로 둡니다.

#### 3) 단축어 만들기

5-2의 단축어와 따로 새 단축어를 하나 만듭니다(예: `팝써치로 보내기`). 이 단축어는 공유한 것을 서버에 그대로 올리기만 하고, 이미지인지 글인지 주소인지는 서버가 판단합니다. 그래서 단축어 안에 조건문이 필요 없습니다.

다 만들면 이런 모양이 됩니다.

```
공유 시트에서 [이미지 및 11개] 받기
단축어 입력의 각 항목 반복
    반복 항목에서 URL 가져오기
    https://<주소>/api/inbox 콘텐츠 가져오기   (POST, 헤더 4개, 본문 = 파일)
반복 종료
다음 조건에 맞는 탭 찾기 (URL이 '<주소>'를 포함, 제한 1)
조건문: 탭이 값을 가지고 있음 → 탭으로 전환 / 그렇지 않으면 → https://<주소> 열기
```

`<주소>`는 팝써치 주소입니다(예: `ask.example.com`). 아래 순서대로 만듭니다. 동작은 편집 화면 아래쪽 검색창에 이름을 쳐서 찾고, 눌러서 추가합니다.

**① 공유 시트에서 받기**

1. 단축어 앱 오른쪽 위 **+**로 새 단축어를 만들고, 위쪽 이름을 `팝써치로 보내기`로 바꿉니다.
2. 이름 옆 **ⓘ**(또는 아래 **ⓘ** 버튼)를 눌러 **공유 시트에서 보기**를 켭니다. 맨 위에 "**공유 시트**에서 … 받기" 동작이 생깁니다.
3. 그 동작의 파란 글자(받을 종류)를 눌러 이미지·텍스트·URL·Safari 웹 페이지·파일 등 전부 선택합니다. "입력 없음"이라고 되어 있으면 눌러서 **공유 시트**로 바꿉니다.

**② 항목마다 반복**

4. **각 항목 반복**(Repeat with Each)을 추가합니다. 대상이 **단축어 입력**인지 확인합니다. 아래에 "반복 종료"가 함께 생깁니다.

**③ 페이지 주소 꺼내기**

5. **입력에서 URL 가져오기**를 추가해 반복 안쪽으로 끌어 넣습니다. 이름이 비슷한 "URL", "URL 헤더 가져오기"가 아닙니다.
6. 파란 "입력" 글자를 눌러 **반복 항목**으로 바꿉니다. "**반복 항목**에서 URL 가져오기"가 됩니다.
   - Safari 주소창 메뉴에서 공유할 때 페이지 주소를 따로 보내기 위한 것입니다. 이미지처럼 주소가 없는 항목이면 비어 있어도 괜찮습니다.

**④ 서버로 올리기**

7. **URL 콘텐츠 가져오기**를 추가해 반복 안쪽, ③ 바로 아래에 둡니다. 파란 "URL" 칸에 `https://<주소>/api/inbox`를 입력합니다.
8. **>**(또는 "더 보기")를 눌러 펼치고, **방법**을 **POST**로 바꿉니다. **요청 본문** 항목은 POST로 바꿔야 나타납니다.
9. **헤더**에서 **새로운 헤더 추가**를 네 번 눌러 아래처럼 채웁니다.

   | 키 | 값 |
   |---|---|
   | `CF-Access-Client-Id` | 1)에서 복사한 Client ID |
   | `CF-Access-Client-Secret` | 1)에서 복사한 Client Secret |
   | `x-popsearch-client` | `shortcut` |
   | `x-popsearch-url` | 변수 **URL** (③의 결과) |

   - 마지막 값은 직접 치지 않습니다. 값 칸을 누르면 키보드 위에 변수 줄이 뜨고, 거기서 **URL**을 고르면 파란 알약 모양으로 들어갑니다.
   - 변수가 키 칸에 잘못 들어가면 키 칸을 지우고 `x-popsearch-url`로 다시 친 뒤 값 칸을 한 번 더 눌러 보세요.
10. **요청 본문**을 **파일**로 바꿉니다. 아래에 생긴 **파일** 칸을 눌러 변수 **반복 항목**을 넣습니다. 여기서도 키 칸에 들어가면 9와 같이 고칩니다.

**⑤ 팝써치 탭으로 넘어가기 (5-2와 같음)**

11. 반복 종료 아래에 **탭 찾기**를 추가합니다. 필터를 **URL** · **다음을 포함** · `<주소>`로 두고, 비어 있는 다른 필터(예: "이름 다음과 같음")는 지웁니다. **제한**을 켜고 1로 합니다.
12. **조건문**(If)을 추가해 조건을 **탭** · **값을 가지고 있음**으로 합니다.
    - 조건문 안쪽에 **탭으로 전환**(대상 = 탭)을 넣습니다.
    - **그렇지 않은 경우** 안쪽에 **URL 열기**(`https://<주소>`)를 넣습니다.

**처음 시험할 때**

- 실패하면 원인이 안 보이므로, 처음에는 ④ 바로 아래에 **콘텐츠 보기**(예전 이름 "결과 보기")를 넣어 둡니다. 공유했을 때 `"ok" : true`가 뜨면 성공입니다. 확인이 끝나면 지웁니다.
- Cloudflare 로그인 화면(HTML)이 뜨면 2)의 Service Auth 정책이 저장되지 않았거나 헤더의 Client ID·Secret이 틀린 것입니다.
- Client ID와 Secret은 헤더 칸에만 넣고, 단축어를 다른 사람에게 공유하지 마세요. 값도 함께 넘어갑니다. 화면을 캡처해 보낼 때도 가립니다.

#### 동작 방식

| 공유한 것 | 결과 |
|---|---|
| 사진·스크린샷·PDF·문서 파일 | 첨부 |
| 글 | 입력창 |
| 구글 이미지 결과를 길게 눌러 공유 | 서버가 그 이미지를 내려받아 첨부 |
| 이미지 주소 하나 | 서버가 내려받아 첨부 |
| 페이지 안의 링크를 길게 눌러 공유 | 그 링크 주소를 입력창에 |
| Safari 주소창 메뉴에서 공유 | 지금 페이지 주소를 입력창에(③의 `x-popsearch-url`로 보낸 주소, 없으면 페이지 안의 대표 주소) |

- 팝써치 화면이 보이면 글·주소는 입력창 끝에, 이미지·파일은 첨부로 들어갑니다. **자동으로 보내지 않으므로** 질문을 덧붙인 뒤 보내세요.
- 주소의 이미지를 8초 안에 받지 못하거나 20MB를 넘거나, 집 안 네트워크 주소이면 내려받지 않고 주소를 입력창에 넣습니다.
- 화면이 가져가지 않은 항목은 최대 10분, 5개까지 기다립니다(넘치면 오래된 것부터 버립니다).
- 원본은 화면이 가져갈 때까지 서버 메모리에만 있고 디스크에 저장하지 않습니다. 서버를 다시 시작하면 사라집니다.
- 받는 종류는 이미지(PNG·JPEG·GIF·WebP·HEIC·AVIF), PDF, 텍스트 파일, docx·xlsx·pptx·hwpx, 글과 주소입니다. 받지 못한 파일은 오류에 받은 형식이 나옵니다.
- 팝써치를 여러 곳(PC 브라우저 등)에 띄워 두면 먼저 보이는 화면이 가져갑니다.

## 6. 업데이트

웹 화면의 설정(왼쪽으로 두 번 밀기) 맨 아래 **서버 업데이트**에서 **업데이트** 버튼을 누릅니다. NAS가 새 이미지를 받아 `popsearch` 컨테이너만 새로 띄우고, 화면이 저절로 새로고침됩니다. 새 이미지가 없으면 "이미 최신입니다"가 보입니다. `.env`와 기록은 그대로 남습니다.

업데이트 버튼이 없던 때에 설치했다면 NAS에서 한 번만 `compose.yaml`을 다시 내려받고(4-1의 명령) 적용합니다.

```bash
cd /volume1/docker/popsearch
curl -fsSLO https://raw.githubusercontent.com/oktoya/popsearch/main/compose.yaml
sudo docker compose up -d
```

버튼을 쓸 수 없을 때는 NAS에서 직접 실행합니다.

```bash
cd /volume1/docker/popsearch
sudo docker compose pull
sudo docker compose up -d
```

- main에 푸시하면 4~5분 뒤 새 이미지가 올라옵니다. 저장소의 **Actions** 탭에 초록 체크가 뜬 뒤에 버튼을 누르세요. 그 전에 누르면 "이미 최신입니다"가 나옵니다. 문서만 바꾼 푸시처럼 웹 서버에 들어가는 파일이 바뀌지 않았으면 새 이미지가 만들어지지 않습니다.
- 업데이트되면 설정의 버전 옆 커밋 해시가 방금 푸시한 커밋으로 바뀝니다.
- 업데이트할 때 DSM이 `popsearch` 컨테이너가 "예기치 않게 종료되었다"는 알림을 보낼 수 있습니다. 컨테이너를 새로 만들면서 옛것을 멈춘 것이라 정상입니다.
- 버튼은 `popsearch`만 바꿉니다. `cloudflared`는 가끔 Container Manager에서 프로젝트를 빌드하거나 `sudo docker compose pull`을 실행해 최신으로 받습니다.
- 특정 버전으로 고정하거나 되돌리려면 `.env`의 `POPSEARCH_TAG`에 태그(예: GitHub 패키지 페이지의 `sha-xxxxxxx`)를 넣고 `sudo docker compose up -d`를 실행합니다.
- `compose.yaml` 자체가 바뀌었다면 먼저 4-1의 명령으로 다시 내려받습니다.

기록은 Docker 볼륨에 있습니다. `sudo docker compose down -v`는 볼륨까지 지우므로 쓰지 마세요.

## 7. 문제 해결

| 증상 | 원인과 해결 |
|---|---|
| 업데이트 버튼이 눌리지 않거나 "업데이트 도우미(updater)가 없습니다"가 나옴 | `compose.yaml`이 옛것입니다. 4-1의 명령으로 다시 내려받고 `sudo docker compose up -d`를 실행합니다(`docker-compose.yml`을 쓴다면 거기에도 덮어씁니다). `sudo docker compose logs updater`를 확인합니다. |
| 동작 버튼으로 열었더니 로그인 화면이 나옴 | Access 로그인이 만료됐습니다. 페이지를 한 번 열어 다시 로그인하세요. 이때 링크에 질문을 담아 열었다면 그 질문은 사라지므로 다시 질문합니다. |
| 말해도 글자가 나오지 않음 | 마이크 버튼을 눌러 멈추고 다시 시도합니다. 그래도 안 되면 키보드의 마이크 키를 씁니다. 계속 그러면 Safari를 완전히 종료한 뒤 다시 엽니다. |
| CLI 답변이 401 또는 로그인 오류 | 토큰이 틀렸거나 만료됐습니다. 맥에서 `claude setup-token`을 다시 실행해 `.env`의 `CLAUDE_CODE_OAUTH_TOKEN`을 바꾸고 `sudo docker compose up -d`를 실행합니다. |
| Claude Code 버전을 올린 뒤 `Illegal instruction` | 새 버전이 NAS의 CPU에서 돌지 않는 것입니다. 이미지의 Claude Code 버전은 `Dockerfile`의 `CLAUDE_CODE_VERSION` 기본값이며 GitHub Actions가 빌드합니다. 바로 복구하려면 `.env`의 `POPSEARCH_TAG`에 전에 잘 동작하던 `sha-xxxxxxx`(GitHub 패키지 페이지)를 넣고 `sudo docker compose up -d`를 실행합니다. 근본적으로 고치려면 `Dockerfile`의 기본값을 2.1.358로 되돌려 푸시하고, 새 이미지가 빌드된 뒤 `POPSEARCH_TAG`를 비우고 업데이트 버튼을 누릅니다. |
| 공유 단축어가 403 또는 HTML 로그인 화면을 받음 | 서비스 토큰 헤더(`CF-Access-Client-Id`, `CF-Access-Client-Secret`)의 이름과 값, Access 애플리케이션의 **Service Auth** 정책, `x-popsearch-client` 헤더를 확인합니다(5-6). |
| 공유 단축어에 "지원하지 않는 파일 형식입니다 (…)"가 나옴 | 괄호 안이 서버가 받은 형식과 확장자입니다. 받는 종류(5-6)인지, 단축어의 요청 본문이 **파일** = **반복 항목**인지 확인합니다. |
| 서버가 403을 돌려줌 | `CF_ACCESS_TEAM_DOMAIN` 또는 `CF_ACCESS_AUD`가 Access 애플리케이션과 다릅니다. 팀 도메인에 `https://`나 `/`가 붙지 않았는지도 확인하고, 고친 뒤 `sudo docker compose up -d`를 실행합니다. |
| `popsearch`가 계속 다시 시작됨 | `sudo docker compose logs popsearch`를 확인합니다. `CF_ACCESS_TEAM_DOMAIN and CF_ACCESS_AUD must both be set`이면 `.env`의 두 값이 비어 있는 것입니다. |
| API 답변은 Safari를 벗어나면 멈추는데 CLI 답변은 이어짐 | 정상 동작입니다. CLI 답변은 서버가 받아 두었다가 돌아오면 이어서 보여 주고, API 답변은 브라우저가 직접 받는 흐름이라 끊기면 멈춥니다. 긴 답이 필요하면 화면을 켜 두거나 CLI 방식을 쓰세요. |
| 첫 답변이 느리거나 NAS의 메모리를 많이 씀 | 기본값(`POPSEARCH_CLI_IDLE_MINUTES=0`)은 CLI를 계속 켜 두어 빠른 대신 메모리를 씁니다. 숫자(분)를 넣으면 그 시간 동안 안 쓸 때 끄고, 다음 첫 답변은 느려집니다. `.env`를 고친 뒤 `sudo docker compose up -d`를 실행하고, 메모리는 `sudo docker stats`로 확인합니다. |
