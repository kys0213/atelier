---
description: atelier CLI, 설치한 모듈의 복사형 산출물, 이미 등록한 guard hook 을 활성 플러그인 버전으로 동기화합니다 (모듈 신규 설치·새 hook 등록은 /atelier:setup 담당)
argument-hint: ""
allowed-tools: ["Bash", "AskUserQuestion"]
---

# atelier update

설치된 atelier CLI 와 setup 이 복사한 산출물을 활성 플러그인 버전으로 동기화합니다. 이미 설치한 모듈을 새 버전과 같게 맞춥니다. 기존 파일을 갱신하고, **정책 룰을 설치했다면 새 버전이 추가한 정책 룰도 설치합니다**. 이미 등록한 guard hook 은 동의를 받아 새 형식으로 바꿉니다. setup 에서 고르지 않은 모듈은 설치하지 않으니, 모듈 설치·새 hook 등록이 필요하면 `/atelier:setup` 을 사용하세요.

룰 복사본 덮어쓰기(Step 3·4)와 guard 등록 변경(Step 5)을 제외하면 사용자 선택이 필요 없으므로 질문 없이 바로 실행합니다. 질문이 불가능한 자동화·headless 경로에서는 rules 덮어쓰기와 guard 등록 변경을 **건너뛰기(기본값)** 로 처리하고 보고만 남깁니다 — 나머지 단계는 그대로 동작합니다.

## 실행

### Step 1 — CLI 바이너리 갱신

```bash
bash "${CLAUDE_PLUGIN_ROOT}/scripts/ensure-binary.sh"
```

스크립트가 plugin.json 버전과 설치된 `atelier --version` 을 SemVer 비교해 스스로 판단합니다:

- **이미 최신/상위 버전** → 아무것도 하지 않고 현재 버전만 출력 (멱등)
- **미설치 또는 하위 버전** → `cargo build --release` 후 `~/.local/bin/atelier` 에 설치

### Step 2 — 복사형 산출물 드리프트 점검 (read-only)

Step 1 (ensure-binary) 이 바이너리를 플러그인 버전으로 보장하므로, 이 시점에는 `drift` 서브커맨드가 반드시 존재합니다:

```bash
atelier drift check --plugin-root "${CLAUDE_PLUGIN_ROOT}"
```

setup 이 스냅샷으로 복사한 산출물이 현재 플러그인 원본과 일치하는지 diff 로 판정합니다:

| 점검 대상 | 원본 |
|---|---|
| `~/.claude/CLAUDE.md` 의 `[coding-style:begin]~[end]` 블록 | `templates/claude-md/CLAUDE.md` |
| `~/.claude/rules/atelier/<정책 룰>.md` | `rules/policies/*.md` (목록은 atelier CLI 가 소유) |

- 출력은 `<check>=<STATUS>` 라인과 요약 한 줄입니다. STATUS:
  - `OK` — 원본과 일치
  - `DRIFTED` — 원본과 다름
  - `NEW` — 정책 룰을 설치했는데(그 묶음의 파일이 하나라도 있음) 새 버전이 추가한 파일만 없음
  - `NOT_INSTALLED` — 사용자가 설치하지 않은 산출물
- exit code: `0` 갱신할 것 없음 / `1` `DRIFTED` 또는 `NEW` 발견 / `2` CLI 오류. **exit 1 은 실패가 아니라 Step 3 의 입력입니다**

### Step 3 — 드리프트 갱신 적용

Step 2 결과의 산출물별 STATUS 에 따라 처리합니다. 갱신의 실제 쓰기는 전부 `atelier drift sync` 에 위임합니다 (덮어쓰기 전 `<file>.bak-<timestamp>` 백업, 설치하지 않은 산출물·마커 손상 시 exit 2 로 거부).

**`claude-md-coding-style-block=DRIFTED`** → 질문 없이 바로 갱신합니다. 마커 구간은 `DO NOT REMOVE` 로 플러그인 소유가 선언된 영역이고, 마커 밖 사용자 내용은 보존됩니다:

