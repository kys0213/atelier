---
description: 프로젝트에 코드 스타일 룰(언어 무관 base + 언어별 + 앱 성격별)을 설치·갱신·점검하고, 룰·언어·앱 성격을 빼고 되살립니다
argument-hint: "[install|update|check|restore|uninstall]"
allowed-tools: ["Bash", "AskUserQuestion"]
---

# atelier code-style

코드 스타일 룰을 **현재 프로젝트**의 `.claude/rules/atelier/code-style/` 에 설치하고 최신으로 유지합니다. 베이스 룰(`/atelier:setup`)과 달리 user scope 가 아니라 프로젝트 scope 입니다. 언어·앱 성격은 프로젝트마다 다르고, 팀과 함께 커밋해 공유하기 때문입니다.

복사·갱신·점검은 전부 `atelier code-style` CLI 가 합니다. 이 커맨드는 언어와 앱 성격을 고르고, 덮어쓰거나 지우기 전에 확인을 받고, CLI 를 호출합니다. 파일을 직접 복사하거나 고치지 않습니다.

## 세 층

| 층 | 원본 | 설치 위치 | 언제 설치되나 |
|---|---|---|---|
| base | `${CLAUDE_PLUGIN_ROOT}/rules/code-style/base/` | `<프로젝트>/.claude/rules/atelier/code-style/base/` | 항상 (언어를 하나라도 설치하면) |
| 언어 | `${CLAUDE_PLUGIN_ROOT}/rules/code-style/lang/<언어>/` | `<프로젝트>/.claude/rules/atelier/code-style/<언어>/` | `--lang <언어>` |
| 앱 성격 | `${CLAUDE_PLUGIN_ROOT}/rules/code-style/app/<성격>/` | `<프로젝트>/.claude/rules/atelier/code-style/<성격>/` | `--app <성격>` |

- 모든 파일은 **그대로 복사**됩니다. base·앱 성격 룰은 지원하는 모든 언어의 경로를 `paths:` 에 미리 적어 두었습니다. 프로젝트에 없는 언어의 경로는 로드될 일이 없어 해가 없습니다.
- 고를 수 있는 언어는 `lang/` 아래, 앱 성격은 `app/` 아래 디렉토리 이름입니다 (예: 언어 `go`·`rust`, 앱 성격 `cli`·`library`).
- base·앱 성격 룰과 언어 룰이 충돌하면 base·앱 성격 룰이 우선합니다.
- 룰은 **파일 이름으로 나눠 로드**됩니다. 언어의 모든 파일에는 작은 핵심 룰만 로드되고, 역할별 룰은 그 역할의 파일 이름(예: `*_test.go`, `main.rs`, `config.go`, `*_client.go`)을 열거나 편집할 때만 로드됩니다. 파일 이름 컨벤션은 함께 설치되는 `<언어>-file-naming` 룰이 알려 줍니다. 기존 프로젝트의 파일 이름이 다르면 역할 룰이 로드되지 않으니, 설치 뒤 사용자에게 이 점을 안내합니다.
- **설치된 것은 디렉토리로 바로 보입니다**: `base/` 옆에서 `.md` 파일이 있는 디렉토리 = 설치된 언어·앱 성격, `.md` 파일 = 설치된 룰. 뺀 언어·앱 성격의 디렉토리에는 백업만 남습니다. `installed.json` 은 설치된 언어·앱 성격과 프로젝트에 건넨 룰을 기록합니다. CLI 는 이 파일을 다시 쓸 때 모르는 필드를 지우지 않습니다. 마지막 언어를 빼면 파일째 지웁니다. 이 파일이 없으면 디렉토리를 보고 정합니다. 앱 성격의 디렉토리에 원본의 룰과 이름이 같은 파일이 하나 이상 있으면 앱 성격이고, 그 밖의 디렉토리는 `.md` 파일이 있거나 symlink 이면 언어입니다. 비었거나 백업만 남은 디렉토리는 설치된 것이 아닙니다. 기록의 언어 목록에 앱 성격이 적혀 있으면 앱 성격으로 읽고, 기록을 쓰는 명령이 바로잡습니다. 다만 그 앱 성격의 룰이 기록에도 디렉토리에도 없고 직접 만든 `.md` 파일만 있거나 symlink 이면 언어로 둡니다.

### 제어 방법

