# atelier

> **In English:** atelier is a Rust command-line tool, together with the skills, hooks and rules it supports, that helps coding agents follow a consistent workflow from design to merged pull request. This repository was split from [kys-claude-plugin](https://github.com/kys0213/kys-claude-plugin). Releases are on the [Releases](https://github.com/kys0213/atelier/releases) page, and from 1.1.0 the skills for Claude Code are built into the tool. The documentation is in Korean.

atelier는 코딩 에이전트가 설계 합의부터 구현, 리뷰, PR 병합까지 같은 기준으로 일하게 돕는 도구예요. 결정적인 판정과 변환은 Rust CLI 가 하고, 판단이 필요한 일은 스킬과 규칙이 안내해요.

## 지금 상태

- 이 저장소는 `kys-claude-plugin` 에서 atelier 만 분리한 것이에요. 이력과 `atelier/v*` 태그를 유지했어요.
- 릴리즈는 [Releases](https://github.com/kys0213/atelier/releases) 에 있어요.
- 1.1.0 부터 Claude Code 의 스킬은 CLI 에 들어 있고, [`atelier plugins`](#claude-code-에-스킬-놓기-atelier-plugins) 로 놓아요. 1.0.x 를 쓰면 옛 저장소의 플러그인을 쓰세요. Claude Code 에서 아래 두 명령을 실행해요.

  ```
  /plugin marketplace add kys0213/kys-claude-plugin
  /plugin install atelier@kys-claude-plugin
  ```

- `assets/` 를 플러그인으로 바로 설치하지 마세요. CLI 를 설치하는 스크립트(`assets/scripts/ensure-binary.sh`)가 옛 배치를 전제로 해서 여기서는 동작하지 않아요.

## 설치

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
- **Orca 자동화 (선택)**: Orca 를 쓰면 `atelier ade plugin install --orca` 로 새 이슈와 점검 고장을 확인하는 자동화 두 개를 등록할 수 있어요. 무엇을 확인하는지는 아래 [점검](#점검-atelier-check)에 있어요. 바꿀 것을 보여 주고 확인받은 뒤에 등록해요. macOS arm64 의 Orca 1.4.329 에서 등록, 새 이슈로 봇 깨우기, 제거를 확인했어요. 확인한 조건과 확인하지 않은 것은 [1.0.0 릴리즈 노트](release-notes/1.0.0.md)에 있어요.
- **원격 `origin` 이 없는 저장소의 guard**: guard 는 기본 브랜치를 `origin` 에서 찾아요. 찾지 못하면 `main` 의 편집도 통과시켜요. 이런 저장소에서는 그 저장소에서 `atelier git setup guard --project-dir . --scope project` 로 프로젝트에 등록하고, `.claude/settings.json` 에서 `atelier git guard write` 와 `atelier git guard commit` 바로 뒤에 ` --default-branch main` 을 넣으세요. 기본 브랜치가 `main` 이 아니면 `main` 대신 그 이름을 적으세요. 다시 등록해도 이 값은 남아요.
- **상태 확인**: `atelier status` 가 Orca 자동화의 상태와 할 일, 코딩 에이전트에 놓은 것(1.1.0 부터), 갱신할 옛 플러그인과 명령을 보여 줘요. 아무것도 바꾸지 않아요.
  - **종료 코드**: 할 일이 있거나 일부를 읽지 못해도 0 이에요. 표준 출력에 쓰지 못하면 1, 인자가 틀리면 2 예요. script 에서 할 일이 있는지 알려 주는 값은 `status` 에 없어요.
  - `claude` 를 감싼 스크립트가 터미널(`/dev/tty`)에서 입력을 읽거나 `stty` 로 터미널 설정을 바꾸면 5초 뒤에 "확인하지 못했습니다"가 나와요. 종료 코드는 0 이에요. 그 스크립트에서 `claude plugin list --json` 은 터미널을 쓰지 않고 바로 실행하게 하세요.

### Claude Code 에 스킬 놓기 (`atelier plugins`)

`atelier --version` 이 1.1.0 보다 낮으면 이 명령이 없어요. CLI 에 든 스킬을 Claude Code 에 바로 놓아요. CLI 와 스킬의 버전이 늘 같아요. 옛 플러그인 `atelier@kys-claude-plugin` 을 쓰고 있으면 같은 명령이 [옮겨 줘요](#옛-플러그인에서-옮기기).

1. 설치해요. 바꿀 것을 보여 주고 확인받은 뒤에 놓아요. 스킬은 늘 놓고, 아래 항목은 처음에 하나씩 물어요.

   ```bash
   atelier plugins install --agent claude-code
   ```

2. 열려 있는 Claude Code 세션을 다시 시작해요.
3. CLI 를 `install.sh` 로 업데이트하면 놓은 것도 함께 맞춰요. 고친 파일은 그대로 둬요. 맞추지 못하면 할 일을 알려 줘요. 해결한 뒤 아래 명령을 실행해요.

   ```bash
   atelier plugins update
   ```

| 항목 | 켜면 |
|---|---|
| `style` | 모든 답변에 atelier 의 말투를 적용해요 |
| `rules` | `~/.claude/CLAUDE.md` 에 작업 규칙 블록을, `~/.claude/rules/atelier/` 에 문서 규칙을 놓아요 |
| `guard` | 보호 브랜치에서 편집과 커밋을 막아요 |
| `push-check` | push 하지 않은 커밋이 열린 PR 에 있으면 끝내기 전에 알려요 |
| `agent-teams` | Claude Code 의 agent team(실험 기능)을 켜요 |
| `model-check` | 모델을 정하지 않은 하위 에이전트를 막아요 |

- **더하고 빼기**: `atelier plugins install --agent claude-code --with rules,guard --without style` 처럼 적어요. 적지 않은 항목은 바뀌지 않아요.
- **script 에서 실행할 때**: `--yes` 를 붙여요. 처음 설치하면 스킬만 놓으니 나머지는 `--with` 로 적어요.
- **상태**: `atelier plugins status` 가 항목마다 한 줄로 답해요. **종료 코드 0 은 guard 가 막는다는 뜻이 아니에요.** `claude-code/guard=ENFORCED` 인지 보세요. 저장소의 설정, 관리 설정, `claude` 의 실행 인자가 hook 을 끈 것과, 개인 `settings.json` 의 다른 값이 틀려 Claude Code 가 그 파일을 적용하지 않은 것은 알 수 없어요.
- **고친 것을 되돌리기**: 그 파일이나 블록을 지우고 설치 명령을 다시 실행해요.
- **팀과 함께 쓰기**: 프로젝트 설정으로 팀원에게 나눠 주는 방법은 없어요. 저마다 설치해요.

무엇을 바꾸고 무엇을 남기는지는 [spec](spec/concerns/agent-plugins.md)에 있어요.

#### 옛 플러그인에서 옮기기

1. 바꿀 것을 먼저 봐요. 아무것도 바꾸지 않아요.

   ```bash
   atelier plugins install --agent claude-code --dry-run
   ```

2. 옮겨요. 새 스킬이 로드되는지 확인한 뒤 옛 플러그인을 지우고, 둘 다 로드되지 않으면 옛 플러그인을 다시 설치해요.

   ```bash
   atelier plugins install --agent claude-code
   ```

3. 열려 있는 Claude Code 세션을 모두 다시 시작해요. 옮기기 전에 시작한 세션은 끝날 때까지 옛 내용을 써요.

- **이어받는 것**: 말투, push-check, 모델 확인을 켜고, agent team 은 옛 플러그인에서 고른 값을 따라요. 규칙과 guard 는 쓰고 있을 때만 이어받아요. `--yes` 여도 같아요. 빼려면 `--without` 을 함께 적어요.
- **도중에 멈췄을 때**: 같은 명령을 다시 실행하면 이어서 해요.
- **옮기지 않고 1 로 끝났을 때**: 아무것도 바뀌지 않았어요. 옛 플러그인을 꺼 두었으면 Claude Code 의 `/plugin` 에서 다시 켠 뒤 실행해요. 옛 플러그인을 이미 지웠는데 개인 `settings.json` 에 줄이 남았으면 그 줄을 지워요. 다른 까닭은 화면에 나와요.
- **되돌리기**: 옛 플러그인과 옮기기 전의 규칙으로 돌아가요. 고치거나 직접 지운 규칙과 guard 는 그대로 둬요. 옮긴 뒤에 지우고 다시 놓은 규칙은 백업이 없어 그대로 두고 알려요. 옛 플러그인은 지금 마켓플레이스에 있는 버전으로 설치돼요.

  ```bash
  atelier plugins uninstall --agent claude-code --restore-plugin
  ```

- **옛 플러그인을 켜거나 끈 저장소**: 저장소의 `.claude/settings.json` 이나 `.claude/settings.local.json` 의 `enabledPlugins` 에 `atelier@kys-claude-plugin` 이 있으면 그 줄을 지우세요. 옛 플러그인이 그 저장소나 개인 설정에 설치되어 있으면 새 스킬이 로드되지 않아요. `true` 면 옛 플러그인이 동작하고 `false` 면 둘 다 동작하지 않아요. 설치되어 있지 않으면 옛 플러그인은 동작하지 않고, 새 스킬도 로드되지 않을 수 있어요. 그 저장소에서 `atelier plugins status` 를 실행하면 어느 파일인지 알려 줘요.
- **지우지 않는 것**: 옛 마켓플레이스와 거기서 설치한 다른 플러그인은 그대로 둬요.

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

2. `atelier plugins` 로 설치했으면 지워요. 고친 것은 남기고 알려 줘요. 1 로 끝나면 화면의 할 일을 한 뒤 다시 실행해요. `plugins` 명령이 없는 1.0.x 로 내릴 때도 먼저 실행해요. 옛 플러그인으로 돌아가려면 이 명령 대신 [`--restore-plugin`](#옛-플러그인에서-옮기기)을 쓰고, guard 와 CLI 를 지우지 않아요.

   ```bash
   atelier plugins uninstall --agent claude-code
   ```

3. `atelier git setup guard` 로 guard 를 등록했으면 편집기로 `~/.claude/settings.json` 을 열어 `hooks.PreToolUse` 에서 `atelier git guard` 가 든 항목을 지워요. 프로젝트에 등록했으면 그 저장소의 `.claude/settings.json` 과 `.claude/settings.local.json` 에서도 지워요.
4. CLI 를 지워요.

   ```bash
   rm ~/.local/bin/atelier
   ```

   아래는 남아요.
   - **`~/.atelier`**: 설정, 설치 기록, 처리 기록과 잠금 파일(`.lock`)이에요. 1번과 2번이 0 으로 끝났고 atelier 를 다시 쓰지 않으면 폴더째 지워도 돼요. 2번을 끝내기 전에 지우면 Claude Code 에 놓은 스킬도 사라져요. 지운 뒤 다시 설치하면 저장소와 봇 같은 설정을 새로 정해요. 1번을 끝내기 전에 지우면 설치 기록이 없어져, 1번이 자동화를 지우지 못하고 끄기만 해요. 같은 작업의 자동화가 둘 이상이고 켜진 것이 있으면 끄지도 않아요.
   - **`settings.json` 의 빈 `PreToolUse` 배열**: 3번에서 지운 guard 가 마지막 항목이었으면 남아요. 지워도 돼요.
   - **빈 `CLAUDE.md` 와 `{}` 만 든 `settings.json`**: 2번이 내용만 지우고 파일은 남겨요. 지워도 돼요.

5. 0.68.x 로 돌아가려면 옛 저장소의 릴리즈에서 CLI 를 받아요. Linux x86_64 에서는 파일 이름을 `atelier-linux-x86_64.tar.gz` 로 바꿔요.

   ```bash
   mkdir -p ~/.local/bin && curl -fsSL https://github.com/kys0213/kys-claude-plugin/releases/download/atelier/v0.68.3/atelier-darwin-aarch64.tar.gz | tar -xz -C ~/.local/bin atelier
   ```

   guard 를 쓰려면 저장소에서 아래 명령을 실행해요. 모든 저장소에 적용되고, `~/.local/bin` 이 `PATH` 에 있어야 동작해요.

   ```bash
   ~/.local/bin/atelier git setup guard --project-dir . --scope user
   ```

## 점검 (`atelier check`)

AI 에이전트를 띄우지 않고 할 일이 있는지 먼저 보는 명령이에요. `gh` 로 GitHub 을 읽으니 `gh auth login` 이 되어 있어야 해요.

| 작업 | 보는 것 | 할 일이 있다고 답하는 때 |
|---|---|---|
| `intake` | 정한 저장소의 새 이슈 | 새 이슈가 있거나, 찾아 둔 이슈를 아직 아무도 가져가지 않았을 때 |
| `health` | `intake` 의 처리 기록과 설정 | 저장소를 계속 읽지 못하거나, `intake` 가 도중에 죽었거나, 찾은 이슈를 한 시간 넘게 아무도 가져가지 않았을 때 등 |

`atelier check run <작업>` 은 할 일이 있으면 0, 없으면 1, 실패하면 2 이상으로 끝나요. 봇은 이 명령을 부르는 쪽이 0 일 때 깨워요. Orca 에 등록하면 `intake` 를 10분마다, `health` 를 한 시간마다 부르고, `health` 자신이 실패해도 깨워요. 종료 코드, 고장의 전체 목록, 알리는 기준은 [점검의 spec](spec/concerns/check.md)에 있어요.

### 처음 쓰기

아래의 `octocat/hello-world` 를 볼 저장소로 바꿔요.

1. 저장소를 정해요. 여럿이면 띄어 써요. 목록 전체를 바꾸는 명령이에요.

   ```bash
   atelier config set repos octocat/hello-world
   ```

2. 지금 열린 이슈를 확인한 것으로 표시해요. 그 뒤에 생긴 이슈부터 알려요. 이 단계를 건너뛰면 `run` 이 5 로 끝나요.

   ```bash
   atelier check baseline intake
   ```

3. 손으로 확인해요. 처리 기록을 바꾸지 않고 지금 찾는 것을 보여 줘요. 할 일이 없으면 1 로 끝나요.

   ```bash
   atelier check preview intake
   ```

4. 주기적으로 불러요. Orca 를 쓰면 `atelier ade plugin install --orca` 로 등록해요. 다른 도구를 쓰면 `atelier check run intake` 와 `atelier check run health --wake-on-failure` 를 주기적으로 부르고, 0 일 때 에이전트에게 `atelier check guide <작업>` 의 절차를 맡겨요. `--wake-on-failure` 가 있어야 `health` 자신이 실패한 때도 0 으로 끝나서 에이전트를 깨워요. 같은 실패로는 한동안 한 번만 깨워요.

### 저장소를 더하고 빼기

- **더하기**: 목록에 더한 뒤 `atelier check baseline intake` 를 실행해요. 이미 보던 저장소는 바뀌지 않아요. 저장소를 아직 정하지 않았으면 아래 명령이 1 로 멈추니, "처음 쓰기"의 1번을 쓰세요.

  ```bash
  atelier config get repos && atelier config set repos $(atelier config get repos) octocat/hello-world
  ```

- **빼기**: `atelier check preview intake` 로 그 저장소에 남은 이슈를 보고 먼저 처리해요. 다른 저장소가 남아 있으면, 뺀 뒤의 다음 `run` 이나 `baseline` 이 그 저장소의 처리 기록을 지워서, 남은 이슈는 다시 알리지 않아요.

  ```bash
  atelier config set repos $(atelier config get repos | grep -vixF 'octocat/hello-world')
  ```

  마지막 하나를 뺄 때는 `atelier config set repos --unset` 을 실행하고 `intake` 의 자동화도 꺼요. 볼 저장소가 없으면 `intake` 는 매번 3 으로 끝나요. 이때는 처리 기록이 남아서, 다시 넣으면 빼기 전에 이어서 봐요. 남은 이슈와 빼 둔 동안 생긴 이슈도 알려요. 아무도 가져가지 않은 이슈가 남아 있으면 `health` 가 계속 알릴 수 있으니 빼기 전에 처리하세요.
- **다시 넣기**: 더하기와 같아요. 마지막 하나를 뺐으면 "처음 쓰기"의 1번으로 넣어요. 처리 기록이 지워진 저장소는 `baseline` 이 그때 열린 이슈를 모두 확인한 것으로 표시하니, 빼 둔 동안 생긴 이슈는 GitHub 에서 직접 확인하세요.

### 한계

- **열린 이슈가 1,000건을 넘는 저장소는 지원하지 않아요.** 그 저장소만 `too_many_issues` 로 실패하고 나머지는 계속 봐요. 닫힌 이슈는 세지 않아요. 남은 이슈를 처리하고 위의 방법으로 목록에서 빼세요.
- **저장소가 많고 조회가 느리면 한 번에 다 읽지 못해요.** 한 번에 45초까지만 읽고, 남은 저장소는 다음에 이어서 읽어요. 2시간 안에 읽지 못한 저장소는 `health` 가 고장으로 알려요. 아래는 `intake` 를 10분마다 부를 때의 모의 계산이고, 실제 GitHub 에서 잰 값이 아니에요.

  | 저장소 수 | 저장소 하나를 읽는 시간 | 하루에 새로 알리는 고장 |
  |---|---|---|
  | 100곳 | 2초 | 0건 |
  | 12곳 | 20초 | 0건 |
  | 300곳 | 2초 | 336건 |

  고장이 나면 저장소를 줄이거나 `intake` 를 더 자주 부르세요. 같은 계산에서 300곳을 5분마다 부르면 0건이에요. 더 자주 부르면 GitHub 의 요청 한도에 닿을 수 있어요.
- **알림의 수**: 같은 고장은 24시간에 한 건만 알려요. 풀렸다가 다시 생긴 고장은 새 고장으로 세서, 24시간이 지나지 않아도 다시 알려요. 저장소의 고장은 저장소마다 따로 세고, 하루 전체의 상한은 없어요.
- **`health` 가 알리지 못하는 것**
  - 자동화가 꺼져 있어 `intake` 나 `health` 가 아예 불리지 않는 것
  - 등록한 명령이 끝나지 않고 멈춰 있는 것
  - 한 번도 실행하지 않은 `intake`, 시작한 것도 기록하지 못한 `intake`
  - 볼 저장소가 없거나 점검 목록이 비어 있는 `intake`
  - 한 번 죽었지만 그다음 실행은 끝난 `intake`
  - 목록에서 뺀 저장소에서 전에 난 실패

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
| `assets/` | 코딩 에이전트가 읽는 산출물: 스킬, 커맨드, hook, 규칙, 템플릿, output style 과 그 테스트. 테스트와 README 를 뺀 나머지는 빌드할 때 바이너리에 들어가요. 설명은 [`assets/README.md`](assets/README.md) |
| `spec/` | 제품의 정책 |
| `plans/` | 작성 시점의 설계 기록 |
| `release-notes/` | 버전마다 사용자에게 알릴 내용. 릴리즈 본문의 앞부분이 돼요 |
| `scripts/` | 문서와 고지를 검사하고 릴리즈를 만드는 스크립트 |

## 검사

PR 을 올리기 전에 실행해요. CI 도 같은 검사를 하고, 이력의 비밀 값도 검사해요.

`install.sh` 를 BusyBox 로도 시험하려면 Linux 에서 `INSTALL_TEST_BUSYBOX=$(command -v busybox) cargo test --locked --test install_sh` 를 실행해요. 바이너리에 든 산출물을 Claude Code 가 플러그인으로 받아들이는지 보려면 `PLUGIN_TEST_CLAUDE=$(command -v claude) cargo test --locked --test assets_built_in --test plugins_cli` 를 실행해요.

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

[MIT](LICENSE). 다른 저작물에서 가져온 내용은 [NOTICE.md](NOTICE.md), 바이너리에 드는 것(Rust 의존성, 표준 라이브러리, musl, 규칙과 스킬의 원작)의 고지는 [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md) 에 있어요.
