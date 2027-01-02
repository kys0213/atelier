---
description: atelier 통합 환경을 초기화합니다 (git / style 모듈 선택 + 기존 hook 마이그레이션 + guard hook 관리)
argument-hint: ""
allowed-tools: ["Bash", "Read", "Write", "Edit", "AskUserQuestion"]
---

# atelier setup

흡수된 plugin(git-utils, coding-style 등)의 설정을 단일 진입점으로 통합합니다.
모듈을 선택해 설치하고, 기존 frozen plugin 경로로 등록된 hook 을 atelier 로 마이그레이션합니다.

> ⚠️ 기본적으로 모든 hook 은 user scope(`~/.claude/settings.json`)에 등록됩니다. `CLAUDE_CONFIG_DIR` 을 쓰면 `setup guard` 만 그 폴더의 `settings.json` 에 등록합니다 (§한계).
> 등록은 LLM 이 settings.json 을 직접 편집하지 않고 **atelier CLI** 로 수행합니다.
> - Default Branch Guard 2종 → `atelier git setup guard --scope <user|project>` (감지·마이그레이션·등록을 한 번에)
> - 그 외 개별 hook → `atelier git hook register ... --project-dir "$HOME"`

setup 이 settings.json 에 등록하는 hook 은 **CLI 직접 호출 형태뿐**입니다. guard 는 설치 위치인 `"$HOME"/.local/bin/atelier` 로 실행하므로 `PATH` 와 플러그인 버전에 영향받지 않습니다. 이는 setup 시점에 프로젝트별 값(예: `--default-branch <감지값>`)을 주입해야 하기 때문입니다.

> 플러그인에 번들된 `.sh` hook(`check-cli-version`·`push-check`·`ensure-agent-teams`)은 플러그인이 `hooks/hooks.json` 으로 직접 선언합니다. 모두 비차단(exit 0)이라 모든 세션에 적용돼도 안전합니다 — 사용자 설정을 쓰는 `ensure-agent-teams` 는 userConfig `agent_teams` 동의로 self-gate 합니다. setup 이 따로 등록하지 않습니다. `${CLAUDE_PLUGIN_ROOT}` 가 hook 실행 시점에 활성 버전으로 해석돼 frozen 이 없습니다.

## Step 0 — atelier CLI 보장 (공통 선행)

모든 모듈이 hook 등록에 CLI 를 사용하므로 가장 먼저 실행합니다:

```bash
bash "${CLAUDE_PLUGIN_ROOT}/scripts/ensure-binary.sh"
```

- plugin.json 버전과 설치된 `atelier --version` 을 SemVer 비교해 필요 시 빌드/설치합니다 (`~/.local/bin/atelier`)
- 실패하면(cargo 부재 등) 이후 Step 을 진행하지 말고 에러를 안내합니다

> Step 0 은 *setup 시점* 바이너리를 보장하고, plugin-declared SessionStart hook(`check-cli-version`)이
> *이후 버전 드리프트*를 알립니다 — 둘이 한 쌍입니다.
> 이미 설치된 환경의 버전 동기화(CLI 갱신 + 복사형 산출물 드리프트 점검·갱신 + 새로 추가된 정책 룰 설치)는 setup 대신 `/atelier:update` 를 실행하세요 — 고르지 않은 모듈 설치와 hook 등록은 하지 않습니다.

## Step 1 — 설치 모듈 선택

`AskUserQuestion` 으로 설치할 모듈을 선택합니다 (multiSelect).

| 선택 | 수행 동작 | 출처 |
|---|---|---|
| `git` | GitHub 인증 확인 + `~/.git-workflow-env` 생성 + Default Branch Guard hook | git-utils setup |
| `style` | `~/.claude/CLAUDE.md` 코딩 원칙 병합 + 문서 작성 정책 룰 설치 (`~/.claude/rules/atelier/`) | coding-style setup |
| `all` | 위 두 가지 전부 | 신규 |

선택된 모듈만 아래 해당 Step 을 수행합니다.