```bash
atelier drift sync --target claude-md --plugin-root "${CLAUDE_PLUGIN_ROOT}"
```

**`user-rules/<파일>=DRIFTED`** → 스크립트는 "원본과 다르다"는 사실만 판정하며, 사용자가 의도적으로 다르게 유지하는 변형본일 수 있습니다. **반드시 AskUserQuestion 으로 확인한 뒤에만 덮어씁니다:**

- 질문: "정책 룰 `<파일>` 이 플러그인 원본과 다릅니다. 플러그인 원본으로 덮어쓸까요?"
- 선택지: `[덮어쓰기 (백업 후 갱신)]` `[건너뛰기 (커스터마이즈 유지)]`
- **덮어쓰기** 선택 시 check 가 파일 단위로 판정하므로 동기화도 같은 단위로 — **해당 파일만** `--name` 으로 덮어씁니다:
  ```bash
  atelier drift sync --target user-rules --name <파일명> --plugin-root "${CLAUDE_PLUGIN_ROOT}"
  ```
- **건너뛰기** 선택 시 파일을 건드리지 않고, 유지했다는 사실만 보고합니다
- 질문할 수 없는 컨텍스트(자동화·headless)에서는 **묻지 않고 건너뛰기**로 처리합니다 — 덮어쓰기는 사용자 확인 없이는 수행하지 않습니다

여러 파일이 드리프트면 파일마다 확인 후 각각 실행합니다. `--name` 없이 실행하면 매니페스트의 **모든** 파일을 한 번에 덮어쓰므로(없는 파일은 새로 설치), 사용자가 전체 갱신에 동의한 경우에만 씁니다. 어느 쪽이든 덮어쓴 파일마다 `synced:` 라인이 출력됩니다.

**`user-rules/<파일>=NEW`** → 질문 없이 바로 설치합니다. 사용자가 이미 설치한 정책 룰에 새 버전의 파일을 채우는 것이고, 덮어쓸 기존 파일이 없어 백업도 만들지 않습니다. headless 에서도 그대로 설치합니다. 파일마다 `--name` 으로 실행합니다:

```bash
atelier drift sync --target user-rules --name <파일명> --plugin-root "${CLAUDE_PLUGIN_ROOT}"
```

출력은 파일마다 `installed: <경로>` 한 줄입니다.

**`NOT_INSTALLED`** → 건너뜁니다. 사용자가 setup 에서 고르지 않은 모듈이므로 설치하지 않고, 필요 시 `/atelier:setup` 을 안내만 합니다.

### Step 4 — 프로젝트 코드 스타일 룰 (설치된 경우만)

`/atelier:code-style` 이 현재 프로젝트(`${CLAUDE_PROJECT_DIR:-.}`)에 언어 룰을 설치했는지 점검합니다. 다른 프로젝트는 점검하지 않습니다:

```bash
atelier code-style check --plugin-root "${CLAUDE_PLUGIN_ROOT}" --project-dir "${CLAUDE_PROJECT_DIR:-.}"
```

- exit 2 이고 stdout 에 `code-style=NOT_INSTALLED` 로 시작하는 줄이 있으면 설치된 언어가 없는 것입니다. 건너뛰고 보고에도 쓰지 않습니다. 그 밖의 exit 2 는 stderr 원문과 함께 보고합니다.
- `ORPHANED` 줄에 `outside the project, so not removed` 가 있으면 프로젝트 바깥에 있어 update 가 지우지 않는 룰입니다. 원문의 안내를 그대로 전하고 직접 지우지 않습니다. 사용자가 지우겠다고 하면, 다른 프로젝트가 쓰지 않는지 먼저 확인받습니다. 이런 줄만 있으면 묻지 않고 갱신도 하지 않습니다. 아래 판단에서는 이 줄을 뺍니다.
- 위에서 뺀 줄 가운데 이름이 `NEW` 인 룰과 대소문자만 다른 것이 있으면 이 줄은 빼지 않고 `DRIFTED` 처럼 다룹니다. macOS 처럼 대소문자를 구분하지 않는 곳에서는 같은 파일이라 update 가 프로젝트 바깥의 그 파일을 덮어씁니다.
- `NEW` 만 있으면 묻지 않고 갱신합니다. `DRIFTED`·`ORPHANED` 가 있으면 Step 3 정책 룰과 같이 AskUserQuestion 으로 확인한 뒤에만 갱신하고, headless 에서는 건너뜁니다:
  ```bash
  atelier code-style update --plugin-root "${CLAUDE_PLUGIN_ROOT}" --project-dir "${CLAUDE_PROJECT_DIR:-.}"
  ```
