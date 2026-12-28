# pull_policy + 웹 버튼 빠른 연속 탭
Power: full

## 요약
- `compose.yaml`의 popsearch에 `pull_policy: always`: Container Manager의 빌드·시작 버튼도 GHCR 최신 이미지를 확인해 받는다(같은 이름의 옛 로컬 이미지를 계속 쓰던 문제).
- 웹 버전에서 모델 버튼을 빠르게 연속으로 탭하면 브라우저가 "두 번 탭 확대"로 해석해 탭을 삼켜 순서대로 바뀌지 않음(Firefox 모바일 보기에서 확인). 웹의 버튼들에 `touch-action: manipulation`을 줘서 탭마다 click이 오게 한다.
- 문서(iphone.md 4-4, SPEC) 한 줄씩 동기화.

## Order 1
1. `compose.yaml`, service `popsearch`: add `pull_policy: always` right after the `image:` line, with a short Korean comment. The comment says that `up`, including the Container Manager project's build and start buttons, always checks GHCR for a newer `latest`. That stops an old local image with the same name from being reused. Keep everything else unchanged, including the updater script and the `local` tag comments.
   - Check the interaction with `POPSEARCH_TAG=local`: with `pull_policy: always`, `up` fails because `:local` is not on GHCR. Handle this one of two ways:
     - (a) Change the pull policy to `${POPSEARCH_PULL_POLICY:-always}` and document that a local build sets `POPSEARCH_PULL_POLICY=never` together with `POPSEARCH_TAG=local`, if compose accepts interpolation in `pull_policy`.
     - (b) Otherwise document that the local-build path must remove the line.
     Prefer (a). Update the compose comments, the 4-1 local-build steps in `docs/iphone.md`, and `.env.example` (an optional commented `POPSEARCH_PULL_POLICY` line).
2. `src/styles.css`: add a rule `html.web button { touch-action: manipulation; }`. Place it near the other `html.web` rules, with a short comment: rapid taps must each be a click, not a double-tap zoom. Check that no existing rule gives web buttons a conflicting `touch-action`. The history drag sets `touch-action: none` on `.history-item.dragging`, which is not a button, so it is fine.
3. `docs/iphone.md` 4-4: one sentence saying the project's build and start buttons fetch the newest image (pull_policy). `SPEC.md` web version section: mention `pull_policy: always` (and the local override if added).

Constraints:
- Never rewrite or regenerate a whole file. Edit only what is described.
- compose.yaml must parse as YAML. `npm run build:web` must pass.
- When done, list the files you changed.

## Review 1
PASS. `pull_policy: ${POPSEARCH_PULL_POLICY:-always}` follows option (a), and the local-build docs are updated. `html.web button { touch-action: manipulation; }` is added. `build:web` passes. Still to check on the NAS: whether the Container Manager build button runs `up`, so that the policy applies.

## 1단계 직접 수정 (문구)
- docs/iphone.md section 6: added notes to wait for Actions, the commit hash check, the DSM "unexpected stop" mail, and that cloudflared is not updated by the button.
- README.md: one sentence saying that updates are one button (pointing to docs section 6).