> 이미 설치된 환경이라면 모듈 선택 전에 복사형 산출물 현황을 먼저 확인할 수 있습니다 (read-only — CLI 설치가 전제이며, Step 0 이 이를 보장합니다):
>
> ```bash
> atelier drift check --plugin-root "${CLAUDE_PLUGIN_ROOT}"
> ```
>
> `DRIFTED`·`NEW` 는 `/atelier:update` 가 처리합니다. setup 에서는 `NOT_INSTALLED` 로 보고된 산출물의 모듈(`style` → CLAUDE.md 블록·정책 룰) 중 새로 설치할 것만 선택하면 됩니다.

> setup 이 설치하는 룰은 전부 user scope(`~/.claude/rules/atelier/`)에만 설치합니다. 모든 프로젝트에 공통으로 깔리는 베이스 룰이라 레포마다 복사하지 않습니다. 언어별 코드 스타일 룰은 프로젝트 성격에 따르므로 setup 이 아니라 `/atelier:code-style` 이 프로젝트 `.claude/rules/atelier/code-style/` 에 설치합니다.

> 이미 설치된 환경에서 guard hook 만 비활성화/재설정하려면 Step 5 (hook 관리 모드)로 바로 진행합니다.

## Step 2a — git 모듈

1. GitHub CLI 인증 확인:
   ```bash
   gh auth status || gh auth login
   ```
