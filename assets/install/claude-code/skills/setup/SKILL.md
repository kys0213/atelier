---
name: setup
description: atelier 의 설치를 확인하고, 말투·규칙·guard·push-check·agent team·모델 확인을 켜거나 끕니다. "guard 켜줘", "atelier 규칙 설치", "atelier 말투 꺼줘" 같은 요청에 사용합니다.
argument-hint: "[status|<켤 항목>|<끌 항목>]"
allowed-tools: ["Bash", "AskUserQuestion"]
version: 1.0.0
---

# atelier setup

설치, 갱신, 제거는 모두 `atelier plugins` CLI 가 합니다. 이 스킬은 무엇을 켜고 끌지 사용자에게 확인받고 CLI 를 부릅니다. `~/.claude` 의 파일을 직접 고치지 않습니다.

## 원칙

1. 먼저 상태를 봅니다. `status` 는 아무것도 바꾸지 않습니다.
2. 바꾸기 전에 `--dry-run` 의 결과를 보여 주고 AskUserQuestion 으로 확인받습니다. 물을 수 없으면 바꾸지 않습니다.
3. 고르지 않은 항목은 그대로 둡니다. `--with` 는 더하기만 하고 `--without` 은 적은 것만 뺍니다.

## 항목

| 항목 | 켜면 |
|---|---|
| `style` | 모든 답변에 atelier 의 말투를 적용합니다 |
| `rules` | `CLAUDE.md` 에 작업 규칙 블록을, `rules/atelier/` 에 문서 규칙을 놓습니다 |
| `guard` | 보호 브랜치에서 편집과 커밋을 막습니다 |
| `push-check` | push 하지 않은 커밋이 열린 PR 에 있으면 끝내기 전에 알립니다 |
| `agent-teams` | Claude Code 의 agent team(실험 기능)을 켭니다 |
| `model-check` | 모델을 정하지 않은 하위 에이전트를 막습니다 |

## Step 1 — 상태 보기

```bash
atelier plugins status
```

`<도구>/<항목>=<STATUS>` 줄을 읽습니다. exit 1 은 할 일이 있다는 뜻이고, 할 일은 괄호 안에 있습니다. guard 가 막는지는 `claude-code/guard=ENFORCED` 일 때만 그렇다고 말합니다. 그때도 저장소 설정, 관리 설정, `claude` 의 실행 인자가 hook 을 끈 것과, 개인 `settings.json` 의 다른 값이 틀려 Claude Code 가 그 파일을 적용하지 않은 것은 알 수 없다고 함께 알립니다.

## Step 2 — 켜기와 끄기

1. 바뀔 내용을 봅니다:
   ```bash
   atelier plugins install --agent claude-code --with rules,guard --dry-run
   ```
   빼려면 `--without style` 처럼 적습니다. 두 인자를 함께 쓸 수 있습니다.
2. 결과를 보여 주고 확인받습니다.
3. `--dry-run` 을 `--yes` 로 바꿔 실행합니다.
4. 출력과 종료 코드를 알립니다. 열린 세션에는 다음에 시작할 때 적용된다고 알립니다.

## 그 밖의 일

- **한 저장소에만 guard 를 켜기**: `git` 스킬의 `atelier git setup guard --scope project` 를 씁니다.
- **갱신**: CLI 를 다시 설치한 뒤 `atelier plugins update` 를 실행합니다. 고치지 않은 것만 바꿉니다.
- **고친 것을 원래대로 되돌리기**: 그 파일이나 블록을 사용자가 지운 뒤 `atelier plugins install --agent claude-code` 를 다시 실행합니다.
- **제거**: 사용자가 터미널에서 `atelier plugins uninstall --agent claude-code` 를 실행하게 합니다. 0 으로 끝나기 전에는 CLI 를 지우지 말라고 알립니다. guard 가 남아 있으면 편집과 Bash 가 모두 막힙니다.
- **옛 플러그인으로 되돌리기**: 옮겨 온 설치면 사용자가 터미널에서 `atelier plugins uninstall --agent claude-code --restore-plugin` 을 실행하게 합니다.
- **어떤 저장소에서만 스킬이 보이지 않음**: 그 저장소에서 `atelier plugins status` 를 실행합니다. 저장소 설정에 남은 옛 플러그인이 나오면 그 줄을 지우라고 알립니다.
- **새 worktree 를 현재 브랜치에서 만들기**: 기본값은 원격 기본 브랜치입니다. 바꾸려면 사용자가 `settings.json` 에 `{ "worktree": { "baseRef": "head" } }` 를 넣습니다.

## 에러 처리

- **`atelier` 를 찾지 못함** → https://github.com/kys0213/atelier 의 설치 절을 안내하고 끝냅니다.
- **exit 1** → 출력의 할 일을 그대로 전합니다. 거절한 이유가 파일의 내용이면 대신 고치지 않습니다.
- **exit 2** → 인자가 틀렸습니다. 항목의 이름을 위 표와 견줍니다.