- 판정·갱신 규칙은 `/atelier:code-style` 이 단일 출처입니다.

### Step 5 — guard hook 등록 갱신 (등록한 경우만)

이미 있는 guard 등록을 새 형식으로 바꿀 것이 있는지 봅니다. 새로 등록하지 않습니다. 개인 설정과 현재 프로젝트만 보고, 다른 프로젝트는 점검하지 않습니다:

```bash
atelier git setup guard --project-dir "${CLAUDE_PROJECT_DIR:-.}" --scope user --existing-only --dry-run
```

```bash
atelier git setup guard --project-dir "${CLAUDE_PROJECT_DIR:-.}" --scope project --existing-only --dry-run
```

- 둘 다 `changes` 가 비어 있으면 묻지 않습니다.
- `leftAsIs` 가 있으면 직접 고친 등록이라 바꾸지 않았다고 그 명령과 함께 알립니다. 이 등록은 atelier 를 실행하지 못할 때 막지 않을 수 있습니다.
- `elsewhere` 가 있으면 파일마다 `settingsPath` 와 `commands` 를 알립니다. 이 파일의 guard 는 바꾸지 않았고, 같은 도구 호출에서 함께 실행됩니다. 예외로 `CLAUDE_CONFIG_DIR` 이 다른 폴더를 가리킬 때의 `~/.claude/settings.json` 은 이 변수 없이 연 Claude Code 에서만 실행되므로, 남아 있는 등록이라고 알립니다. 이때 `--scope user` 결과의 `commands` 와 `leftAsIs` 가 모두 비어 있으면 지금 쓰는 개인 설정에 guard 가 없는 것입니다. 개인 설정으로는 보호되지 않는다고 알리고 `/atelier:setup` 으로 등록하도록 안내합니다. `error` 가 있는 파일은 읽지 못했다고 오류와 함께 알립니다. 두 실행에 같은 파일이 나오면 한 번만 알립니다.
- `invalidTimeouts` 가 있으면 `changes` 가 비어 있어도 `settingsPath`·`command`·`timeout` 을 알립니다. `PreToolUse` 와 `PermissionRequest` 의 hook 이고, guard 가 아닌 hook 도 들어 있습니다. `command` 가 `null` 이면 명령을 실행하지 않는 종류의 hook 입니다. Claude Code 가 그 파일 전체를 적용하지 않아서 그 파일의 guard 가 모두 동작하지 않습니다(2.1.358 에서 확인). 고치지 않았으므로 `timeout` 을 지우거나 0보다 큰 숫자로 바꾸도록 안내합니다. 두 실행에 같은 항목이 나오면 한 번만 알립니다.
- stderr 에 `경고:` 가 나오면 `changes` 가 비어 있어도 그대로 알립니다. `timeout` 의 경고는 `invalidTimeouts` 와 같은 내용이므로 한 번만 알립니다. 다른 경고는 등록에 적힌 `--default-branch` 가 이 저장소에서 감지한 기본 브랜치와 달라서, 그 등록이 지금 기본 브랜치를 보호하지 않는다는 뜻입니다. 개인 설정의 값은 이 저장소의 이름과 같아도 언제나 나옵니다. 이름이 다른 저장소의 기본 브랜치를 보호하지 않는다는 뜻입니다. 값은 바꾸지 않았으므로 경고에 나온 고치는 방법을 함께 알리고, settings.json 을 직접 고치지 않습니다.
- `changes` 가 있으면 **반드시 AskUserQuestion 으로 확인한 뒤에만** 바꿉니다. 범위마다 `before` 와 `after` 를 보여 주고, 무엇이 달라지는지 함께 알립니다:
  - **개인 설정**: atelier 를 실행하지 못하면(미설치 포함) 편집과 Bash 가 막힙니다.
  - **프로젝트 설정**: CLI 가 없으면 경고하고 진행합니다. 설치됐는데 고장 났으면 막힙니다. 이 파일을 커밋하면 팀원에게도 적용됩니다.
  - 막혔을 때 푸는 방법과 한계는 `/atelier:setup` 의 "Guard 가 실행되지 않을 때" 가 단일 출처입니다.