2. 환경 설정 파일 생성 (기존 git-utils 와 동일 스키마, 경로 `~/.git-workflow-env`).
3. **Default Branch Guard hook 등록** — 감지·마이그레이션·등록을 서브커맨드 한 번으로 끝냅니다. 먼저 `--dry-run` 으로 바뀔 내용을 봅니다:
   ```bash
   atelier git setup guard --project-dir "${CLAUDE_PROJECT_DIR:-.}" --scope user --dry-run
   ```
   - `changes` 에 `before` 가 있는 항목이 있으면 이미 켠 guard 를 바꾸는 것입니다. `before` 와 `after` 를 보여 주고 AskUserQuestion 으로 동의를 받습니다. 동의하지 않거나 물을 수 없으면 등록하지 않습니다.
   - `--scope project` 로 등록할 때는 항상 먼저 묻습니다. `.claude/settings.json` 을 커밋하면 팀원에게도 적용되기 때문입니다. **`~/.local/bin/atelier` 가 없는 팀원은 경고만 보고 보호 없이 계속 작업합니다. atelier 를 다른 위치에 설치한 팀원도 같습니다. 설치한 CLI 가 고장 난 팀원은 편집과 Bash 가 막힙니다.** 이 내용을 함께 알립니다.
   - `--scope project` 의 `--project-dir` 가 저장소의 하위 폴더면 아무것도 바꾸지 않고 exit 1 로 끝납니다. `--dry-run` 도 같습니다. 오류에 나온 저장소의 최상위와 함께 두 방법을 알리고 고르게 합니다: Claude Code 를 최상위에서 열면 최상위를 `--project-dir` 로 넘겨 다시 실행하고, 하위 폴더에서 열면 `--scope user` 로 등록합니다.
   - 프로젝트 범위를 고르면 개인 설정에 이미 있는 guard 도 함께 실행되므로, 다음 명령을 실행해 stderr 의 `경고:` 를 그대로 알립니다. 아무것도 바꾸지 않습니다:
     ```bash
     atelier git setup guard --project-dir "${CLAUDE_PROJECT_DIR:-.}" --scope user --existing-only --dry-run
     ```
     - 이 결과의 `changes` 는 여기서 적용하지 않습니다. 개인 설정의 옛 등록은 `/atelier:update` 가 동의를 받아 바꿉니다.
     - exit 1 이면 개인 설정을 확인하지 못한 것입니다. `Error:` 를 그대로 알리고, 프로젝트 등록을 계속할지 AskUserQuestion 으로 묻습니다. 물을 수 없으면 등록하지 않습니다.

   그다음 3번 첫 명령에서 `--dry-run` 을 빼고, 고른 범위로 실행합니다. 아래는 개인 설정의 예입니다. 프로젝트 범위를 골랐으면 `--scope project` 로 바꿉니다:
   ```bash
   atelier git setup guard --project-dir "${CLAUDE_PROJECT_DIR:-.}" --scope user
   ```
   `--project-dir` 에는 **보호 대상 프로젝트 repo** 를 넘깁니다. setup 의 cwd 가 다른 repo($HOME·multi-repo
   workspace)이면 엉뚱한 repo 가 기준이 되므로 `${CLAUDE_PROJECT_DIR:-.}` 를 그대로 씁니다.

   성공하면 등록된 command 와 바뀐 항목을 JSON 으로 보고합니다 (아래 §Output Examples). 실패하면
   `Error: ...` 를 stderr 에 출력하고 exit 1 이므로, 이후 Step 을 진행하지 말고 사용자에게 안내합니다.
   결과에서 다음을 사용자에게 알립니다:
   - `changes[].before` 전체 — 되돌릴 때 씁니다 (§되돌리기)
   - `leftAsIs` — 직접 감싸거나 고친 등록이라 바꾸지 않은 명령. atelier 를 실행하지 못할 때 막지 않을 수 있습니다. 새 형식을 원하면 이 등록을 지우고(Step 5 의 비활성화) 다시 실행합니다
   - `elsewhere` — 다른 설정 파일에 있는 guard. 바꾸지 않았고, 같은 도구 호출에서 함께 실행됩니다. 예외로 `CLAUDE_CONFIG_DIR` 이 다른 폴더를 가리킬 때의 `~/.claude/settings.json` 은 이 변수 없이 연 Claude Code 에서만 실행됩니다. 남아 있는 등록을 알리고, 더 쓰지 않으면 편집기로 지우도록 안내합니다. `error` 가 있으면 읽지 못한 파일입니다
   - `invalidTimeouts` — `PreToolUse` 와 `PermissionRequest` 에서 `timeout` 이 0 이하이거나 숫자가 아닌 hook. guard 가 아닌 hook 도 넣습니다. **Claude Code 가 `settingsPath` 의 파일 전체를 적용하지 않아서 그 파일의 guard 가 모두 동작하지 않습니다**(2.1.358 에서 확인). 권한 규칙과 다른 hook 도 같습니다. `command` 가 `null` 이면 명령을 실행하지 않는 종류(`prompt`, `http` 등)의 hook 입니다. 고치지 않았으므로, 사용자가 그 항목의 `timeout` 을 지우거나 0보다 큰 숫자로 바꾸도록 안내합니다
   - stderr 의 `경고:` — 종료 코드는 0 입니다. 바꾸지 않은 문제이므로 경고에 나온 고치는 방법을 그대로 알립니다. 두 가지입니다: `invalidTimeouts` 와 같은 내용(파일마다 한 줄, 한 번만 알립니다), 그리고 등록에 적힌 `--default-branch` 가 이 저장소에서 감지한 기본 브랜치와 달라서 그 등록이 지금 기본 브랜치를 보호하지 않는다는 것. 개인 설정의 `--default-branch` 는 감지한 이름과 같아도 언제나 나옵니다. 이름이 다른 저장소의 기본 브랜치를 보호하지 않기 때문입니다
   - atelier 를 실행하지 못할 때의 동작과 끄는 방법 (§Guard 가 실행되지 않을 때)

   > 서브커맨드의 수행 순서·플래그 의미(warm-up·감지·마이그레이션·등록, `--scope`, `--dry-run`, 멱등성)는
   > `git` skill 이 정합니다.
4. **worktree 기준 제안** — settings.json 을 고치지 않고 아래 조각과 영향을 안내만 합니다. 적용 여부는 사용자가 정합니다. `~/.claude/settings.json` 에 `worktree.baseRef` 가 이미 있으면 생략합니다.
   ```json
   { "worktree": { "baseRef": "head" } }
   ```
   - 기본값(`"fresh"`)은 새 worktree 를 원격 기본 브랜치에서 만듭니다. 그래서 현재 브랜치에만 있는 커밋이 격리된 작업자에게 보이지 않습니다. `"head"` 는 현재 HEAD 에서 만듭니다.
   - `claude --worktree` 로 여는 세션과 `EnterWorktree` 에도 적용됩니다. Claude Code 2.1.154 이상에서 씁니다.

## Step 2b — style 모듈

