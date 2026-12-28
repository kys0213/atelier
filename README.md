# atelier

> **In English:** atelier is a Rust command-line tool, together with the skills, hooks and rules it supports, that helps coding agents follow a consistent workflow from design to merged pull request. This repository was split from [kys-claude-plugin](https://github.com/kys0213/kys-claude-plugin) and has no stable release yet: release candidates are on the [Releases](https://github.com/kys0213/atelier/releases) page, while the Claude Code plugin is still distributed from the former repository. The documentation is in Korean.

atelier는 코딩 에이전트가 설계 합의부터 구현, 리뷰, PR 병합까지 같은 기준으로 일하게 돕는 도구예요. 결정적인 판정과 변환은 Rust CLI 가 하고, 판단이 필요한 일은 스킬과 규칙이 안내해요.

## 지금 상태

- 이 저장소는 `kys-claude-plugin` 에서 atelier 만 분리한 것이에요. 이력과 `atelier/v*` 태그를 유지했어요.
- 정식 릴리즈는 아직 없어요. rc 는 [Releases](https://github.com/kys0213/atelier/releases) 에 있어요.
- Claude Code 플러그인은 아직 옛 저장소에서 배포해요. 플러그인을 쓰려면 Claude Code 에서 아래 두 명령을 실행해요.

```
/plugin marketplace add kys0213/kys-claude-plugin
/plugin install atelier@kys-claude-plugin
```

- `assets/` 를 플러그인으로 바로 설치하지 마세요. CLI 를 설치하는 스크립트(`assets/scripts/ensure-binary.sh`)가 옛 배치를 전제로 해서 여기서는 동작하지 않아요.

## 설치

> 정식 릴리즈는 아직 없어요. 아래 명령은 첫 정식 버전인 1.0.0 을 공개한 뒤부터 동작해요. 그전에는 Releases 의 rc 노트에 있는 설치 명령을 쓰거나 소스에서 빌드하세요.

macOS arm64 와 Linux x86_64 에서 `~/.local/bin/atelier` 에 설치해요. 브랜치를 보호하는 guard 를 쓰려면 git 2.22 이상이 필요해요. 더 낮으면 guard 가 편집을 막아요.

1. atelier 플러그인을 쓰고 있으면 먼저 0.68.1 이상으로 갱신해요. 더 낮은 플러그인은 새 CLI 를 옛 버전으로 덮어쓸 수 있어요.

   ```bash
   claude plugin update atelier@kys-claude-plugin
   ```

2. CLI 를 설치해요. 업데이트도 같은 명령이에요. 설치된 것이 같거나 높으면 바꾸지 않아요.

   ```bash
   curl -fsSL https://github.com/kys0213/atelier/releases/latest/download/install.sh | sh
   ```

- **버전 지정과 되돌리기**: 버전을 붙이면 지금보다 낮아도 그 버전으로 바꿔요.

  ```bash
  curl -fsSL https://github.com/kys0213/atelier/releases/latest/download/install.sh | sh -s -- 1.0.0
  ```

- **CI 처럼 종료 코드에 기대는 곳**: 위 명령은 내려받기에 실패해도 0 으로 끝나요. 아래 명령은 내려받기나 설치가 실패하면 0 이 아닌 값으로 끝나고, 임시 파일을 만들지 않아요. 버전은 끝의 `sh` 를 `sh -s -- 1.0.0` 으로 바꿔 지정해요. 본문이 빈 200 응답을 받으면 설치하지 않고도 0 으로 끝나니, 다음 단계에서 `atelier --version` 을 불러 확인하세요.

  ```bash
  (script=$(curl -fsSL https://github.com/kys0213/atelier/releases/latest/download/install.sh) && printf '%s\n' "$script" | sh)
  ```

- **GitHub Actions 의 container job**: root 로 돌지만 `HOME` 이 root 의 폴더가 아니라서 설치를 거부해요. 명령의 `sh` 를 `HOME=/root sh` 로 바꾸면 `/root/.local/bin/atelier` 에 설치해요. 설치 뒤에 나오는 PATH 안내는 이 job 에 맞지 않으니, 대신 설치한 단계에서 아래 명령을 실행하세요. 다음 단계부터 `atelier` 를 찾아요. 실제 container job 에서 설치해 보지는 않았어요.

  ```bash
  echo /root/.local/bin >> "$GITHUB_PATH"
  ```

- **proxy**: `install.sh` 는 `~/.curlrc` 를 읽지 않아요. proxy 는 `HTTPS_PROXY` 환경 변수로 지정하세요.
- **파일 잠금을 지원하지 않는 파일 시스템**: 일부 네트워크 드라이브처럼 잠글 수 없는 곳에 홈 폴더가 있으면 `atelier config set` 처럼 `~/.atelier` 에 쓰는 명령이 저장하지 않고 오류로 끝나요.
- **Orca 자동화 (선택)**: Orca 를 쓰면 `atelier ade plugin install --orca` 로 새 이슈와 점검 고장을 확인하는 자동화 두 개를 등록할 수 있어요. 바꿀 것을 보여 주고 확인받은 뒤에 등록해요. 1.0.0-rc.1 에는 이 명령이 없고 그다음 버전부터 있어요. 실제 Orca 에서는 아직 확인하지 않았어요.
- **상태 확인**: `atelier status` 가 Orca 자동화의 상태와 할 일, 갱신할 옛 플러그인과 명령을 보여 줘요. 아무것도 바꾸지 않아요.
  - **종료 코드**: 할 일이 있거나 일부를 읽지 못해도 0 이에요. 표준 출력에 쓰지 못하면 1, 인자가 틀리면 2 예요. script 에서 할 일이 있는지 알려 주는 값은 `status` 에 없어요.
  - `claude` 를 감싼 스크립트가 터미널(`/dev/tty`)에서 입력을 읽거나 `stty` 로 터미널 설정을 바꾸면 5초 뒤에 "확인하지 못했습니다"가 나와요. 종료 코드는 0 이에요. 그 스크립트에서 `claude plugin list --json` 은 터미널을 쓰지 않고 바로 실행하게 하세요.

### 제거와 0.68.x 로 돌아가기

> **guard 를 등록했으면 CLI 보다 등록을 먼저 지워요.** CLI 를 먼저 지우면 개인 설정에 등록한 guard 가 모든 편집과 Bash 를 막아요.

1. Orca 자동화를 등록했으면 먼저 지워요. 등록하지 않았으면 건너뛰어요. CLI 를 먼저 지우면 자동화가 켜진 채로 남아 봇을 계속 깨워요. Orca 앱이 켜져 있어야 해요. 직접 고쳤거나 고쳤는지 알 수 없는 자동화와 복사해 만든 자동화는 지우지 않고 끄기만 해요.

   ```bash
   atelier ade plugin uninstall --orca
   ```

   - **script 에서 실행할 때**: `--yes` 를 붙여요. 터미널이 아닌 곳에서 `--yes` 가 없으면 계획만 보여 주고, 아무것도 지우지 않은 채 1 로 끝나요. 바꿀 것도 할 일도 없으면 0 이에요.
   - **Orca 의 profile 을 여럿 쓸 때**: 등록한 profile 에서 실행해요. 다른 profile 에서는 자동화를 찾지 못해 설치 기록만 지우고, 자동화는 켜진 채로 남아요.
   - **1 로 끝났을 때**: 화면의 할 일을 한 뒤 다시 실행해요. 같은 작업의 복사본이 둘 이상이고 켜진 것이 있으면, 복사본은 바꾸지 않고 ID 만 알려 줘요. Orca 에서 직접 끄거나 지우세요.
   - **Orca 를 이미 지웠을 때**: 이 명령은 `orca` 를 찾지 못해 1 로 끝나요. Orca 를 다시 쓰지 않으면 이 단계를 건너뛰어요. 다시 설치하면 이 자동화가 남아 있는지는 확인하지 못했으니, Orca 의 자동화 목록을 직접 보세요.

2. guard 를 등록했으면 편집기로 `~/.claude/settings.json` 을 열어 `hooks.PreToolUse` 에서 `atelier git guard` 가 든 항목을 지워요. 프로젝트에 등록했으면 그 저장소의 `.claude/settings.json` 과 `.claude/settings.local.json` 에서도 지워요.
3. CLI 를 지워요.

   ```bash
   rm ~/.local/bin/atelier
   ```

   아래는 남아요.
   - **`~/.atelier`**: 설정, 설치 기록, 처리 기록과 잠금 파일(`.lock`)이에요. 1번이 0 으로 끝나 자동화를 지우거나 껐고 atelier 를 다시 쓰지 않으면 폴더째 지워도 돼요. 지운 뒤 다시 설치하면 저장소와 봇 같은 설정을 새로 정해요. 1번을 끝내기 전에 지우면 설치 기록이 없어져, 1번이 자동화를 지우지 못하고 끄기만 해요. 같은 작업의 자동화가 둘 이상이고 켜진 것이 있으면 끄지도 않아요.
   - **`settings.json` 의 빈 `PreToolUse` 배열**: 2번에서 지운 guard 가 마지막 항목이었으면 남아요. 지워도 돼요.

4. 0.68.x 로 돌아가려면 옛 플러그인에서 `/atelier:setup` 을 실행해요. CLI 를 다시 빌드하고, guard 를 고르면 옛 방식으로 등록해요.

## 빌드

macOS arm64 와 Linux x86_64 를 지원해요. [rustup](https://rustup.rs/) 이 있으면 `rust-toolchain.toml` 의 버전을 자동으로 써요.

```bash
cargo build --release --locked
./target/release/atelier --help
```

## 배치

| 경로 | 내용 |
|---|---|
| `src/`, `tests/` | CLI 와 그 테스트 |
| `install.sh` | CLI 를 설치, 업데이트, 되돌리는 스크립트 |
| `assets/` | 코딩 에이전트가 읽는 산출물: 스킬, 커맨드, hook, 규칙, 템플릿, output style 과 그 테스트. 설명은 [`assets/README.md`](assets/README.md) |
| `spec/` | 제품의 정책 |
| `plans/` | 작성 시점의 설계 기록 |
| `release-notes/` | 버전마다 사용자에게 알릴 내용. 릴리즈 본문의 앞부분이 돼요 |
| `scripts/` | 문서와 고지를 검사하고 릴리즈를 만드는 스크립트 |

## 검사

PR 을 올리기 전에 실행해요. CI 도 같은 검사를 하고, 이력의 비밀 값도 검사해요.

`install.sh` 를 BusyBox 로도 시험하려면 Linux 에서 `INSTALL_TEST_BUSYBOX=$(command -v busybox) cargo test --locked --test install_sh` 를 실행해요.

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
shellcheck -s sh install.sh
node --test 'assets/tests/**/*.test.mjs'
claude plugin validate assets
claude plugin test assets
bash scripts/check-decision-graph.sh
bash scripts/check-small-work-threshold.sh
python3 scripts/third-party-licenses.py --check
python3 scripts/test_third_party_licenses.py
python3 scripts/release/test_release.py
```

`scripts/release/` 에는 Python 3.12 이상이 필요해요.

## 릴리즈

배포할 때만 `release/<버전>` 브랜치를 만들어요. 그 PR 을 main 에 병합하면 배포되고, 버전이 그대로이거나 낮아지는 병합은 배포하지 않아요. 태그와 릴리즈를 손으로 만들지 않아요.

1. `release-notes/<버전>.md` 를 먼저 main 에 병합해요. 모든 버전에 필요하고, 버전 PR 에는 넣을 수 없어요. 없거나, 비었거나, 일반 파일이 아니거나, UTF-8 이 아니거나, 너무 길면 `version` 검사가 실패해요. 쓰는 방법은 아래 "릴리즈 노트"에 있어요.
2. 이 저장소의 최신 main 에서 `release/<버전>` 브랜치를 만들어요. fork 의 브랜치는 버전을 바꿀 수 없어요.
3. `Cargo.toml` 의 `version` 을 올리고 `cargo update --workspace` 로 `Cargo.lock` 을 맞춰요. 버전은 `X.Y.Z` 나 `X.Y.Z-rc.N` 이고, 이미 있는 모든 `v*` 태그보다 높아야 해요.
4. 이 두 파일만 바꾼 PR 을 `chore(release): <버전>` 타이틀로 main 에 열어요. 브랜치, 타이틀, `Cargo.toml` 의 버전이 모두 같아야 해요.
5. `version` 검사와 두 대상의 빌드가 통과했는지 보고 squash 로 병합한 뒤 브랜치를 지워요. 그 사이 main 이 바뀌었으면 아래 "최신 main 으로 맞추기"대로 맞추고 `Build` 를 다시 확인한 뒤 병합해요. 라이선스를 확인하지 못한 128비트 나눗셈 코드의 검사는 태그를 만든 뒤의 빌드에서도 돌아요. 거기서 처음 실패하면 태그만 남고 그 버전은 다시 쓸 수 없어요. 여러 커밋을 rebase 로 병합하면 실패한 배포를 직접 실행으로 이어 가지 못할 수 있어요.
6. Release workflow 가 태그를 만들고, 빌드하고, 자산을 모두 검증한 뒤 공개해요. rc 는 prerelease 로 공개해요.
7. 때가 지난 글은 문서 PR 을 따로 열어 지워요. 버전 PR 은 `Cargo.toml` 과 `Cargo.lock` 만 바꿀 수 있어요. 아래를 모두 지우면 이 단계도 지워요.
   - **첫 정식 버전인 1.0.0 을 공개한 뒤**: 이 README 에서 정식 릴리즈가 없다는 말(영어 소개, "지금 상태", "설치")과, "설치"의 "Orca 자동화 (선택)"에서 "1.0.0-rc.1 에는 이 명령이 없고 그다음 버전부터 있어요."를 지워요.
   - **실제 Orca 에서 등록을 확인한 직후**: 1.0.0 을 기다리지 않아요. 같은 줄의 "실제 Orca 에서는 아직 확인하지 않았어요."와 `spec/concerns/orca-automation.md` 의 "제약 조건"에서 "실제 Orca 에서의 등록과 제거는 1.0.0-rc.1 까지 확인하지 않았어요."를 지워요. 제거를 아직 확인하지 않았으면 spec 에는 제거만 남겨요.

### 릴리즈 노트

- **담을 것**: 사용자가 알아야 하는 동작 변경, 업데이트하기 전에 할 일, 되돌리는 방법, 설치 명령이에요. 병합된 PR 의 목록은 GitHub 가 노트 뒤에 붙이니 적지 않아요.
- **형식과 길이**: 심볼릭 링크가 아닌 일반 파일로 쓰고, UTF-8 로 50,000 byte 를 넘기지 않아요. 한글은 한 자가 3 byte 라서 한글만 쓰면 약 16,600자예요. GitHub 는 본문이 125,000자를 넘으면 릴리즈를 만들지 않아요. 글자를 세는 단위를 확인하지 못해서 가장 크게 나오는 byte 로 재고, 뒤에 붙는 PR 목록에 75,000 byte 를 남겨 둔 값이에요.
- **rc 의 설치 명령**: rc 는 `releases/latest` 에 나오지 않아요. 주소의 `releases/download/v<버전>/install.sh` 와 `sh -s -- <버전>` 에 모두 버전을 적어요.
- **rc 다음의 정식 버전**: rc 의 노트를 대신 쓰지 않으니 파일을 새로 만들어요. 예를 들어 1.0.0 은 1.0.0 의 모든 rc 노트를 합쳐 `release-notes/1.0.0.md` 에 써요. 직전 정식 버전을 쓰던 사람에게 맞춰 달라진 점을 적고, rc 사이에서만 생겼다가 고친 문제는 빼고, 설치 명령은 `releases/latest` 로 바꿔요. rc 의 파일은 남겨 둬요.
- **병합한 뒤의 수정**: 릴리즈에는 배포할 커밋의 노트가 들어가요. 버전 PR 을 병합한 뒤 main 에서 고친 내용은 들어가지 않아요.

### 최신 main 으로 맞추기

PR 화면에 Update branch 버튼이 없을 수 있어요. `release/<버전>` 브랜치에서 실행해요. rebase 와 강제 push 는 필요 없어요.

```bash
git fetch origin && git merge origin/main && git push origin HEAD
```

`git merge` 가 충돌로 멈추면 main 의 것을 받고 다시 맞춘 뒤 push 해요.

1. `Cargo.toml` 이 충돌했으면 main 의 것을 받아요. `Cargo.lock` 만 충돌했으면 4번부터 해요.

   ```bash
   git checkout --theirs Cargo.toml
   ```

2. `Cargo.toml` 의 `version` 을 릴리즈 버전으로 고쳐요.
3. 고친 파일을 더해요.

   ```bash
   git add Cargo.toml
   ```

4. `Cargo.lock` 을 맞추고 push 해요. 중간에 실패하면 push 하지 않고 멈춰요. 원인을 고친 뒤 이 명령을 다시 실행해요. push 만 실패했으면 `git push origin HEAD` 만 다시 실행해요.

   ```bash
   git checkout --theirs Cargo.lock && cargo update --workspace && git add Cargo.lock && git commit --no-edit && git push origin HEAD
   ```

### 실패한 배포 이어 가기

먼저 Actions 에서 실패한 job 을 다시 실행해요. 빌드한 파일은 7일 뒤에 지워져요. 그 뒤에는 실패한 job 만 다시 실행하면 또 실패할 수 있으니 모든 job 을 다시 실행해요. 처음 실행한 지 30일이 지나 다시 실행할 수 없거나 실행이 없으면 main 에서 Release workflow 를 그 버전으로 직접 실행해요. 이미 공개한 버전은 바꾸지 않아요. 직접 실행은 아래를 모두 만족할 때만 돼요.

- 이 저장소의 `release/<버전>` 브랜치에서 main 으로 연 PR 이 병합됐어요. 마지막으로 병합된 PR 의 커밋을 배포하고, 그 뒤에 병합된 변경은 넣지 않아요.
- 그 커밋이 바로 앞의 main 보다 버전을 올렸어요.
- 그 커밋에 `release-notes/<버전>.md` 가 있어요. 없으면 버전 PR 을 되돌리고, 노트를 병합한 뒤 버전 PR 을 새로 열어요.
- 그 커밋 뒤에 main 의 버전이 낮아진 적이 없어요.
- `v<버전>` 태그가 있으면 그 커밋에 있어요. 없으면 main 의 버전이 아직 그 버전이에요.

### 되돌리기

버전 PR 을 되돌리는 PR 은 병합해도 배포하지 않고, 이미 공개한 릴리즈도 지우지 않아요. GitHub 의 Revert 버튼이 만든 PR 을 그대로 써도 돼요. 이 저장소의 브랜치에서 main 으로 열고, `Cargo.toml` 과 `Cargo.lock` 만 바꾸고, `release/` 브랜치와 `chore(release):` 타이틀은 쓰지 않아요.

되돌린 버전을 다시 배포하려면 `release/<버전>` 브랜치로 PR 을 새로 열어요. `v<버전>` 태그가 이미 있으면 그 버전은 다시 쓸 수 없으니 더 높은 버전을 써요.

되돌리기 전에 그 버전의 대기 중이거나 도는 Release 실행을 취소하고, 되돌린 뒤에는 그 실행을 다시 돌리지 않아요.

- **코드가 막는 것**: 시작할 때, 태그를 만들기 전, 공개하기 직전에 원격 main 을 다시 읽어요. 배포할 커밋 뒤에 버전이 낮아진 커밋이 있으면 실패해요. 그 뒤 더 높은 버전이 병합됐어도 같아요.
- **막지 못하는 것**: 공개 직전의 확인이 끝난 뒤에 병합된 되돌리기예요. 이미 만든 태그와 draft 도 지우지 않아요.

## 라이선스

[MIT](LICENSE). 다른 저작물에서 가져온 내용은 [NOTICE.md](NOTICE.md), 바이너리에 드는 Rust 의존성, 표준 라이브러리, musl 은 [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md) 에 있어요.