- 선택지: `[바꾸기]` `[건너뛰기 (지금 등록 유지)]`. 질문할 수 없는 컨텍스트에서는 묻지 않고 건너뜁니다.
- **바꾸기**를 고른 범위만 같은 명령에서 `--dry-run` 을 빼고 실행합니다.

## 결과 보고

Step 1 출력을 근거로 다음 중 하나를 보고합니다:

- 최신 상태: `atelier CLI is up to date (vX.Y.Z).` → 갱신할 것이 없음을 알립니다
- 갱신 완료: `atelier CLI updated successfully: vA.B.C → vX.Y.Z.` → 이전/새 버전을 알립니다
- 신규 설치: `atelier CLI installed successfully (vX.Y.Z).`

Step 2·3 결과를 산출물별로 이어서 보고합니다:

- `OK` → 최신 상태임을 알립니다
- 갱신됨 → `atelier drift sync` 출력의 백업 경로를 함께 알립니다
- 새로 설치됨 (`NEW`) → 새 버전에서 추가된 정책 룰을 설치했음을 경로와 함께 알립니다
- 건너뜀 (사용자 선택) → 커스터마이즈를 유지했음을 알립니다
- `NOT_INSTALLED` → 해당 모듈이 설치되지 않았음을 알립니다 (문제가 아니며, 필요 시 `/atelier:setup` 안내)

Step 5 에서 guard 등록을 바꿨으면 설정 파일 경로와 `changes[].before` 전체를 알립니다. 되돌릴 때 필요한 값이고, 방법은 `/atelier:setup` 의 "되돌리기" 에 있습니다. 건너뛰었으면 옛 등록을 유지했다고 알립니다.

Step 5 의 `commands`·`leftAsIs`·`elsewhere` 가운데 하나라도 비어 있지 않으면, 등록을 바꾸지 않았어도 다음을 알립니다:

- 1.0.0-rc.1 부터 guard 는 git 문제로 브랜치를 확인하지 못하면 막습니다. 옛 방식으로 등록한 guard 도 같습니다. git 을 실행하지 못하거나 git 이 저장소를 읽지 못하면 편집, Bash 의 파일 수정, `gh pr create` 가 막힙니다. 소유자가 다른 폴더도 여기에 듭니다. git 이 2.22 보다 낮으면 편집과 Bash 의 파일 수정이 막힙니다. 0.68.1 이하에서는 모두 통과했습니다.
- 막히면 차단 메시지에 원인과 푸는 방법이 나옵니다.
- 끄려면 편집기로 `~/.claude/settings.json`(`CLAUDE_CONFIG_DIR` 을 쓰면 그 폴더의 `settings.json`)과 그 저장소의 `.claude/settings.json`·`.claude/settings.local.json` 을 열어 `hooks.PreToolUse` 에서 `atelier git guard` 나 `atelier git pr-guard` 가 든 항목을 지웁니다.

## 에러 처리

- **Rust 툴체인 부재** (`ERROR: Rust toolchain not found.`) → https://rustup.rs/ 에서 설치 후 재실행하도록 안내하고 종료합니다. 다른 작업으로 대체하지 않습니다.
- **버전을 비교하지 못함** (`ERROR: Cannot compare ...`) → 원문을 보여 주고 거기 적힌 방법을 안내한 뒤 종료합니다. 파일을 대신 옮기거나 지우지 않습니다.
- **빌드 실패** → cargo 에러 원문을 보여주고 종료합니다. 설정 파일을 고치려 들지 않습니다.
- **`atelier drift check` exit 2** (`Error: ...`) → 플러그인 원본 누락 또는 인자 오류입니다. Step 1 결과는 그대로 보고하고, 드리프트 점검은 실패했음을 stderr 원문과 함께 알립니다.
- **`atelier drift sync` exit 2** (`Error: ...`) → 설치하지 않은 대상, 마커 손상, 또는 인코딩 거부(CRLF·비 UTF-8 파일은 byte 보존이 불가능해 쓰지 않음)입니다. 직접 파일을 고치려 들지 말고 stderr 원문과 함께 `/atelier:setup` 재실행을 안내합니다.