`~/.claude/CLAUDE.md` 에 코딩 원칙 템플릿을 병합합니다 (워터마크 기반 중복 확인 — 기존 coding-style 로직 동일).

- 템플릿 원본: `${CLAUDE_PLUGIN_ROOT}/templates/claude-md/CLAUDE.md`

이어서 문서 작성 정책 룰(`paths:` 조건부 로드 — 해당 문서를 읽고 쓸 때만 주입)을 `~/.claude/rules/atelier/` 에 설치합니다:

- 대상 디렉토리가 없으면 생성, 파일이 이미 존재하면 덮어쓸지 확인 후 `${CLAUDE_PLUGIN_ROOT}/rules/policies/` 의 정책 파일들을 **내용 수정 없이 그대로** 복사

> 설치 대상 파일 목록은 atelier CLI 가 소유합니다 — 이후 드리프트 점검·동기화(`drift check` / `drift sync --target user-rules`)와 같은 목록을 봅니다.

## Step 3 — 기존 hook 마이그레이션 (frozen → atelier)

기존 6개 plugin 사용자는 `~/.claude/settings.json` 에 **frozen plugin 경로**의 hook 이 박혀 있습니다.
이를 atelier 로 재작성합니다. 현재 절차는 아래가 전부입니다.

```
1. atelier git hook list --project-dir "$HOME" 으로 현재 등록 현황 조회 (없으면 skip)
   stderr 에 "경고:" 가 나오면 지금 쓰는 설정이 아니므로 바꾸지 않는다. 경고를 그대로 알리고
   옛 경로의 항목은 편집기로 경고에 나온 파일에서 고치도록 안내한 뒤 이 Step 을 끝낸다
2. 출력의 모든 command 문자열 순회, 다음 정규식에 매칭되는 entry 수집:
     .*/plugins/(github-autopilot|coding-style)/hooks/(<file>)\.sh
     .*/plugins/git-utils/scripts/(default-branch-guard.*)\.sh
     .*/plugins/atelier/scripts/(default-branch-guard.*)\.sh   # 구버전 atelier setup 잔재
     .*/atelier/[^/]*/hooks/(check-cli-version|guard-pr-base|protect-stagnation|suggest-simplify)\.sh   # 구버전 atelier setup 이 frozen 버전경로로 박은 .sh shim (이제 plugin-declared 로 선언되었거나 스크립트 자체가 삭제됨 → "제거만")
3. 변경 전 ~/.claude/settings.json 을 settings.json.bak-<timestamp> 로 백업 (cp)
4. 사용자에게 치환 목록을 보여주고 AskUserQuestion 으로 확인
5. 매칭 entry 마다: atelier git hook unregister <type> <old-command> --project-dir "$HOME"
   → 아래 표의 대응 command 로 atelier git hook register (hook register 는 command 기준
   중복 제거를 하므로 frozen + atelier 양쪽에 있던 hook 도 한 개만 남음).
   단, 표에서 "제거만" 으로 표시된 hook 은 plugin-declared 로 대체됐으므로 unregister 만
   하고 재등록하지 않는다 (재등록 시 hooks.json 선언과 SessionStart 이중 실행)
```

> **멱등성**: 이미 atelier 로 재작성된 settings.json 에 재실행하면 변경 0건이어야 합니다.

치환 대상:

| frozen 경로 | atelier 등록 command |
|---|---|
| `github-autopilot/hooks/check-cli-version.sh` | **제거만** (재등록 안 함) — 플러그인이 `hooks/hooks.json` 으로 직접 선언 |
| `github-autopilot/hooks/guard-pr-base.sh` | **제거만** (재등록 안 함) — 스크립트 삭제됨 |
| `github-autopilot/hooks/protect-stagnation.sh` | **제거만** (재등록 안 함) — 스크립트 삭제됨 |
| `coding-style/hooks/suggest-simplify.sh` | **제거만** (재등록 안 함) — 스크립트 삭제됨 |
| `git-utils/scripts/default-branch-guard-hook.sh` (또는 구버전 atelier 동명 스크립트) | **unregister 만** — 재등록은 `atelier git setup guard` 가 담당 |
| `git-utils/scripts/default-branch-guard-commit-hook.sh` (또는 구버전 atelier 동명 스크립트) | **unregister 만** — 재등록은 `atelier git setup guard` 가 담당 |