| 하고 싶은 것 | 방법 |
|---|---|
| 언어·앱 성격 추가 | `install --lang <언어> [--app <성격>]` (Step 2a) |
| 룰 하나 빼기 | 그 사본 파일을 지웁니다. 이후 `EXCLUDED` 로 보고되고 update 가 되살리지 않습니다 |
| 뺀 룰 되살리기 | `restore --rule <그룹>/<파일>` (Step 2d) |
| 언어·앱 성격 빼기 | `uninstall --lang <언어>` / `uninstall --app <성격>` (Step 2e). 디렉토리를 지우는 것은 그 안의 룰을 전부 뺀 것으로 봅니다 |

## Step 0 — atelier CLI 보장

```bash
bash "${CLAUDE_PLUGIN_ROOT}/scripts/ensure-binary.sh"
```

실패하면(cargo 부재 등) 이후 Step 을 진행하지 않고 에러를 안내합니다.

## Step 1 — 동작 선택

인자(`install`·`update`·`check`·`restore`·`uninstall`)가 있으면 그대로 씁니다. 사용자가 자연어로 "이 룰 빼 줘", "다시 넣어 줘", "CLI 룰도 넣어 줘", "Go 룰 지워 줘" 처럼 말하면 위 제어 방법 표로 동작을 고릅니다. 둘 다 아니면 먼저 점검합니다:

```bash
atelier code-style check --plugin-root "${CLAUDE_PLUGIN_ROOT}" --project-dir "${CLAUDE_PROJECT_DIR:-.}"
```

- exit 2 이고 stdout 에 `code-style=NOT_INSTALLED` 로 시작하는 줄이 있으면 설치된 언어가 없는 것입니다. `install` 로 진행합니다.
- 그 밖의 exit 2 는 점검하지 못한 것입니다. 아래 에러 처리를 따릅니다.
- `ORPHANED` 줄에 `outside the project, so not removed` 가 있으면 프로젝트 바깥에 있는 룰입니다. update 는 이 룰을 지우지 않습니다. 줄마다 원문의 안내를 그대로 사용자에게 전합니다. 다른 프로젝트가 함께 쓰는 룰일 수 있으므로 직접 지우지 않습니다.
- 그 밖의 `DRIFTED`·`NEW`·`ORPHANED` 가 있으면 `update` 로 진행합니다. 바깥이라 남는 `ORPHANED` 만 있으면 갱신을 묻지 않고, `update` 도 실행하지 않고 끝냅니다. exit 1 은 이런 줄이 있는 동안 그대로입니다.
- 모두 `OK`·`EXCLUDED` 면 최신 상태임을 알리고 끝냅니다. `EXCLUDED` 가 있으면 그 룰 이름을 함께 보여 줍니다. 다른 언어·앱 성격을 추가하고 싶은지 AskUserQuestion 으로 묻고, 원하면 `install` 로 진행합니다.

## Step 2a — install

1. AskUserQuestion 으로 고릅니다 (둘 다 multiSelect):
   - 언어: `${CLAUDE_PLUGIN_ROOT}/rules/code-style/lang/` 아래 디렉토리 이름 (예: `[go]` `[rust]`). 하나 이상 골라야 합니다.
   - 앱 성격: `${CLAUDE_PLUGIN_ROOT}/rules/code-style/app/` 아래 디렉토리 이름 (예: `[cli]` `[library]`). 고르지 않아도 됩니다. CLI 도구면 `cli`, 다른 프로젝트가 가져다 쓰는 코드면 `library` 를 권합니다.
2. 고른 것마다 `--lang`·`--app` 을 붙여 한 번에 실행합니다:
   ```bash
   atelier code-style install --plugin-root "${CLAUDE_PLUGIN_ROOT}" --project-dir "${CLAUDE_PROJECT_DIR:-.}" --lang go --app cli
   ```
3. 설치한 파일 경로를 보고하고, 팀과 공유하려면 `.claude/rules/atelier/code-style/` 를 커밋하라고 안내합니다. 커밋은 하지 않습니다.

## Step 2b — update