- **`atelier git setup guard` exit 1** (`Error: ...`) → 설치한 CLI 를 실행하지 못하거나, settings.json 을 읽거나 쓸 수 없거나, 개인 설정에서 `CLAUDE_CONFIG_DIR` 이 절대 경로가 아닌 것입니다. 설정은 바뀌지 않습니다. 앞 Step 의 결과는 그대로 보고하고 stderr 원문을 함께 알립니다. settings.json 을 직접 고치려 들지 않습니다.

## Output Examples

**드리프트 없음 (`drift check` exit 0, Step 3 없음):**

```
claude-md-coding-style-block=OK
user-rules/spec-writing.md=OK
user-rules/rules-writing.md=OK
user-rules/plan-writing.md=OK
user-rules/doc-dependency.md=OK
→ 5 checked, 0 drifted, 0 new, 0 missing
```

**CLAUDE.md 블록 드리프트 → 자동 갱신:**

```
claude-md-coding-style-block=DRIFTED (/Users/me/.claude/CLAUDE.md)
user-rules/spec-writing.md=OK
user-rules/rules-writing.md=OK
user-rules/plan-writing.md=OK
user-rules/doc-dependency.md=OK
→ 5 checked, 1 drifted, 0 new, 0 missing
```

```
synced: coding-style block in /Users/me/.claude/CLAUDE.md (backup: /Users/me/.claude/CLAUDE.md.bak-20260821-093012)
```

→ 보고 예: "CLAUDE.md 코딩 원칙 블록을 최신 템플릿으로 갱신했습니다 (백업: `~/.claude/CLAUDE.md.bak-20260821-093012`)."

**새 정책 룰 추가 → 자동 설치:**

```
claude-md-coding-style-block=OK
user-rules/spec-writing.md=OK
user-rules/rules-writing.md=OK
user-rules/plan-writing.md=OK
user-rules/doc-dependency.md=NEW (/Users/me/.claude/rules/atelier/doc-dependency.md)
→ 5 checked, 0 drifted, 1 new, 0 missing
```

```
installed: /Users/me/.claude/rules/atelier/doc-dependency.md
```

→ 보고 예: "새 버전에서 추가된 정책 룰 `doc-dependency.md` 를 `~/.claude/rules/atelier/` 에 설치했습니다."

**정책 룰 드리프트 → 사용자가 건너뛰기 선택:**

→ 보고 예: "정책 룰 `spec-writing.md` 가 플러그인 원본과 다르지만, 선택에 따라 커스터마이즈를 유지했습니다. 이후에도 갱신하지 않으려면 그대로 두시면 됩니다."

**guard 등록 갱신 → 사용자가 바꾸기 선택:**

→ 보고 예: "개인 설정의 Write/Edit guard 등록을 새 형식으로 바꿨습니다 (`~/.claude/settings.json`). 전에는 `atelier git guard write --opaque-exec ask`, timeout 9 였습니다. 이제 atelier 를 실행하지 못하면 편집이 막힙니다."

**CLI 를 0.68.1 에서 갱신 → guard 등록은 건너뛰기 선택:**

→ 보고 예: "개인 설정의 guard 는 옛 등록을 유지했습니다. 새 CLI 에서는 옛 등록도 git 이 저장소를 읽지 못하면 편집과 Bash 의 파일 수정을 막습니다. 끄려면 편집기로 `~/.claude/settings.json` 의 `hooks.PreToolUse` 에서 `atelier git guard` 가 든 항목을 지우시면 됩니다."