> guard 2종은 개별 `hook register` 로 재등록하지 않습니다. `atelier git setup guard` 를 1회 실행하면 옛 형식을
> 제자리에서 새 형식으로 바꿉니다. 위 정규식으로 찾은 `.sh` 경로 항목만 unregister 하고, 나머지는 서브커맨드에 맡깁니다.

## Step 4 — CLI alias (선택)

기존 `git-utils` 호출 호환을 위해 셸 rc 에 alias 추가를 **AskUserQuestion 으로 동의받은 경우에만** 제안합니다:

```bash
alias git-utils='atelier git'
```

거부 시 안내 문구만 출력합니다. 기존 바이너리는 setup 이 삭제하지 않습니다 (외부 도구를 함부로 지우지 않음).

## Step 5 — Hook 관리 모드 (비활성화 / 재설정)

설치가 아니라 "hook 꺼줘 / 다시 등록해줘" 요청이면 이 모드만 수행합니다.

1. **현황 조회** — 프로젝트/사용자 양쪽 범위를 탐색합니다:
   ```bash
   atelier git hook list PreToolUse
   atelier git hook list PreToolUse --project-dir "$HOME"
   ```
   - 양쪽 모두 없으면: "hook이 설정되지 않았습니다. 먼저 모듈 설치(Step 1)를 진행하세요." 안내 후 종료
   - 양쪽 모두 있으면: AskUserQuestion 으로 관리할 범위 선택 (프로젝트 `.claude/` vs 사용자 `~/.claude/`)
2. **설정 파싱** — list 출력(JSON)의 command 문자열로 활성 hook 을 판별합니다:
   - `atelier git guard write` 포함 → Write/Edit Guard
   - `atelier git guard commit` 포함 → Commit Guard
   - `atelier git guard pr` 또는 `atelier git pr-guard`(legacy alias) 포함 → PR Guard
3. **대상 선택** — AskUserQuestion: [Write/Edit Guard] [Commit Guard] [PR Guard] [모두] [취소]
4. **액션 선택** — AskUserQuestion: [비활성화] [재설정] [취소]
   - **비활성화**: 대상 hook 마다 실행합니다. command 에 따옴표와 `$` 가 있으므로 heredoc 으로 넘깁니다 (프로젝트 범위면 `--project-dir "$HOME"` 을 뺍니다):
     ```bash
     atelier git hook unregister PreToolUse "$(cat <<'EOF'
     <2번에서 찾은 command 문자열 그대로>
     EOF
     )" --project-dir "$HOME"
     ```
     heredoc 의 줄과 `EOF` 는 들여쓰지 않습니다.
   - **재설정**:
     - Write/Edit·Commit Guard → `atelier git setup guard --project-dir "${CLAUDE_PROJECT_DIR:-.}" --scope <user|project>` 를 실행합니다. 있는 등록을 제자리에서 바꾸므로 별도 unregister 가 필요 없습니다. 미리 보기와 동의는 Step 2a 의 3번과 같습니다.
     - PR Guard → 등록이 있으면 `atelier git setup guard --project-dir "${CLAUDE_PROJECT_DIR:-.}" --scope <user|project> --existing-only` 로 새 형식으로 바꿉니다. 없으면 먼저 `atelier git hook register PreToolUse "Bash" 'atelier git guard pr' --timeout=10 [--project-dir "$HOME"]` 로 등록한 뒤 같은 명령을 실행합니다.
5. **결과 출력**: 제거/갱신된 settings 경로와 항목을 안내하고, 재활성화는 모듈 설치(Step 1)로 가능함을 알립니다.

> `CLAUDE_CONFIG_DIR` 을 쓰는 사용자의 개인 설정은 이 모드의 `hook` 명령으로 볼 수도 바꿀 수도 없습니다. `~/.claude/settings.json` 이 나와도 지금 쓰는 설정이 아닙니다. 이때 `hook` 명령은 stderr 에 `경고:` 로 다룬 파일과 Claude Code 가 읽는 파일을 알립니다. 경고가 나오면 그 결과로 활성 hook 을 판별하지 않고, 편집기로 그 폴더의 `settings.json` 의 `hooks.PreToolUse` 를 고치도록 안내합니다.