1. Step 1 의 `check` 결과를 사용자에게 보여 줍니다.
2. 아래 가운데 하나라도 있으면 AskUserQuestion 으로 확인합니다. 프로젝트에서 의도적으로 고친 룰일 수 있습니다:
   - `DRIFTED`
   - 바깥이라 남는 것이 아닌 `ORPHANED`
   - 바깥이라 남는 `ORPHANED` 가운데 이름이 `NEW` 인 룰과 대소문자만 다른 것. macOS 처럼 대소문자를 구분하지 않는 곳에서는 둘이 같은 파일이라, update 가 프로젝트 바깥의 그 파일을 백업하고 덮어씁니다. 질문에 그 파일의 경로와, 함께 쓰는 다른 프로젝트에도 적용된다는 것을 덧붙입니다

   물을 내용은 이렇습니다:
   - 질문: "프로젝트의 코드 스타일 룰이 플러그인 원본과 다릅니다. 원본으로 갱신할까요? (바뀐 파일은 백업 후 덮어쓰고, 원본에서 없어진 룰은 백업 후 지웁니다. 프로젝트 바깥의 파일을 가리키는 링크는 백업 없이 링크만 지웁니다)"
   - 선택지: `[갱신 (백업 후 적용)]` `[건너뛰기 (현재 상태 유지)]`
   - 질문할 수 없는 컨텍스트(자동화·headless)에서는 **묻지 않고 건너뛰기**로 처리합니다.
3. 2번에 걸리는 것이 없고 `NEW` 가 있으면 묻지 않고 진행합니다. 덮어쓸 파일이 없습니다.
4. 갱신을 고르면 실행합니다:
   ```bash
   atelier code-style update --plugin-root "${CLAUDE_PLUGIN_ROOT}" --project-dir "${CLAUDE_PROJECT_DIR:-.}"
   ```
   `--lang`·`--app` 을 둘 다 생략하면 설치된 언어·앱 성격 전부를 갱신합니다. 지정하면 그것과 base 만 갱신합니다. `EXCLUDED` 룰은 되살리지 않습니다.
5. 출력에 `kept:` 줄이 있으면 바깥이라 지우지 않은 룰입니다. 원문의 안내를 전하고 `update` 를 되풀이하지 않습니다. 사용자가 지우겠다고 하면, 다른 프로젝트가 쓰지 않는지 먼저 확인받습니다.

이전 버전으로 설치한 프로젝트(`common/` 디렉토리가 있고 `installed.json` 이 없음)는 첫 update 에서 `common/*` 이 `ORPHANED`, `base/*` 가 `NEW` 로 나옵니다. 공통 룰이 `base/` 로 옮겨졌기 때문이며 정상입니다. 갱신하면 `common/` 사본은 백업 후 지워지고 `base/` 가 설치되며 기록 파일이 생깁니다.

## Step 2c — check

Step 1 의 점검만 하고 결과를 보고합니다. 파일을 바꾸지 않습니다.

## Step 2d — restore

뺀 룰(`EXCLUDED`)을 되살립니다. 룰 이름은 `check` 출력의 `code-style/` 뒤 부분입니다 (예: `base/feature-flags.md`, `cli/cli-output.md`).

```bash
atelier code-style restore --plugin-root "${CLAUDE_PLUGIN_ROOT}" --project-dir "${CLAUDE_PROJECT_DIR:-.}" --rule base/feature-flags.md
```

사본이 이미 있는 룰은 건드리지 않습니다. 묻지 않고 진행합니다.

## Step 2e — uninstall

언어나 앱 성격을 뺍니다. 그 사본을 백업 후 지웁니다. 마지막 언어를 빼면 base·앱 성격 룰도 백업 후 지우고 `installed.json` 을 지웁니다. `installed.json` 이 없거나 고른 이름이 언어로 적힌 앱 성격일 때, 고른 디렉토리에 원본의 룰과 이름이 같은 파일이 하나도 없으면 base·앱 성격 룰은 남깁니다. 폴더나 룰 파일이 symlink 이면 링크만 지우고 가리키는 곳은 그대로 둡니다. 폴더의 링크와 프로젝트 바깥의 파일을 가리키는 룰의 링크는 백업 없이 지웁니다. 출력에 `only the link to` 가 있으면 가리키는 곳이 남았다고 알립니다.

1. AskUserQuestion 으로 확인합니다: "`<언어·앱 성격>` 코드 스타일 룰을 프로젝트에서 뺄까요? (사본은 백업 후 지웁니다. 폴더의 링크와 프로젝트 바깥의 파일을 가리키는 링크는 백업 없이 링크만 지웁니다)" — `[빼기]` `[취소]`. 마지막 언어라면 base·앱 성격 룰도 함께 지워진다고 덧붙입니다. 질문할 수 없는 컨텍스트에서는 실행하지 않습니다.
2. 실행합니다:
   ```bash
   atelier code-style uninstall --plugin-root "${CLAUDE_PLUGIN_ROOT}" --project-dir "${CLAUDE_PROJECT_DIR:-.}" --app cli
   ```

## STATUS 와 종료 코드