> unregister 의 command 인자는 **list 에서 발견된 문자열 그대로** 사용합니다 (legacy `pr-guard` 설치분 포함 — 추측으로 새 형식을 만들지 않음).

## Guard 가 실행되지 않을 때

| 등록한 곳 | `~/.local/bin/atelier` 가 없음 | 설치됐지만 실행 실패·시간 초과 |
|---|---|---|
| 개인 설정 (`--scope user`) | 막음 | 막음 |
| 프로젝트 설정 (`--scope project`) | 경고하고 진행 | 막음 |
| 둘 다 | 막음 | 막음 |

- **atelier 를 다른 위치에 설치했으면 없는 것으로 봅니다.** `PATH` 에 있어도 같습니다. 프로젝트 설정의 경고에 `~/.local/bin/atelier` 가 없다고 나옵니다. 그 팀원은 링크를 만들면 guard 가 동작합니다:
  ```bash
  mkdir -p ~/.local/bin && ln -s '<설치한 atelier 의 절대 경로>' ~/.local/bin/atelier
  ```
- 가리키는 파일이 없는 링크는 설치된 것으로 봅니다.
- git 을 실행하지 못하거나 git 이 저장소를 읽지 못하면 막습니다 (소유자가 다른 폴더, 읽을 권한이 없는 `.git`, 깨진 git 설정, 손상된 `.git`). git 저장소가 아닌 폴더에서는 막지 않습니다.
- guard 에는 git 2.22 이상이 필요합니다. 더 낮으면 막고, 차단 메시지에 지금 버전이 나옵니다.
- **다른 사용자가 만든 폴더를 연결한 컨테이너에서는 폴더를 등록하기 전까지 편집과 Bash 의 파일 수정이 막힙니다.** 폴더를 믿을 수 있으면 그 컨테이너 안에서 폴더 하나만 등록합니다. 차단 메시지에 그 폴더의 경로가 든 명령이 나옵니다:
  ```bash
  git config --global --add safe.directory '<저장소의 절대 경로>'
  ```
- `claude -p` 의 기본 출력에는 프로젝트 설정의 경고가 나오지 않습니다. 대화형 화면과 `--output-format stream-json --verbose` 에는 나옵니다.

**git 문제로 막혔을 때 푸는 방법** — 차단 메시지에 원인에 맞는 방법과 명령이 나옵니다. Claude 밖의 터미널에서 실행합니다. push 하지 않은 작업이 `.git` 에 있을 수 있으므로, 권한 문제든 손상이든 `.git` 을 먼저 지우지 않습니다. 손상이면 작업 폴더를 통째로 복사한 뒤에 고칩니다.

**CLI 문제로 막혔을 때 푸는 방법** — Claude 도 편집과 Bash 가 막혀 스스로 풀지 못합니다. Claude 밖에서 합니다:

1. 터미널에서 CLI 를 다시 설치하고 `~/.local/bin/atelier --version` 이 버전을 출력하는지 봅니다.
2. 바로 끄려면 편집기로 설정 파일의 `hooks.PreToolUse` 에서 `atelier git guard` 가 든 항목을 지웁니다. 파일은 개인 설정이면 `~/.claude/settings.json`(`CLAUDE_CONFIG_DIR` 을 쓰면 그 폴더의 `settings.json`), 프로젝트 설정이면 그 저장소의 `.claude/settings.json` 입니다.

시간 초과로 막히면 Claude Code 의 메시지만 나오고 위 방법은 나오지 않습니다.

**한계**:

- **Claude Code 2.1.295 미만은 시간 초과를 막지 못합니다.** `onFailure` 설정을 모르기 때문입니다. 다른 실패는 막습니다.
- **다른 프로젝트의 옛 등록은 그대로입니다.** 현재 프로젝트와 개인 설정만 봅니다. 프로젝트마다 `/atelier:update` 를 실행합니다.
- **하위 폴더에서 Claude Code 를 여는 사용자는 프로젝트 설정에 새로 등록할 수 없습니다.** Claude Code 는 프로젝트 설정을 연 폴더의 `.claude/settings.json` 에서 읽으므로, 저장소의 최상위에 등록한 guard 는 하위 폴더에서 연 세션에 적용되지 않습니다. 개인 설정에 등록합니다.
- **이미 등록한 `--default-branch` 는 바꾸지 않습니다.** 사용자가 정한 값과 atelier 가 넣은 값을 명령만 보고 구분할 수 없기 때문입니다. 저장소의 기본 브랜치 이름이 바뀌면 옛 값이 남아 새 기본 브랜치를 보호하지 않습니다. `setup guard` 와 `/atelier:update` 가 경고하고, 값은 편집기로 고칩니다. 개인 설정에 있는 값은 모든 저장소에 쓰이므로 언제나 알리고, 지우면 저장소마다 기본 브랜치를 찾습니다.
- **`HOME` 이 다른 환경**(devcontainer, 클라우드 세션 등)에는 그 환경의 `~/.local/bin/atelier` 가 필요합니다. 없으면 프로젝트 설정은 경고하고 진행하고, 개인 설정을 그 환경에 복사했으면 막습니다.
- **`CLAUDE_CONFIG_DIR` 을 쓰면** `setup guard --scope user` 는 그 폴더의 `settings.json` 에 등록합니다. `~/.claude/settings.json` 에 남은 등록은 옮기거나 지우지 않고 `elsewhere` 로 알립니다.
  - `hook register`·`hook unregister`·`hook list` 는 이 변수를 따르지 않습니다. `--project-dir "$HOME"` 을 넘기면 `~/.claude/settings.json` 만 봅니다. 그래서 개인 설정의 guard 끄기, PR Guard 등록, 되돌리기, Step 3 의 옛 경로 정리는 편집기로 그 폴더의 `settings.json` 을 고쳐야 합니다. PR Guard 를 직접 등록한 뒤 새 형식으로 바꾸는 `setup guard --scope user --existing-only` 는 이 변수를 따릅니다.

## 되돌리기

바꾸기 전의 등록은 `setup guard` 결과의 `changes[].before` 에 있습니다. Step 5 의 비활성화 명령으로 새 등록을 지우고, `before` 의 값으로 다시 등록합니다. `before` 에 `timeout` 이 없으면 `--timeout` 을, `onFailure` 가 없으면 `--on-failure` 를 뺍니다:

```bash
atelier git hook register PreToolUse "<matcher>" "$(cat <<'EOF'
<before 의 command 그대로>
EOF
)" --timeout <n> --on-failure <continue|block> --project-dir "$HOME"
```

`if`·`statusMessage` 처럼 이 명령으로 줄 수 없는 값이 `before` 에 있거나 `CLAUDE_CONFIG_DIR` 을 쓰는 사용자의 개인 설정이면, 편집기로 설정 파일의 항목을 `before` 로 바꾸도록 안내합니다.

## 에러 처리

**설치한 CLI 를 실행하지 못하는 경우** (`Error: ...` 에 `~/.local/bin/atelier` 가 나옴):
- guard 를 등록하지 않고 exit 1 로 끝납니다. 등록하면 모든 편집이 막히기 때문입니다. Step 0 을 다시 실행하도록 안내합니다
- 오류에 `HOME` 이 나오면 환경 변수 `HOME` 이 없거나 절대 경로가 아닌 것입니다. 아무것도 실행하지 않고 끝났습니다. `HOME` 을 바로잡고 다시 실행하도록 안내합니다

**저장소의 하위 폴더에서 `--scope project` 로 실행한 경우** (`Error: ...` 에 "최상위 폴더가 아니라서" 가 나옴):
- 아무것도 바꾸지 않고 exit 1 로 끝납니다. Step 2a 의 3번에 적은 두 방법을 알립니다. 사용자가 고르기 전에 다른 폴더나 범위로 등록하지 않습니다
- 그 폴더에 이미 있는 등록은 같은 명령에 `--existing-only` 를 더해 고칩니다

**`CLAUDE_CONFIG_DIR` 이 절대 경로가 아닌 경우** (`--scope user`, `Error: ...` 에 `CLAUDE_CONFIG_DIR` 이 나옴):
- 아무것도 바꾸지 않고 exit 1 로 끝납니다. 절대 경로로 정하고 다시 실행하도록 안내합니다

**ensure-binary 실패:**
- 이후 Step 을 중단하고 stderr 원문을 보여 줍니다. `Rust toolchain not found` 이면 Rust toolchain 설치(`rustup`)를, `Cannot compare` 이면 원문에 적힌 방법을 안내합니다. 파일을 대신 옮기거나 지우지 않습니다

**기본 브랜치 감지 실패 (remote 미설정):**
- `atelier git setup guard` 가 `--default-branch` 없이 guard 를 등록하고 `"defaultBranch": null` 로 보고합니다. 이미 등록한 값은 그대로 둡니다. 프로젝트 설정에서는 감지하지 못했으므로 그 값이 맞는지 알리지 않습니다. 개인 설정의 값은 감지하지 못해도 언제나 `경고:` 로 알립니다.
  실패가 아니므로 setup 은 계속 진행합니다 — `--default-branch` 가 없는 guard 는 기본 브랜치를 `origin` 에서만 찾으므로, 원격이 없으면 `main` 도 보호하지 않음을 안내합니다. 보호하려면 그 저장소에서 `--scope project` 로 등록한 뒤, 편집기로 `.claude/settings.json` 의 `atelier git guard write` 와 `atelier git guard commit` 바로 뒤에 ` --default-branch <기본 브랜치 이름>` 을 넣도록 안내합니다

**settings.json 이 깨진 JSON 인 경우:**
- 덮어쓰기를 거부하고 `Error: <message>` 를 stderr 에 출력하며 exit 1 로 끝납니다 — 사용자에게 파일 상태를 보여주고 수동 복구를 안내합니다

## Output Examples

**worktree 기준 제안 (git 모듈):**
```
격리된 작업자가 현재 브랜치의 커밋을 보려면 ~/.claude/settings.json 에 아래 설정을 넣으세요. setup 은 이 파일을 고치지 않았어요.
{ "worktree": { "baseRef": "head" } }
`claude --worktree` 로 여는 세션도 원격 기본 브랜치가 아니라 현재 HEAD 에서 시작하게 돼요.
```

**guard 등록 성공 (project scope — 감지값 pin):**
```json
{
  "scope": "project",
  "settingsPath": "/work/my-repo/.claude/settings.json",
  "defaultBranch": "trunk",
  "originHeadWarmed": true,
  "commands": ["<write guard 의 새 명령>", "<commit guard 의 새 명령>"],
  "removed": ["atelier git guard write --opaque-exec ask"],
  "changes": [
    {
      "guard": "write",
      "matcher": "Write|Edit",
      "before": { "type": "command", "command": "atelier git guard write --opaque-exec ask", "timeout": 9 },
      "after": { "type": "command", "command": "<write guard 의 새 명령>", "timeout": 9, "onFailure": "block" }
    },
    {
      "guard": "commit",
      "matcher": "Bash",
      "before": null,
      "after": { "type": "command", "command": "<commit guard 의 새 명령>", "onFailure": "block" }
    }
  ],
  "leftAsIs": [],
  "elsewhere": [],
  "invalidTimeouts": [],
  "dryRun": false
}
```

- 새 명령은 길어서 줄였습니다. 실제 출력에는 전체가 나옵니다.
- `defaultBranch` 는 새 등록에 넣는 감지값입니다. 이미 있던 등록의 값은 바꾸지 않아 `commands` 와 다를 수 있습니다.
- user scope 는 `"defaultBranch": null` 이고 새 등록에 `--default-branch` 가 붙지 않습니다.
- `before` 가 `null` 이면 새로 등록한 것이고, `after` 가 `null` 이면 겹치는 등록을 지운 것입니다. `changes` 가 비어 있으면 바뀐 것이 없습니다.

**PR Guard 등 개별 hook 등록 (`hook register`):**
```json
{ "action": "created", "command": "atelier git guard pr" }
```