| STATUS | 뜻 |
|---|---|
| `OK` | 원본과 같음 |
| `DRIFTED` | 원본과 다름 |
| `NEW` | 원본에 새로 생긴 룰이 프로젝트에 없음 |
| `ORPHANED` | 원본에서 없어진 룰의 사본이 프로젝트에 남음 |
| `EXCLUDED` | 프로젝트에 건넸던 룰을 프로젝트가 지움 — 일부러 뺀 룰 |
| `NOT_INSTALLED` | 설치된 언어가 없음. 이름이 룰이 아니라 `code-style` 이고 이 한 줄만 나옴 |

- check: exit `0` 갱신할 것 없음 (`OK`·`EXCLUDED` 만) / `1` `DRIFTED`·`NEW`·`ORPHANED` 발견 / `2` 설치된 언어가 없거나(`NOT_INSTALLED`) CLI 오류.
- install·update·restore·uninstall: exit `0` 성공 / `2` CLI 오류.
- **exit 1 은 실패가 아니라 update 의 입력입니다.** 바깥이라 남는 `ORPHANED` 만 있을 때는 예외입니다 (Step 1 참고).

## 에러 처리

- **ensure-binary 실패** → stderr 원문을 보여 주고 끝냅니다. `Rust toolchain not found` 이면 Rust 툴체인 설치(https://rustup.rs/)를, `Cannot compare` 이면 원문에 적힌 방법을 안내합니다.
- **check 의 exit 2 이고 stdout 에 `code-style=NOT_INSTALLED` 줄이 있음** → 오류가 아니라 설치된 언어가 없는 것입니다 (Step 1 참고).
- **그 밖의 exit 2** → stderr 원문을 보여 줍니다. 파일을 직접 고치지 않습니다. 원문을 읽고 아래에서 맞는 원인을 찾아 안내를 덧붙입니다. 맞는 것이 없으면 원문만 전합니다.
  - 고를 수 없는 언어나 앱 성격 → 고를 수 있는 것을 다시 안내합니다. 원문에 목록이 있습니다.
  - install 에 언어를 주지 않음 → 언어를 하나 이상 고르게 합니다.
  - restore 에 룰을, uninstall 에 언어나 앱 성격을 주지 않음 → 되살리거나 뺄 것을 고르게 합니다.
  - update·restore 를 했는데 설치된 언어가 없음 → `install` 을 먼저 하도록 안내합니다.
  - 설치하지 않은 언어나 앱 성격을 uninstall 함 → 뺄 수 있는 것을 안내합니다. 원문에 설치된 것의 목록이 있습니다.
  - restore 의 룰 이름이 틀림 (설치하지 않은 그룹, 원본에 없는 룰, `<그룹>/<파일>.md` 가 아닌 모양) → `check` 출력의 룰 이름으로 다시 고르게 안내합니다.
  - 플러그인 안의 룰 원본 폴더가 없거나, 원본에서 한 이름이 언어이면서 앱 성격임 → 플러그인 설치가 깨졌습니다. 플러그인 재설치를 안내합니다.
  - `cannot read the install record` 로 시작함 → 설치 기록이 있을 자리에 끊긴 symlink, 폴더, 권한이 없는 파일 같은 것이 있습니다. 막은 경로와 푸는 방법이 원문에 있습니다. 기록을 되찾는 방법을 먼저 안내합니다. 막은 것을 치우고 `install` 하는 방법은 뺀 룰이 되살아나므로, 기록을 되찾을 수 없을 때만 그 점과 함께 안내합니다.
  - `installed.json` 의 내용이 틀림 → 설치 기록이 깨졌습니다. 같은 key 가 두 번 있으면 편집기로 하나만 남기도록 안내합니다. 원문에 key 와 줄 번호가 있습니다. 그 밖에는 기록을 지우지 말고 버전 관리에서 되돌리도록 먼저 안내합니다. 원문에 `has a wrong name` 이 있으면 원문이 짚은 이름만 고쳐도 됩니다. 기록을 지우는 방법은 되돌리거나 고칠 수 없을 때만 안내합니다. 지운 뒤 `update` 하면 뺀 룰이 되살아나므로, 이 점을 먼저 알립니다.
  - `cannot read the rule` 로 시작함 (`cannot read the rules of` 도) → 룰의 사본이나 그룹 폴더가 있는데 읽을 수 없습니다. 끊기거나 자기를 가리키는 symlink, 룰 자리의 폴더나 특수 파일, 그룹 폴더 자리의 파일, 권한이 없는 경로 같은 것입니다. 일부러 뺀 룰이 아닙니다. 막은 경로와 푸는 방법이 원문에 있습니다. 룰을 되찾는 방법(파일이나 폴더를 되돌리기, 링크 고치기, 권한 주기)을 먼저 안내합니다. 막은 것만 치우면 그 룰이 어떻게 되는지도 원문대로 전합니다.
  - uninstall 이 `the rules are outside the project` 로 시작함 → `.claude` 부터 설치 폴더까지의 symlink 가 프로젝트 바깥을 가리켜서 아무것도 지우지 않았습니다. 다른 프로젝트도 같이 쓰는 룰일 수 있습니다. 이 프로젝트에서만 뗄지, 함께 쓰는 룰까지 지울지 사용자에게 묻고 원문의 방법을 안내합니다. 링크를 지우면 그 링크로 쓰던 다른 설정도 함께 떨어집니다. 링크와 바깥의 파일을 직접 지우지 않습니다.
  - uninstall 이 `cannot write to` 나 `cannot remove` 로 시작함 → 설치 기록이나 룰이 든 폴더에 쓰거나 룰을 지울 권한이 없어서 아무것도 바꾸지 않았습니다. 막은 경로와 까닭이 원문에 있습니다. 사용자가 권한을 준 뒤 다시 실행하도록 안내합니다. 권한을 대신 바꾸지 않습니다.
  - `nothing was changed:` 으로 시작하고 `is a symbolic link` 가 있음 → 룰 파일의 symlink 가 프로젝트 바깥의 이름이 다른 파일을 가리킵니다. 원문의 방법대로 사용자가 링크를 지우거나 고치도록 안내합니다. 링크를 지운 룰은 `restore` 로 되살릴 수 있습니다. 링크와 바깥의 파일을 대신 지우지 않습니다.
  - 프로젝트의 룰 사본이 UTF-8 이 아님 → 그 사본의 인코딩을 고치거나 지운 뒤 다시 실행하도록 안내합니다.

## Output Examples

**check — 플러그인 업데이트 뒤 바뀐 룰·새 룰·뺀 룰이 있음 (exit 1):**

```
code-style/base/cohesion.md=OK
code-style/base/comments.md=DRIFTED (/work/my-repo/.claude/rules/atelier/code-style/base/comments.md)
code-style/base/feature-flags.md=EXCLUDED
code-style/go/go-errors.md=OK
code-style/go/go-generics.md=NEW (/work/my-repo/.claude/rules/atelier/code-style/go/go-generics.md)
code-style/cli/cli-output.md=OK
→ 6 checked, 1 drifted, 1 new, 0 orphaned, 1 excluded
```

**check — 설치된 언어가 없음 (exit 2):**

```
code-style=NOT_INSTALLED (/work/my-repo/.claude/rules/atelier/code-style)
```

**install --lang go --app cli (exit 0):**

```
installed: /work/my-repo/.claude/rules/atelier/code-style/base/cohesion.md
installed: /work/my-repo/.claude/rules/atelier/code-style/go/go-principles.md
installed: /work/my-repo/.claude/rules/atelier/code-style/cli/cli-output.md
→ 3 installed, 0 synced, 0 removed, 0 unchanged, 0 excluded
```

**update — 이전 버전 설치본 (exit 0):**

```
installed: /work/my-repo/.claude/rules/atelier/code-style/base/cohesion.md
removed: /work/my-repo/.claude/rules/atelier/code-style/common/cohesion.md (backup: /work/my-repo/.claude/rules/atelier/code-style/common/cohesion.md.bak-20261103-101500)
→ 1 installed, 0 synced, 1 removed, 2 unchanged, 0 excluded
```

→ 보고 예: "공통 룰이 `base/` 로 옮겨져서 `common/cohesion.md` 를 백업 후 지우고 `base/cohesion.md` 를 설치했어요. 팀과 공유하려면 `.claude/rules/atelier/code-style/` 를 커밋해 주세요."

**restore --rule base/feature-flags.md (exit 0):**

```
installed: /work/my-repo/.claude/rules/atelier/code-style/base/feature-flags.md
→ 1 installed, 0 synced, 0 removed, 0 unchanged, 0 excluded
```

**uninstall --app cli (exit 0):**

```
removed: /work/my-repo/.claude/rules/atelier/code-style/cli/cli-output.md (backup: /work/my-repo/.claude/rules/atelier/code-style/cli/cli-output.md.bak-20261103-103000)
→ 0 installed, 0 synced, 1 removed, 0 unchanged, 0 excluded
```

**uninstall — 설치되지 않은 언어 (exit 2):**

```
Error: language not installed: rust (installed: go)
```
