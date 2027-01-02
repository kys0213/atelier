# atelier CLI 하나로 여러 코딩 에이전트에 같은 버전을 적용한다

> **Plan — 이 시점의 결정 기록.** 현재 정책의 신뢰 소스가 아니다.
> 날짜: 2027-01-02 · 브랜치: feat/embedded-assets · 이슈: 없음 · 승인 출처: 작업 지시(설계 수락과 아래 "정한 것")

## 요약

**CLI 가 산출물을 품고, 도구마다 정해진 자리에 놓아요.** 명령은 `atelier plugins install|update|uninstall|status` 넷이에요. `install.sh` 를 다시 실행하면 CLI 와 산출물이 함께 바뀌어요.

| 도구 | 적용할 수 있는 것 | 편집·커밋 차단 | 첫 지원 |
|---|---|---|---|
| Claude Code | 전부 | guard 를 켜면 막아요. guard 가 실패해도 막아요 | 묶음 2, 3 |
| Codex | 스킬, 상시 규칙, hook | 사용자가 hook 을 승인한 동안만 막아요. 빈틈이 있어요 | 묶음 4 |
| Antigravity | 스킬, 상시 규칙 | **지원하지 않아요.** 실제 차단을 확인한 뒤에 더해요 | 묶음 5 |
| Grok Build (옛 이름은 Cursor) | 스킬, 상시 규칙, hook. 모두 문서로만 확인했어요 | **확인하지 못했어요** | 묶음 6 |
| Orca | 따로 놓을 것이 없어요. Orca 가 띄운 에이전트가 위의 것을 읽어요 | 띄운 에이전트를 따라요 | 묶음 3, 4 에서 확인 |

**기존 플러그인은 지울 수 있어요.** 새 배치는 옛 플러그인이 설치된 동안 로드되지 않고, 옛것을 uninstall 하는 순간 로드돼요. 그래서 두 번 적용되는 구간이 없고, 다시 설치하면 되돌아가요. 셋 다 실행해서 확인했어요.

**기존 설계에서 크게 바꾼 것은 셋이에요.**

1. 로컬 마켓플레이스 대신 `~/.claude/skills/atelier` 에 놓아요.
2. 옛 플러그인을 꺼 두지 않고 uninstall 해요. 꺼 두기만 하면 옛것과 새것이 모두 로드되지 않아요.
3. Codex 의 hook 을 플러그인에 넣지 않고 `~/.codex/hooks.json` 에 적어요. 플러그인에 넣으면 스킬 한 줄만 바뀌어도 다시 승인해야 해요.

**순서**는 기본 안대로 Claude Code 대체가 먼저, 그다음 Codex 예요. 사람이 정한 것은 [정한 것](#정한-것)에 있어요.

## 요구사항

- CLI 하나를 설치하면 Claude Code, Codex, Grok Build, Antigravity, Orca 에 같은 버전의 atelier 가 적용돼요.
- 기존 Claude Code 플러그인을 지울 수 있어요. 옮기는 동안 두 번 적용되지 않아요.
- 사용자가 고친 파일을 덮어쓰거나 지우지 않아요.
- 없는 기능은 대체하거나 지원하지 않는다고 보여 줘요.
- 1.0.0 의 [명령 계약](../spec/concerns/cli-contract.md)을 깨지 않아요.

이 문서는 [2026-12-27 설계](2026-12-27-atelier-cli-unification.md)의 구현 순서 7 과 9 를 이어서 써요. 바꾼 것은 [기존 설계에서 바꾼 것](#기존-설계에서-바꾼-것)에 모았어요.

### 범위 밖

- 도구를 더하는 공통 틀. 도구마다 모듈 하나를 두고, 같은 코드가 세 번 나오기 전에는 묶지 않아요.
- 저장소 단위 설치. 사용자 전체에만 놓아요. 지금 있는 프로젝트 guard 와 코드 스타일 룰은 그대로예요.
- 클라우드 세션, `~/.grok` 을 쓰는 터미널 제품 `grok`, Windows.

## 확인한 방법과 등급

macOS arm64 에서 임시 HOME 과 임시 저장소로 2027-01-02 에 확인했어요. 로그인하지 않았고 모델의 응답은 로컬 가짜 서버가 냈어요. 그래서 도구가 무엇을 읽고 막는지는 확인했지만, 실제 모델이 스킬을 어떻게 고르는지는 확인하지 않았어요.

| 표시 | 뜻 |
|---|---|
| **[직접]** | 실행해서 확인했어요 |
| **[문서]** | 공식 문서나 공개 소스로만 확인했어요 |
| **[추측]** | 근거에서 끌어낸 것이고 확인하지 않았어요 |
| **[미확인]** | 확인하지 못했어요 |

| 도구 | 버전 | 확인 수준 |
|---|---|---|
| Claude Code | 2.1.358 | 로컬 가짜 서버로 세션까지 실행 |
| Codex CLI | 0.180.0 | 로컬 가짜 서버로 `codex exec` 까지 실행 |
| Antigravity CLI `agy` | 1.6.4 | 설치, 목록, 검사까지. 세션은 로그인이 필요해 실행하지 못함 |
| Grok Build | 문서의 데스크톱 3.36, 터미널 2.0.31 | 이 컴퓨터에 없어서 문서만 |
| Orca | 1.4.329 | 읽기 명령과 문서. 세션을 띄워 보지 않음 |
| atelier | 1.0.0 | guard 와 push-check 를 도구별 입력으로 실행 |

## 도구마다의 지원

### 한눈에

| 산출물 | Claude Code | Codex | Antigravity | Grok Build | Orca |
|---|---|---|---|---|---|
| 스킬 | 됨 [직접] | 됨 [직접] | 설치됨 [직접], 로드 [문서] | 됨 [문서] | 자기 것 없음 |
| 상시 규칙 | 됨 [직접] | 됨 [직접] | 설치됨 [직접], 로드 [문서] | 됨 [문서] | 자기 것 없음 |
| 막는 hook | 됨 [직접] | 승인 뒤에 됨 [직접] | 형식은 있음 [문서], 차단 [미확인] | 형식은 있음 [문서], 차단 [미확인] | 자기 것 없음 |
| 세션 시작 hook | 됨 [직접] | 승인 뒤에 됨 [직접] | 있음 [문서] | 있음 [문서] | 자기 것 없음 |
| 응답이 끝날 때의 hook | 됨 [직접] | 승인 뒤에 됨 [직접] | 있음 [문서] | 있음 [문서] | 자기 것 없음 |
| 세션 종료 hook | 있음 [문서] | 있음. 흐름을 바꾸지 못함 [문서] | 없음 [문서] | 있음. 출력을 쓰지 않음 [문서] | 자기 것 없음 |
| 명령 | 됨 [직접] | 없어짐. 스킬로 부름 [문서] | 스킬이 명령이 됨 [문서] | 됨 [문서] | 자기 것 없음 |
| 하위 에이전트 정의 | 됨 [문서] | 됨. 플러그인에는 못 담음 [문서] | 됨 [문서] | 됨 [문서] | 자기 것 없음 |
| 답변 스타일 | 됨 [직접] | 없음 [문서] | 찾지 못함 [문서] | 찾지 못함 [문서] | 자기 것 없음 |

- atelier 가 쓰는 종료 쪽 hook 은 응답이 끝날 때의 `Stop` 하나예요. 세션 종료 hook 은 어느 도구에도 놓지 않아요.
- atelier 에는 하위 에이전트 정의 파일이 없어요. `orchestrator` 스킬이 실행할 때 프롬프트로 띄워요. 그래서 이 행은 모든 도구에서 놓을 것이 없어요.

### Claude Code

`~/.claude` 는 `CLAUDE_CONFIG_DIR` 이 있으면 그 폴더예요.

| 산출물 | 사용자 전체 | 저장소 | 형식 | 근거 |
|---|---|---|---|---|
| 스킬 | `~/.claude/skills/<이름>/`, 플러그인 | `.claude/skills/` | `SKILL.md` | [직접], [skills](https://code.claude.com/docs/en/skills) |
| 상시 규칙 | `~/.claude/CLAUDE.md`, `~/.claude/rules/*.md` | `CLAUDE.md`, `.claude/rules/` | Markdown. `paths` 로 경로를 좁혀요. 플러그인에는 담을 수 없어요 | [직접], [memory](https://code.claude.com/docs/en/memory) |
| 막는 hook | `~/.claude/settings.json`, 플러그인 `hooks/hooks.json` | `.claude/settings.json` | `PreToolUse`. 종료 코드 2 가 차단이고, 2.1.295 부터 `onFailure: "block"` 이 실패도 막아요 | [직접], [hooks](https://code.claude.com/docs/en/hooks) |
| 세션 hook | 위와 같음 | 위와 같음 | `SessionStart`, `Stop`, `SessionEnd` | `SessionEnd` 만 [문서] |
| 명령 | 스킬과 합쳐짐 | 같음 | `/atelier:<이름>` | [직접], [skills](https://code.claude.com/docs/en/skills) |
| 하위 에이전트 | `~/.claude/agents/` | `.claude/agents/` | Markdown | [문서], [sub-agents](https://code.claude.com/docs/en/sub-agents) |
| 답변 스타일 | 플러그인 `output-styles/`, `~/.claude/output-styles/` | `.claude/output-styles/` | Markdown. `force-for-plugin` 이 자동으로 켜요 | 플러그인은 [직접], [output-styles](https://code.claude.com/docs/en/output-styles) |

- `~/.claude/skills/<이름>/` 에 `.claude-plugin/plugin.json` 이 있으면 설치 명령 없이 플러그인으로 로드돼요. 스킬, hook, 함수 hook, 답변 스타일, 사용자 옵션이 모두 동작했어요 [직접], [loading](https://code.claude.com/docs/en/plugins/loading). 이 방식이 생긴 최소 버전은 변경 기록에서 찾지 못했어요 [미확인].
- 관리 설정이 이 방식을 막을 수 있어요 [문서]. 클라우드 세션은 사용자 전체에 놓은 것을 읽지 않아요 [문서], [cloud](https://code.claude.com/docs/en/cloud-environments).

### Codex

`~/.codex` 는 `CODEX_HOME` 이 있으면 그 폴더예요.

| 산출물 | 사용자 전체 | 저장소 | 형식 | 근거 |
|---|---|---|---|---|
| 스킬 | 플러그인, `~/.agents/skills/` | `.agents/skills/` | `SKILL.md`. 플러그인의 것은 `atelier:git` 처럼 접두사가 붙어요. 기본 목록에는 이름만 들어가요 | [직접], [build-skills](https://learn.chatgpt.com/docs/build-skills) |
| 상시 규칙 | `~/.codex/AGENTS.md` | `AGENTS.md` (합쳐서 32KiB) | Markdown. include 와 경로 조건이 없어요. 전역 파일은 50KB 도 잘리지 않았어요 | [직접], [agents-md](https://learn.chatgpt.com/docs/agent-configuration/agents-md) |
| 막는 hook | `~/.codex/hooks.json`, 플러그인 | `.codex/hooks.json` | `PreToolUse`, 종료 코드 2. `onFailure: "block"` 이 실패, 시간 초과, 없는 명령을 막았어요 | [직접], [hooks](https://learn.chatgpt.com/docs/hooks). `onFailure` 는 공개 문서에 없고 [소스](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/protocol/src/hooks.rs)에 있어요 |
| 세션 hook | 위와 같음 | 위와 같음 | `SessionStart`, `Stop`, `SessionEnd` | `SessionEnd` 만 [문서] |
| 명령 | 없음. `$atelier:git` 으로 스킬을 불러요 | 없음 | 사용자 프롬프트는 0.117.0 에서 없어졌어요 | [문서], [관리자 답변](https://github.com/openai/codex/issues/15972) |
| 하위 에이전트 | `~/.codex/agents/*.toml` | `.codex/agents/*.toml` | TOML | [문서], [subagents](https://learn.chatgpt.com/docs/agent-configuration/subagents) |
| 답변 스타일 | 없음 | 없음 | `AGENTS.md` 의 작문 절로 대신해요 | [문서] |

**hook 의 조건과 빈틈**이에요.

- 사용자가 `/hooks` 나 시작 화면에서 승인해야 돌아요. 승인 전에는 `codex exec` 가 아무 안내 없이 건너뛰어요 [직접].
- `hooks.json` 의 승인은 정의와 배열 위치에 묶여요. 앞에 다른 항목이 끼면 풀려요 [직접].
- 플러그인 hook 의 승인은 플러그인 폴더 전체에 묶여요. 어느 파일이 바뀌어도 풀려요 [직접].
- 이미 도는 셸에 입력을 보내는 `write_stdin` 에서는 hook 이 돌지 않아요 [문서].
- `apply_patch` 의 입력에는 `file_path` 가 없고 patch 본문만 있어요 [문서]. 지금의 guard 1.0.0 은 세션 폴더의 브랜치만 봐요. 기능 브랜치에서 절대 경로로 다른 저장소의 `main` 을 고치는 patch 는 통과했어요 [직접].

### Antigravity

앱과 `agy` 가 `~/.gemini/config/` 를 함께 읽어요 [문서].

| 산출물 | 사용자 전체 | 저장소 | 형식 | 근거 |
|---|---|---|---|---|
| 스킬 | 플러그인, `~/.gemini/config/skills/`, `~/.agents/skills/` | `.agents/skills/` | `SKILL.md`. 미리 읽는 본문은 24,000 byte 에서 잘려요 | 설치와 검사 [직접], [skills](https://antigravity.google/docs/skills) |
| 상시 규칙 | 플러그인 `rules/`, `~/.gemini/GEMINI.md`, `~/.gemini/config/rules/*.md` | `AGENTS.md`, `GEMINI.md`, `.agents/rules/*.md` | 파일마다 24,000 byte. `rules/*.md` 는 `trigger` 가 없으면 버려져요 | 잘린다는 경고 [직접], [rules](https://antigravity.google/docs/rules) |
| 막는 hook | 플러그인 `hooks.json`, `~/.gemini/config/hooks.json` | `.agents/hooks.json` | 종료 코드 0 과 `{"decision":"deny"}` 로만 막아요. 0 이 아닌 코드, 시간 초과, 깨진 JSON 은 통과해요 | [문서], [hooks](https://antigravity.google/docs/hooks) |
| 세션 hook | 위와 같음 | 위와 같음 | `SessionStart`, `Stop`. 세션 종료는 없어요 | [문서] |
| 명령 | 스킬이 `/<이름>` 이 돼요 | 같음 | 접두사가 붙는지 두 문서가 서로 달라요 | [미확인], [탐색](https://antigravity.google/docs/customization-discovery), [명령](https://antigravity.google/docs/slash-commands) |
| 하위 에이전트 | `~/.gemini/config/agents/` | `.agents/agents/` | Markdown | [문서], [subagents](https://antigravity.google/docs/subagents) |
| 답변 스타일 | 찾지 못함 | 찾지 못함 | 상시 규칙의 작문 절로 대신해요 | [문서] |

- `agy plugin install <폴더>` 는 `~/.gemini/config/plugins/atelier` 로 복사해요. 다시 설치하면 교체하고, 꺼 둔 상태를 유지해요 [직접].
- 지금의 커밋 guard 는 `agy` 의 입력을 알아보지 못해 0 으로 끝나요. 입력은 문서의 형식으로 만들었어요 [직접].

### Grok Build

Cursor 가 2026-11-30 에 이름을 바꾼 것이에요 [문서], [공지](https://grok.com/news/cursor-is-now-grok-build). 데스크톱 앱은 `.cursor` 폴더를 계속 읽어요. 이 절은 모두 [문서]예요.

| 산출물 | 사용자 전체 | 저장소 | 형식 | 근거 |
|---|---|---|---|---|
| 스킬 | `~/.cursor/skills/`, `~/.agents/skills/`, 로컬 플러그인 | `.cursor/skills/`, `.agents/skills/` | `SKILL.md`. `~/.claude/skills/` 도 읽어요 | [skills](https://docs.grok.com/build/agents-window/skills) |
| 상시 규칙 | `~/.cursor/rules/` | `.cursor/rules/*.mdc`, `AGENTS.md`, `CLAUDE.md` | `.mdc` 의 `alwaysApply`, `globs` | [rules](https://docs.grok.com/build/agents-window/rules) |
| 막는 hook | `~/.cursor/hooks.json`, 로컬 플러그인 | `.cursor/hooks.json` | `preToolUse`, `beforeShellExecution`. 종료 코드 2 로 막고, `failClosed` 가 실패도 막아요 | [hooks](https://docs.grok.com/build/agents-window/hooks) |
| 세션 hook | 위와 같음 | 위와 같음 | `sessionStart`, `stop`, `sessionEnd` | 위와 같음 |
| 명령 | `~/.cursor/commands/` | `.cursor/commands/` | Markdown | [사용자화](https://docs.grok.com/build/agents-window/customize-cursor) |
| 하위 에이전트 | `~/.cursor/agents/` | `.cursor/agents/` | Markdown | [subagents](https://docs.grok.com/build/agents-window/subagents) |
| 답변 스타일 | 찾지 못함 | 찾지 못함 | `alwaysApply` 규칙으로 대신해요 | — |

- 기본으로 켜진 설정이 `~/.claude/settings.json` 의 hook 도 읽어요. 출처가 다른 같은 hook 은 모두 돌아요 ([다른 도구의 hook](https://docs.grok.com/build/agents-window/reference/third-party-hooks)). 그래서 Claude Code 에 적용한 guard 와 스킬이 Grok Build 에서도 보일 거예요 [추측].
- 로컬 플러그인은 `~/.cursor/plugins/local/<이름>` 에 **복사**해야 해요. 밖을 가리키는 symlink 는 건너뛰어요.
- 편집 도구가 hook 에 넘기는 파일 경로의 필드 이름이 문서에 없어요 [미확인].

### Orca

Orca 는 에이전트를 띄우는 앱이라 스킬, 규칙, 에이전트 hook 을 직접 실행하지 않아요. Orca 플러그인은 아직 스킬을 담을 수 없어요 [문서], [manifest](https://github.com/stablyai/orca/blob/main/docs/reference/plugin-manifest.md).

**이 문서에서 "Orca 에 적용됐다"는 아래 둘이 모두 참이라는 뜻이에요.**

1. Orca 가 띄운 에이전트가 그 도구에 적용한 것과 같은 버전을 읽어요. `atelier plugins` 가 맡아요.
2. Orca 자동화가 그 컴퓨터의 CLI 를 불러요. 1.0.0 의 `atelier ade plugin install --orca` 가 이미 맡아요.

| Orca 가 띄우는 방법 | 읽는 설정 | 우리 산출물 |
|---|---|---|
| Claude Code, 기본 로그인 | `~/.claude` [문서], [claude-code](https://orca.dev/docs/agents/claude-code) | 보일 거예요 [추측] |
| Claude Code, 추가한 계정 | 계정마다 다른 폴더. 사용자 스킬을 하나씩 링크해요 [문서] | 링크를 한 단계 더 거쳐도 목록에 나왔어요 [직접]. 규칙과 guard 는 [미확인] |
| Codex, 기본 로그인 | `~/.codex` [문서], [codex](https://orca.dev/docs/agents/codex) | 보일 거예요 [추측] |
| Codex, 추가한 계정 | 계정마다 다른 `CODEX_HOME`. `AGENTS.md` 와 `plugins` 를 링크하고, `hooks.json` 은 목록에 없어요 [문서] | 스킬과 규칙은 [추측], **hook 과 승인은 [미확인]** |
| Antigravity, Google 이 아닌 로그인 | Orca 가 가진 다른 폴더 [문서] | [미확인] |
| SSH, VM, 다른 컴퓨터 | 그 컴퓨터의 설정 [추측] | 그 컴퓨터에도 CLI 를 설치해야 해요 |

Orca 는 `~/.claude/settings.json`, `~/.codex/hooks.json`, `~/.gemini/config/hooks.json` 에 자기 상태 hook 을 적어요 [직접]. 우리 항목은 이 항목을 옮기거나 지우지 않아야 해요.

## 구조

### 공통 원본 하나

```mermaid
flowchart LR
  SRC["assets/ 공통 원본<br/>스킬 · 공통 규칙 · Claude 전용 규칙"] -->|빌드할 때 넣음| BIN["~/.local/bin/atelier"]
  BIN -->|plugins install, update| CC["Claude Code"]
  BIN -->|plugins install, update| CX["Codex"]
  BIN -->|plugins install, update| AG["Antigravity"]
  BIN -->|plugins install, update| GB["Grok Build"]
  BIN -->|쓴 것의 digest| REC["~/.atelier/install.json"]
  CC & CX -.->|hook 이 부름| BIN
```

- 산출물을 바이너리에 넣어요. 따로 내려받는 것이 없어서 CLI 와 산출물의 버전이 처음부터 같아요.
- 지금 `--plugin-root` 가 필요한 `drift` 와 `code-style` 은 생략하면 바이너리에 든 원본을 써요. 값을 주면 지금과 같고, 옛 플러그인의 배치도 그대로 읽어요. 빈 값은 생략이 아니라서 지금처럼 거절해요. 예외는 [기존 명령과 설치 기록](#기존-명령과-설치-기록)의 하나뿐이에요.
- **스킬 본문은 하나예요.** `AskUserQuestion` 같은 도구 이름을 "사용자에게 묻는다"처럼 동작으로 바꿔 써요. 도구마다 본문을 만들지 않아요.
- **상시 규칙은 둘로 나눠요.** 모든 도구가 쓰는 부분과 Claude Code 에만 맞는 부분이에요. 템플릿 파일은 하나로 두고 코드가 Claude 전용 부분을 빼요. 파일을 나누면 옛 배치를 준 `--plugin-root` 가 깨져요. 지금 템플릿은 26,283 byte 라서 Antigravity 에서 잘려요. 가장 큰 작업 흐름 절(7,774 byte)의 `orchestrator` 부분이 Claude 전용이에요. 공통 부분이 24,000 byte 를 넘으면 테스트가 실패해요.
- **`orchestrator` 스킬은 Claude Code 에만 놓아요.** Claude Code 의 조율 도구에 기대고, 본문도 Antigravity 의 한도를 넘어요.
- 보고서 script 두 개는 `communicate` 스킬의 폴더로 옮겨요. `${CLAUDE_PLUGIN_ROOT}` 없이 상대 경로로 부를 수 있어요.

### 도구마다 놓는 곳

| | Claude Code | Codex | Antigravity | Grok Build |
|---|---|---|---|---|
| 우리 사본 | `~/.atelier/agents/claude-code/<버전>-<digest 8자>/` | `~/.atelier/agents/codex/` | `~/.atelier/agents/antigravity/` | 없음 |
| 스킬 | `~/.claude/skills/atelier` → `current` → 위 폴더 | 위 폴더를 로컬 마켓플레이스로 등록하고 `codex plugin add` | `agy plugin install` | `~/.cursor/plugins/local/atelier/` 로 복사 |
| 상시 규칙 | `~/.claude/CLAUDE.md` 의 블록, `~/.claude/rules/atelier/` | `~/.codex/AGENTS.md` 의 블록 | 플러그인 `rules/AGENTS.md` | 플러그인 `rules/*.mdc` |
| guard | `~/.claude/settings.json` (지금의 `git setup guard`) | `~/.codex/hooks.json` 의 끝 | 놓지 않음 | 플러그인 `hooks/hooks.json` |
| push-check | 플러그인 `Stop` hook | `~/.codex/hooks.json` 의 끝 | 놓지 않음 | 실측 뒤에 정함 |
| 갱신 | `current` 를 새 폴더로 바꿈 | 폴더를 바꾸고 `plugin add` 다시 실행 | `plugin install` 다시 실행 | 폴더 교체 |

**Claude Code**

- 폴더 이름에 digest 를 넣어요. 선택 항목을 바꾸면 같은 버전이라도 내용이 달라져서, 쓰고 있는 폴더를 고치지 않으려는 거예요.
- 링크를 바꾸면 다음 세션부터 새 버전이 돌아요 [직접]. 도는 세션을 위해 직전 폴더 하나를 남겨요.
- `CLAUDE_CONFIG_DIR` 을 따르고 쓴 폴더를 기록해요. 기록과 다른 폴더에서 부르면 바꾸지 않고 알려요. 설정 폴더 여럿을 함께 관리하지 않아요.

**Codex**

- 플러그인에는 스킬만 넣어요. 그래서 갱신해도 hook 의 승인이 남아요.
- 마켓플레이스 등록은 symlink 를 실제 경로로 풀어 저장해요 [직접]. 그래서 버전 폴더와 링크 대신 고정된 폴더 하나를 써요.
- 꺼 둔 플러그인은 `plugin add` 가 다시 켜요 [직접]. 꺼져 있으면 갱신하지 않고 `status` 에 보여 줘요.
- `~/.codex/AGENTS.override.md` 가 있으면 `AGENTS.md` 를 읽지 않아요 [문서]. 할 일로 알려요.

**Codex 의 hook 명령**은 아래로 고정해요. 한 글자만 바뀌어도 승인이 풀려요.

```text
"$HOME"/.local/bin/atelier git guard write --input codex --project-dir . || { c=$?; [ $c = 2 ] || echo '<막은 이유와 푸는 방법>' >&2; exit 2; }
"$HOME"/.local/bin/atelier git guard commit --input codex --project-dir . || { c=$?; [ $c = 2 ] || echo '<막은 이유와 푸는 방법>' >&2; exit 2; }
"$HOME"/.local/bin/atelier session push-check --project-dir .
```

- guard 둘은 Claude Code 용 등록처럼 문자열 안에서 모든 실패를 2 로 바꿔요. 바이너리가 없어도 막아요. Codex 는 표준 오류가 빈 2 를 차단이 아니라 실패로 봐서 [문서], [소스](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/hooks/src/events/pre_tool_use.rs), 이유를 꼭 출력해요. 이유의 문장도 묶음 4 에서 한 번 정하면 바꾸지 않아요.
- `--input codex` 는 새 인자예요. guard 가 `apply_patch` 의 본문에서 모든 경로를 읽고, 기대한 필드가 없으면 막아요. 나중에 더하면 모든 사용자가 다시 승인해야 해서 첫 버전부터 넣어요. 인자가 없는 지금의 호출은 바뀌지 않아요.
- matcher 는 차례로 `apply_patch`, `Bash` 이고 `timeout` 은 30초예요. 이 값도 승인에 묶여서 함께 고정해요. 셸로 파일을 고치는 명령은 지금처럼 `commit` 쪽이 봐요.
- guard 둘에는 `onFailure: "block"` 을 함께 적어요. 시간 초과와 문자열을 읽지 못하는 셸은 이 필드가 막아요. push-check 에는 적지 않아요. 확인이 실패했다고 대화를 계속하게 만들지 않으려는 거예요.
- push-check 1.0.0 은 Codex 형식의 `Stop` 입력을 그대로 받아, 열린 PR 에 push 하지 않은 커밋이 있으면 `{"decision":"block"}` 을 냈어요 [직접]. Codex 는 이 응답을 받으면 대화를 이어 가요 [직접].
- **CLI 는 승인을 대신 기록하지 않아요.** 파일에 직접 적어도 동작하지만 [직접], 그러면 어떤 script 든 atelier 를 거쳐 hook 을 승인시킬 수 있어요.

### 없는 기능의 대체

| 산출물 | Codex | Antigravity | Grok Build |
|---|---|---|---|
| 답변 스타일 | 상시 규칙의 작문 절. 켜고 끄지 못해요 | 같음 | 같음 |
| `/atelier:<이름>` | 스킬 호출 | 스킬 호출 | 스킬 호출 |
| 하위 에이전트의 모델 확인 | **지원 안 함** | **지원 안 함** | **지원 안 함** |
| `orchestrator` | **지원 안 함** | **지원 안 함** | **지원 안 함** |
| 경로로 좁힌 정책 규칙 4개 | **지원 안 함.** 경로 조건이 없어요 | **지원 안 함.** `trigger: glob` 으로 바꿀 수 있지만 요청이 있을 때 해요 | **지원 안 함.** `globs` 로 바꿀 수 있지만 요청이 있을 때 해요 |
| 프로젝트의 코드 스타일 룰 | **지원 안 함** | **지원 안 함** | **지원 안 함** |
| guard | 승인 뒤에 막음. 빈틈 있음 | **지원 안 함** | 실측 전에는 **확인하지 못함** |

### 명령

| 명령 | 하는 일 |
|---|---|
| `atelier plugins install --agent <도구>…` | 바꿀 것을 보여 주고 확인받은 뒤 놓아요. 다시 실행하면 이어서 해요 |
| `atelier plugins update [--agent <도구>]` | 기록에 있는 도구를 지금 바이너리의 내용으로 맞춰요. 생략하면 전부예요. 내리는 것도 같은 명령이에요 |
| `atelier plugins uninstall --agent <도구>…` | 우리가 쓴 그대로인 것만 지워요. 옛 플러그인은 설치하지 않아요 |
| `atelier plugins uninstall --agent claude-code --restore-plugin` | 옮겨 온 설치를 옛 플러그인으로 되돌려요. [제거와 되돌리기](#제거와-되돌리기) |
| `atelier plugins status [--agent <도구>]` | 놓인 것, 버전, 사용자가 고친 것, 할 일을 보여 줘요. 아무것도 바꾸지 않아요 |

- `--agent` 는 정해진 값만 받아요: `claude-code`, `codex`, `antigravity`. `grok-build` 는 실측한 뒤에 더해요. 값도 지금의 제품 이름을 따르고, 놓는 폴더는 그대로 `.cursor` 예요. `orca` 는 값이 아니에요. `install` 과 `uninstall` 은 생략하면 2 예요. 설치된 도구를 찾아 알아서 놓지 않아요.
- `install --with <항목>,…` 으로 선택 항목을 골라요: `style`, `rules`, `guard`, `push-check`, `agent-teams`, `model-check`. 고른 것에 더하기만 하고, 적지 않은 항목은 바꾸지 않아요.
- `install --without <항목>,…` 은 고른 것에서 빼고 `uninstall` 과 같은 규칙으로 지워요. 고르지 않은 항목을 적으면 바꾸는 것이 없어요. 뺀 guard 를 사용자가 고쳐 뒀으면 남기고 1 이에요.
- 두 인자의 값이 비었거나, 모르는 항목이거나, 같은 항목을 둘에 모두 적으면 2 예요.
- 둘 다 생략했을 때 기록이 있으면 고른 것을 유지해요. 기록이 없으면 터미널에서는 하나씩 물어요. 터미널이 아니거나 `--yes` 를 줬으면 묻지 않고 스킬만 놓아요. 옛 플러그인에서 옮길 때는 `--yes` 여도 [이어받는 항목](#제거와-되돌리기)이 기본값이에요.
- 처음 설치할 때 이미 있는 규칙과 guard 가 우리가 쓴 그대로이면 고른 것으로 이어받고 계획에 적어요.
- `--agent` 를 여러 개 주면 도구마다 더하고 빼요. 그 도구가 지원하지 않는 항목은 `UNSUPPORTED` 로 보여 줘요. 준 도구가 모두 지원하지 않는 항목이면 2 예요.
- **guard 만 빼는 방법**은 `install --agent claude-code --without guard` 예요.
- `--yes` 와 `--dry-run` 은 `ade plugin` 과 같아요. 터미널이 아닌 곳에서 `--yes` 가 없으면 계획만 보여 줘요.

**종료 코드**

| 코드 | 뜻 |
|---|---|
| 0 | 끝났고 할 일이 없어요. "지원 안 함"과 사용자가 고쳐 둔 것만 있어도 0 이에요. 고친 것이 guard 이면 1 이에요 |
| 1 | 거절했거나, 실패했거나, 확인하지 못했거나, 사용자가 할 일이 남았어요. Codex 에 hook 을 처음 놓으면 승인이 남아 1 이에요. 제거한 뒤 CLI 를 부르는 hook 이 남아도 1 이에요 |
| 2 | 인자가 틀렸어요 |

**0 은 guard 가 막는다는 뜻이 아니에요.** guard 를 고르지 않았거나 도구가 지원하지 않아도 0 이에요. 막는지는 `<도구>/guard` 줄로 판단해요. 이 문장을 계약에도 적어요.

**`status` 의 상태 줄**은 지금의 [상태 줄 규칙](../spec/concerns/cli-contract.md#상태-줄)을 따라 `<도구>/<산출물>=<STATUS>` 로 내고 계약으로 고정해요. JSON 은 만들지 않아요.

```text
claude-code/skills=OK (1.2.0)
claude-code/guard=ENFORCED
codex/skills=OK (1.2.0)
codex/rules=MODIFIED (~/.codex/AGENTS.md)
codex/guard=UNTRUSTED (Codex 에서 /hooks 를 열어 승인하세요)
codex/orchestrator=UNSUPPORTED
antigravity/guard=UNSUPPORTED
```

| STATUS | 뜻 | 종료 코드 |
|---|---|---|
| `OK` | 지금 바이너리의 내용과 같고 켜져 있음 | 0 |
| `ENFORCED` | guard 만. 실측한 도구이고, 아래 조건을 모두 확인함 | 0 |
| `PARTIAL` | guard 만. 위와 같지만 알려진 빈틈이 있음. Codex 가 여기예요 | 0 |
| `MODIFIED`, `DISABLED` | 사용자가 고치거나 껐음. 건드리지 않음 | 0. guard 는 1 |
| `UNSUPPORTED`, `NOT_INSTALLED` | 지원하지 않음, 고르지 않음 | 0 |
| `OUTDATED` | 바이너리와 버전이 다름 | 1 |
| `SHADOWED` | 옛 플러그인이 새것을 가림. 나중에 옛것을 다시 설치한 때도 같음 | 1 |
| `MISSING` | 기록에는 있는데 파일, 블록, 등록이 없거나 링크가 끊김. 다시 놓으려면 `install`, 빼려면 `--without` | 1 |
| `UNTRUSTED` | 승인하지 않아 돌지 않음 | 1 |
| `UNKNOWN` | 읽지 못함. 없다고 말하지 않음 | 1 |

- guard 에는 `OK` 를 쓰지 않아요. "놓였다"가 "막는다"로 읽혀요.
- **Claude Code 의 `ENFORCED`** 는 사용자 설정에서 아래가 모두 참일 때예요. 하나라도 확인하지 못하면 `ENFORCED` 로 답하지 않고 1 이에요.
  - 등록이 우리가 쓴 값 그대로예요. 사용자가 `--opaque-exec` 를 바꿨거나 `--default-branch` 가 있으면 `MODIFIED` 예요.
  - `disableAllHooks` 가 `true` 가 아니에요. `true` 이면 `DISABLED` 예요.
  - 같은 파일에 잘못된 hook `timeout` 이 없어요. 있으면 Claude Code 가 파일 전체를 적용하지 않아서 `DISABLED` 예요. 지금의 `git setup guard` 가 하는 검사를 그대로 써요.
  - `~/.local/bin/atelier` 가 돌아요.
- **Codex 의 `PARTIAL`** 은 `codex app-server` 의 `hooks/list` 로 판정해요. 로그인 없이 나왔어요 [직접]. 우리 항목이 목록에 있고, `enabled` 이고, 승인됐고, 오류가 없을 때만이에요. 끈 항목은 `DISABLED`, 승인하지 않은 항목은 `UNTRUSTED` 예요. 목록에 우리 항목이 없거나 읽지 못하면 `UNKNOWN` 이에요. 실험 기능이라 형식이 바뀔 수 있어요.
- Codex 의 줄에는 조회한 `CODEX_HOME` 과 폴더를 함께 적어요. 설정과 승인이 `CODEX_HOME` 마다 따로예요.
- **알려진 빈틈**은 상태 줄의 괄호, `plugins status --help`, README 세 곳에 적어요.

| 도구 | `status` 가 알 수 없는 것 |
|---|---|
| Claude Code | 저장소 설정, 관리 설정, 실행 인자가 hook 을 끈 것 |
| Codex | 실행할 때 `--profile` 이나 `-c` 로 끈 것, 다른 저장소의 `.codex/config.toml` 이 끈 것, MCP 도구와 `write_stdin` 으로 쓴 파일, 승인한 뒤 바이너리가 바뀐 것 |

- 기록에 "옮기는 중"이 있으면 `claude-code/skills` 는 `UNKNOWN` 이고, 괄호에 이어 할 명령을 적어요.
- `claude` 와 `codex` 를 부르는 데 시간 제한을 둬요. 넘으면 `UNKNOWN` 이에요.
- 최상위 `atelier status` 에는 도구마다 한 줄 요약과 할 일을 더해요. 종료 코드는 지금처럼 0 이에요.

### 사용자가 고친 파일

Orca 자동화에서 쓰는 [소유 규칙](../spec/concerns/orca-automation.md)을 그대로 써요. 도구마다 고른 항목과 쓴 것을 `~/.atelier/install.json` 의 새 최상위 key `agents` 에 남겨요. `schema` 는 올리지 않아요. 1.0.0 은 모르는 key 를 보존하고, `schema` 가 높으면 자동화의 등록과 제거를 멈춰요.

**"우리가 쓴 그대로"의 뜻**

| 대상 | 기록하는 것 | 견주는 방법 |
|---|---|---|
| 파일, `CLAUDE.md` 와 `AGENTS.md` 의 블록 | 내용의 digest | 블록은 시작과 끝 표시를 포함한 사이만 |
| `settings.json`, `hooks.json` 의 항목 | 우리가 쓴 값 그대로 (event, matcher, hook) | JSON 값으로 견줘요. key 순서와 서식, 파일의 다른 설정은 보지 않아요 |

기록과 다르거나 기록이 없으면 내용으로 한 번 더 판정해요. 우리 것으로 판정하면 기록해요.

| 대상 | 내용으로 판정하는 방법 |
|---|---|
| 규칙과 템플릿 | 지금 바이너리가 쓸 내용과 같거나 옛 릴리즈의 digest 표에 있음 |
| guard | 지금 `git setup guard` 가 쓰는 `is_untouched` 이고 `--default-branch` 가 없음. 옛 꼴과 옛 안내 문구를 이미 알아봐요. 기본 브랜치를 고정한 개인 설정의 guard 는 사용자가 고친 것으로 봐요 |
| agent team 환경 변수 | **내용으로 판정하지 않아요.** 값 `1` 은 누가 적었는지 알려 주지 않아요. 우리가 새로 적었다는 기록이 있을 때만 지워요. 설치할 때 이미 있던 값은 그대로 두고, 제거할 때 남겨 알려요 |

- 고치지 않은 옛 꼴의 guard 는 실패하면 편집을 통과시켜요. `git setup guard` 와 같은 코드로 새 꼴로 바꾸고, 계획에 보여 주고 백업해요.
- 사용자가 고친 guard 는 `MODIFIED` 로 두고 우리 것으로 기록하지 않아요.

- 고른 항목은 첫 파일을 쓰기 전에 기록하고, 쓴 것은 하나를 쓸 때마다 기록해요. 쓰고 나서 기록하기 전에 죽어도 다음 실행이 내용을 보고 이어받아요. "바꾸는 중"이라는 기록을 따로 만들지 않아요.
- `~/.atelier` 를 지운 사용자도 같은 방법으로 이어받아요. 기록에 그 도구가 아예 없을 때의 `uninstall` 도 내용으로 판정해요. 그래도 CLI 를 부르는 hook 이 남으면 1 이에요.
- **옛 플러그인이 user scope 에 있으면, 기록이 있어도 `update` 와 `uninstall` 은 규칙과 guard 를 건드리지 않아요.** 옛 플러그인이 쓰는 것이에요. `uninstall` 은 링크와 기록만 지우고 남긴 것을 알려요. 옮기거나 되돌리다 멈춘 때, 나중에 옛것을 다시 설치한 때가 여기에 들어요.
- digest 표에는 공개한 모든 버전의 규칙과 템플릿을 넣어요. 지금 원본이 표에 없으면 테스트가 실패해요.

| 지금 내용 | `update` | `uninstall` |
|---|---|---|
| 우리가 쓴 그대로 | 새것으로 바꿈 | 지움 |
| 사용자가 고침 | 두고 `MODIFIED` | 두고 무엇이 남았는지 보여 줌 |
| 사용자가 파일, 블록, 항목을 지움 | 다시 만들지 않고 `MISSING`. 정책 규칙 4개 가운데 일부만 없으면 `MODIFIED` | 할 일 없음 |
| 전부터 있던 다른 것 | 건드리지 않음 | 건드리지 않음 |
| 표시가 한쪽만 있거나, 둘 이상이거나, 순서가 뒤바뀜 | 쓰지 않고 1 | 같음 |
| CRLF 이거나 UTF-8 이 아닌 `CLAUDE.md`, `AGENTS.md` | 쓰지 않고 1 | 같음 |
| 깨진 JSON, 주석, BOM, 중복 key | 쓰지 않고 1. 이유와 줄을 보여 줌 | 같음 |
| 권한이 없어 읽지 못함 | `UNKNOWN`, 1 | 같음 |

**쓰는 방법**은 함께 쓰는 모든 파일(`CLAUDE.md`, `AGENTS.md`, `settings.json`, `hooks.json`)에 같아요.

- 지금 `settings.json` 에 쓰는 `replace_file` 을 써요. 읽은 뒤에 다른 프로그램이 바꿨으면 쓰지 않고, 도중에 죽어도 파일이 잘리지 않아요. 권한과 symlink 를 지켜요.
- 그 대신 hard link 는 끊겨요. 잘린 파일을 남기는 것보다 나아서 받아들여요.
- 명령마다 그 파일의 첫 쓰기 전에 실제 파일 옆에 백업을 만들어요. 권한은 원본과 같아요. 이미 있는 이름은 덮어쓰지 않아요. 백업이 실패하면 쓰지 않아요.
- 내용이 같으면 쓰지도 백업하지도 않아요.
- JSON 은 모르는 필드와 순서를 보존하고 2칸 들여쓰기로 다시 써요. 빈 줄 같은 서식은 바뀌어요. Claude Code 의 새 항목은 지금처럼 matcher 가 같은 첫 그룹에 넣어요. Codex 는 승인이 위치에 묶여서 배열 끝에 새 그룹으로 넣어요.
- `agent-teams` 도 이 방법으로 적어요. `session ensure-env` 의 코드는 쓰지 않아요.

나머지 경우예요.

- **스킬 폴더를 직접 고친 경우**: 링크 너머의 버전 폴더가 바뀌어요. 갱신할 때 digest 가 다르면 그 폴더의 스킬을 그대로 두고 다른 파일을 보여 줘요. 바이너리가 새것이면 이때 버전이 어긋나고, `status` 는 `MODIFIED` 와 놓인 버전을 함께 보여 줘요. 제거할 때는 링크만 지우고 폴더를 남겨 경로를 알려요.
- **Codex 의 `hooks.json` 에서 지울 때**: 승인이 배열 위치에 묶여서, 우리 항목 뒤에 있는 다른 hook 의 승인도 풀려요 [추측]. 소스의 승인 key 에 위치가 들어 있어요 [문서]. 뒤에 항목이 있으면 계획에 그 이름을 보여 주고, 지운 뒤 다시 승인하라고 할 일로 알려요.
- **우리 내용으로 되돌리기**: 그 파일이나 블록을 직접 지우고 `install` 을 다시 실행해요. 덮어쓰는 인자는 만들지 않아요.
- **동시 실행**: `plugins` 의 쓰기 명령은 시작부터 끝까지 잠금 하나를 잡아요. `ade plugin` 과 같은 방법이에요. 기록에 실패하면 다음 단계로 가지 않고 1 로 끝내요. 잠금은 명령의 진입점에서만 잡고, `plugins` 는 `git setup guard` 의 진입점이 아니라 그 아래 함수를 불러요. 같은 프로세스가 두 번 잡으면 5초 뒤에 실패해요.

### 기존 명령과 설치 기록

`git setup guard` 와 `drift sync` 는 `plugins` 가 다루는 자리를 함께 써요. 사용자가 직접 실행해도 기록이 낡지 않아야 해요.

| 경우 | 동작 |
|---|---|
| 기록이 없음 | 지금과 똑같아요. 1.0.0 의 계약이 그대로예요 |
| 기록을 읽지 못함 (깨짐, 높은 `schema`) | 지금과 똑같이 동작하고 경고만 해요 |
| 바꾸기 전 내용이 우리가 쓴 그대로 | 바꾼 뒤 기록도 새 내용으로 바꿔요 |
| 사용자가 고친 guard 를 `git setup guard` 가 바꿈 | 지금처럼 동작하고 기록은 두어요. `MODIFIED` 가 그대로 나와요 |
| `git setup guard` 가 guard 를 새로 등록함 | guard 를 고른 것으로 기록해요 |
| `drift sync` 가 아래 셋을 모두 만남 | 쓰지 않고 2 로 끝내요. 옛 플러그인이 새 규칙을 되돌리는 것을 막아요 |

`drift sync` 가 거절하는 조건이에요. 하나라도 거짓이면 1.0.0 과 똑같이 동작해요. 이 조건을 명령 계약에 그대로 적어요.

1. 기록에 `rules` 가 있어요.
2. 바꿀 파일의 실제 경로가 기록한 경로와 같아요. `--claude-md` 나 `--user-rules-dir` 로 다른 파일을 줬으면 거절하지 않아요.
3. `--plugin-root` 의 원본이 바이너리의 것과 달라요. 옛 root 인지는 버전이 아니라 내용으로 판정해요.

- 기록이 있으면 두 명령도 진입점에서 `plugins` 의 잠금을 잡아요.
- `drift check` 와 프로젝트 scope 의 `git setup guard` 는 기록을 읽거나 쓰지 않아요.

### 갱신과 되돌리기

1. `install.sh` 가 바이너리를 바꿔요.
2. 설치 기록에 도구가 있으면 새 바이너리의 `plugins update --yes` 를 불러요. 우리가 쓴 그대로인 것만 바꾸고 바꾼 목록을 보여 줘요.
   바이너리가 이미 최신이라 바꿀 것이 없을 때도 이 단계는 해요. 지난번에 실패한 갱신을 이어 하려는 거예요. "옮기는 중" 기록이 있으면 이어 할 명령을 보여 줘요.
3. 2 가 실패해도 `install.sh` 는 0 으로 끝나고, 할 일과 다시 실행할 명령을 보여 줘요. 바이너리 설치는 이미 성공했어요.

옛 버전을 지정하면 그 바이너리가 자기 산출물로 맞춰서, 되돌리기도 같은 길이에요. **`plugins` 명령이 없는 1.0.x 로 내릴 때는 먼저 `atelier plugins uninstall` 을 실행해야 해요.** 건너뛰면 Codex 의 guard 가 `--input` 을 모르는 바이너리를 불러 실패하고 [직접], 편집과 셸을 모두 막아요. 조용히 통과하지는 않아요. 새 `install.sh` 는 이 경우를 미리 알려요. 1.0.x 의 `install.sh` 를 받은 사용자는 이 안내를 보지 못하므로 README 에도 적어요. CLI 를 지울 때도 같은 이유로 `plugins uninstall` 이 먼저예요. README 의 제거 순서에 더하고, `~/.atelier` 를 폴더째 지우면 스킬도 사라진다고 고쳐요.

## 기존 플러그인을 지우는 순서

### 두 번 적용되지 않는 이유

같은 이름의 플러그인 둘을 여러 방법으로 놓아 봤어요 [직접].

| 상태 | 결과 |
|---|---|
| 마켓플레이스 플러그인 둘을 모두 켬 | 스킬은 두 버전이 섞이고, hook 은 설정 파일에서 먼저 적힌 쪽만 돌아요 |
| 옛것을 켜 둔 채 `~/.claude/skills/atelier` 를 놓음 | 옛것만 로드돼요. 새것은 "이름이 이미 쓰임"으로 목록에 나와요 |
| 위에서 옛것을 **끄기만** 함 | **둘 다 로드되지 않아요** |
| 위에서 옛것을 uninstall 함 | 새것만 로드돼요 |
| 위에서 옛것을 다시 설치함 | 옛것만 로드돼요. 마켓플레이스의 clone 이 있으면 인터넷이 끊긴 상태에서도 설치됐어요 |
| 옛것을 uninstall 했고 프로젝트 설정에 옛 id 가 남음 | 신뢰 기록이 없는 폴더의 비대화형 실행에서는 새것이 로드됐어요. 그런데 그 폴더에서 읽은 목록에는 꺼짐으로 나와요. 신뢰한 저장소의 대화형 세션은 [미확인]이라 묶음 3 에서 실측해요 |
| `atelier@skills-dir` 를 꺼 둔 설정에서 옛것을 uninstall 함 | **둘 다 로드되지 않아요** |
| 새 링크가 끊긴 상태에서 옛것을 uninstall 함 | **둘 다 로드되지 않아요** |

전환은 `claude plugin uninstall atelier@kys-claude-plugin` 명령 하나예요. 그 앞뒤 어디에서 멈춰도 둘이 함께 도는 상태가 없어요. 둘 다 돌지 않는 상태는 지우기 전에 아는 경우를 조건으로 걸러요. 전환한 뒤에 dotfiles 동기화가 옛 id 를 되살리는 경우처럼 남는 것은 `status` 가 알려요.

### 순서

`atelier plugins install --agent claude-code` 가 user scope 의 옛 설치를 찾으면 계획을 보여 주고 확인받은 뒤 진행해요. 없으면 6, 7 과 아래 조건 2, 8, 10, 11 을 건너뛰어요.

1. 버전 폴더를 임시 이름으로 만들고 digest 를 확인한 뒤 이름을 바꿔요.
2. 아래 조건 1~10 을 검사해요. 하나라도 거짓이면 할 일을 알리고 1 로 끝내요. 지금까지 만든 것은 로드되지 않아서 해가 없어요.
3. `settings.json` 을 백업해요. 6 에서 이 파일을 다시 쓰는 것은 Claude Code 라서 우리 쓰기 보호가 닿지 않아요.
4. 설치 기록에 "옮기는 중"과 옛 버전, 옛 옵션, 고른 항목을 적어요. 옛 옵션은 uninstall 할 때 지워져요 [직접]. 적지 못하면 1 로 끝내요.
5. `current` 와 `~/.claude/skills/atelier` 링크를 만들고 조건 11 을 확인해요. 거짓이면 링크와 4 의 기록을 지우고 1 로 끝내요.
6. 복구 명령을 화면에 먼저 보여 주고 옛것을 user scope 에서 uninstall 해요. 그 뒤에 죽어도 명령이 터미널에 남아요.
7. 결과는 종료 코드가 아니라 목록으로 판정해요.
   - 조건 12 가 참이면 계속해요.
   - 옛것이 아직 켜져 있으면 그대로 두고 1 로 끝내요.
   - 둘 다 켜져 있지 않으면 적어 둔 옵션으로 옛것을 다시 설치하고 1 로 끝내요.
8. `CLAUDE.md` 블록과 정책 규칙을 이어받아요. 옛 릴리즈의 내용 그대로인 것은 백업하고 새 내용으로 바꾸고, 백업의 경로를 기록해요. 나머지는 두고 `MODIFIED` 로 보여 줘요. 고치지 않은 guard 는 새 꼴로 바꾸고 기록해요. 고친 guard 는 두고 `MODIFIED` 로 보여 줘요.
9. 기록의 "옮기는 중"을 지우고, 열린 세션을 다시 시작하라고 알려요.

### 지워도 되는 조건

모두 명령으로 판정해요. `--dry-run` 은 임시 폴더에서 1~10 을 검사해 항목마다 결과를 보여 주고, 실제 설정은 바꾸지 않아요. 플러그인 목록은 프로젝트 설정이 없는 폴더에서 읽어요. 저장소 안에서 읽으면 그 저장소의 project, local 설치와 남은 옛 id 가 답을 바꿔요.

| # | 조건 | 판정 |
|---|---|---|
| 1 | 옛 설치의 상태를 읽음 | `claude plugin list --json` 이 0 이고 형식을 알아봄 |
| 2 | 옛것이 user scope 에 켜져 있음 | 위 출력의 `scope`, `enabled`. 꺼져 있으면 사용자의 뜻을 몰라서 멈추고 직접 지울 명령을 알려요 |
| 3 | 다른 마켓플레이스의 `atelier` 가 없음 | 위 출력의 `id` |
| 4 | 링크를 둘 자리가 비었거나 우리 링크임 | `~/.claude/skills/atelier` 가 가리키는 곳 |
| 5 | 놓은 폴더가 온전함 | 파일 목록과 digest 가 바이너리의 것과 같고, `plugin.json` 의 버전이 `atelier --version` 과 같음 |
| 6 | Claude Code 가 새것을 로드할 수 있음 | 빈 임시 설정 폴더에 같은 링크를 두고 `claude plugin list --json` 에 `atelier@skills-dir` 가 켜짐으로 나옴. 로그인 없이 됐어요 [직접] |
| 7 | 고정 경로의 바이너리가 돎 | `~/.local/bin/atelier --version` |
| 8 | 옛 플러그인의 경로를 부르는 hook 이 없음 | `settings.json` 의 hook 명령에 옛 플러그인의 폴더가 없음 |
| 9 | `settings.json` 을 안전하게 다시 쓸 수 있고, 새것을 꺼 두지 않았음 | 주석과 중복 key 가 없음. 중복 key 가 있으면 Claude Code 가 앞의 값을 조용히 지워요 [직접]. `enabledPlugins["atelier@skills-dir"]` 가 `false` 가 아님 |
| 10 | 옛것을 다시 설치할 수 있음 | `claude plugin marketplace list --json` 의 옛 마켓플레이스 폴더가 실제로 있음 |
| 11 | **지우기 직전**: 실제 설정이 새 링크를 봄 | 실제 설정의 목록에 `atelier@skills-dir` 가 "이름이 이미 쓰임"으로 나옴. 링크가 끊겼으면 아무것도 나오지 않아요 [직접] |
| 12 | **지운 뒤**: 새것만 켜져 있음 | 실제 설정의 목록에 옛 id 가 user scope 에 없고, `atelier@skills-dir` 가 켜져 있고 버전이 같음 |

관리 설정이 막는 경우는 6 에서 드러날 거예요 [추측]. 관리 설정은 시스템 경로에 있어서 임시 설정 폴더에서도 적용될 거예요. 드러나지 않으면 7단계가 되돌리지만 그 사이에 죽으면 둘 다 돌지 않아요. 그래서 묶음 3 에서 실측해요.

### 지우지 않는 것

- **옛 마켓플레이스**: 지우면 거기서 설치한 다른 플러그인까지 모두 지워져요 [직접]. atelier 가 아닌 플러그인이 5개 더 있어요.
- **옛 cache 폴더**: 도는 세션의 hook 이 쓰고 있어요. Claude Code 가 14일 뒤 정리해요. 다른 마켓플레이스 플러그인이 하나도 없으면 남을 수 있어요 [문서].
- **저장소의 project, local scope 설치**: 그 저장소의 설정 파일을 바꾸게 돼요. `status` 가 경로와 명령을 알려요. 그 저장소에서는 옛것이 돌고, 다른 저장소의 새것을 가리지 않아요 [직접].
- **`.bak-*` 파일**: 사용자의 이전 내용이에요.

### 중간에 실패했을 때

| 멈춘 곳 | 남는 상태 | 이어 하는 방법 |
|---|---|---|
| 1~5 | 옛것이 그대로 돎 | 같은 명령 |
| 6 이 실패 | 대개 옛것이 그대로 돎. 목록으로 확인해요 | 오류를 풀고 같은 명령 |
| 6 과 7 사이에서 죽음 | 새것만 돎. 조건 9~11 이 둘 다 돌지 않는 경우를 미리 걸러요 | 같은 명령. 기록의 "옮기는 중"을 보고 7 부터 이어 해요. `atelier status` 와 `install.sh` 도 이 기록을 보면 알려요 |
| 7 에서 다시 설치도 실패 | 스킬과 플러그인 hook 이 없음. guard 와 규칙은 플러그인 밖이라 남음 | 1 로 끝나고 복구 명령을 다시 보여 줘요 |
| 8 | 새것이 돌고 규칙은 옛 내용 | 같은 명령 |

### 제거와 되돌리기

**`plugins uninstall` 은 제거만 해요.** 새 사용자와 옮겨 온 사용자에게 뜻이 같고, 옛 마켓플레이스가 없어도 끝나요.

- 우리가 쓴 그대로인 것을 지워요. 옮겨 오면서 이어받은 규칙과 guard 도 여기에 들어요. 옛 플러그인이 user scope 에 있으면 링크와 기록만 지워요.
- 사용자가 고친 것은 지우지 않고, 남긴 파일과 항목을 보여 줘요.
- **CLI 를 부르는 hook 이 사용자 설정에 하나라도 남으면 1 이에요.** 남은 파일과 지울 항목을 할 일로 보여 줘요. 그대로 CLI 를 지우면 모든 편집과 Bash 가 막혀요. 남은 것이 없을 때만 CLI 를 지워도 된다고 알려요. 저장소에 등록한 guard 는 찾지 못하므로 README 의 제거 순서를 함께 알려요.
- 옮겨 온 설치였으면 끝에 되돌리는 명령을 한 줄로 보여 줘요. agent team 을 껐던 사용자에게는 `--config agent_teams=false` 를 붙여요.

```bash
claude plugin install atelier --marketplace kys0213/kys-claude-plugin
```

이 줄은 atelier 가 아니라 Claude Code 의 명령이에요. 설치 기록과 CLI 를 모두 지운 뒤에도 동작해야 하기 때문이에요. 플러그인만 되살리고 규칙과 guard 는 돌아오지 않는다고 함께 알려요. 마켓플레이스가 없으면 더하고, 있으면 그대로 써요. 두 경우와 `--config` 를 로컬 마켓플레이스로 확인했어요 [직접].

**`plugins uninstall --agent claude-code --restore-plugin`** 은 옛 플러그인으로 되돌려요.

1. 기록해 둔 옵션을 `--config` 로 넘겨 옛것을 설치하고, 목록에서 켜진 것을 확인해요. 실패하면 새것을 지우지 않고 이유를 알린 뒤 1 로 끝내요. 옛것을 설치하는 순간 옛것만 로드돼서 빈 구간이 없어요.
2. 우리가 쓴 그대로인 규칙과 `CLAUDE.md` 블록을 8단계의 백업에 있던 내용으로 되돌려요. 블록 밖의 글은 건드리지 않아요. 옛 설치에 없던 항목은 지워요. 백업이 없으면 그대로 두고 되돌리지 못한 것을 알려요.
3. 링크를 지우고 기록을 지워요. 기록이 없으므로 옛 `/atelier:update` 도 거절되지 않아요.

- guard 는 옛 설치에서도 쓰던 것이라 남기고, 남아 있어도 0 이에요. 옛 플러그인도 CLI 를 쓰니 CLI 를 지우지 말라고 알려요.
- 설치되는 버전은 그때 마켓플레이스에 있는 버전이에요. 기록한 버전과 다르면 둘을 함께 보여 줘요.
- 도중에 멈추면 같은 명령으로 이어 해요. 이미 설치된 것을 다시 설치해도 0 이에요 [직접]. 그 사이에 `install.sh` 를 실행해도 `plugins update` 가 규칙을 건드리지 않아요.
- "옮기는 중" 기록도 옮겨 온 설치로 봐요. 둘 다 돌지 않는 상태에서도 동작해요.
- **이미 제거했거나 옮겨 온 설치가 아니면** 아무것도 바꾸지 않고, 위의 한 줄을 보여 주고 1 로 끝내요. 되돌릴 옵션과 규칙의 기록이 없어서 추측하지 않아요.

**전환 전에 시작한 세션**은 옛 내용으로 끝까지 돌아요. 그 세션의 `/atelier:update` 는 `drift sync` 로 새 규칙을 옛 내용으로 되돌려요 [직접]. [기존 명령과 설치 기록](#기존-명령과-설치-기록)의 거절이 이것을 막아요. `/clear` 를 쓰면 옛 SessionStart hook 이 agent team 환경 변수를 다시 적을 수 있어요 [추측]. 그래서 9 에서 세션을 다시 시작하라고 알려요.

**이어받는 선택 항목**: `style`, `push-check`, `model-check` 는 옛 플러그인이 늘 켜던 것이라 켜요. `agent-teams` 는 옛 옵션의 값을 따라요. `rules` 와 `guard` 는 이미 있는 것만 이어받고 새로 만들지 않아요. `--yes` 를 줘도 이 항목이 기본값이고, `--with` 와 `--without` 으로 더하거나 빼요.

**옛 규칙의 소유 판정**: 옛 설치는 digest 를 남기지 않았어요. 옛 릴리즈의 정책 규칙과 템플릿의 digest 표를 바이너리에 넣고, 표에 있으면 우리 것으로 봐요. 지금 원본과만 견주면, 플러그인만 자동으로 갱신된 사용자의 규칙이 모두 `MODIFIED` 가 돼요.

### 플러그인만 주는 것

0.68.3 을 기준으로 셌어요. 18가지 가운데 8가지를 옮기고, 1가지를 줄이고, 9가지를 버려요.

| 플러그인이 주는 것 | 처리 | CLI 로 바꾼 뒤 |
|---|---|---|
| 스킬 6개 | 옮김 | 새 배치의 스킬. 이름이 같아요 |
| `/atelier:code-style` | 옮김 | 스킬 `code-style`. 부르는 이름이 같아요 |
| `/atelier:setup` | 줄임 | `atelier plugins install` 을 안내하는 짧은 스킬. 하던 일은 아래 표 |
| `/atelier:update` | 버림 | `install.sh` 가 CLI 와 산출물을 함께 갱신해요 |
| SessionStart: CLI 버전 비교 | 버림 | 플러그인과 CLI 가 따로 갱신되지 않아요 |
| SessionStart: agent team 환경 변수 | 버림 | 선택 항목 `agent-teams` 를 고르면 설치할 때 한 번 적어요 |
| Stop: push-check | 옮김 | 플러그인 hook 이 고정 경로의 CLI 를 직접 불러요 |
| 함수 hook: 모델 없는 하위 에이전트 차단, 상한 경고, 압축 안내 | 옮김 | 선택 항목 `model-check` |
| 답변 스타일 1개 | 옮김 | 선택 항목 `style` |
| 사용자 옵션 `agent_teams` | 버림 | 선택 항목으로 바뀌어요 |
| `CLAUDE.md` 템플릿, 정책 규칙 4개 | 옮김 | 바이너리의 원본. 선택 항목 `rules` |
| 코드 스타일 룰 46개 | 옮김 | 바이너리의 원본. `--plugin-root` 를 생략할 수 있어요 |
| spec 템플릿 4개 | 버림 | 스킬, 명령, 소스 어디에서도 부르지 않아요 |
| `ensure-binary`, `version-order` | 버림 | `install.sh` 가 해요 |
| `absolute-path`, `run-atelier` | 버림 | hook 이 고정 경로를 써요 |
| 보고서 script 2개 | 옮김 | `communicate` 스킬의 폴더 |
| 마켓플레이스 자동 갱신 | 버림 | `install.sh` 를 직접 실행해요 |
| 프로젝트 설정에 적어 팀원에게 권하는 것 | 버림 | 저마다 CLI 를 설치해요. README 에 적어요 |

`/atelier:setup` 이 하던 일이에요.

| 하던 일 | 처리 |
|---|---|
| guard 등록 | `plugins install` 이 지금의 `git setup guard` 를 불러요. 프로젝트 등록은 그 명령을 그대로 써요 |
| `CLAUDE.md` 블록과 정책 규칙의 첫 설치 | `plugins install` |
| `gh` 로그인 확인 | 버려요. 필요한 명령이 쓸 때 알려요 |
| `~/.git-workflow-env` 만들기 | 버려요. 있는 파일은 계속 읽고, GitHub Enterprise 사용자가 만드는 방법을 `git` 스킬에 적어요 |
| worktree 기준 브랜치 제안, `git-utils` alias, hook 끄기와 재설정 | 버려요. `setup` 스킬에 방법만 남겨요 |
| 흡수된 플러그인 6개의 옛 hook 이전 | 버려요. 옛 플러그인의 마지막 버전에서 마치라고 안내해요 |

옛 저장소의 atelier 항목은 기존 설계대로 지우지 않고 마지막 버전으로 고정해요. 그 버전은 세션을 시작할 때 새 설치 명령을 안내하고, 소스 빌드와 규칙 갱신을 하지 않아요. 되돌리기가 옵션을 넘길 수 있게 사용자 옵션 `agent_teams` 는 남겨요.

## 나눠 내는 순서

크기는 테스트를 포함한 변경 줄 수의 추정이에요.

| 묶음 | 내용 | 완료 기준 | 크기 | 가장 큰 위험 |
|---|---|---|---|---|
| 1 | 산출물을 바이너리에 넣음. 스킬을 도구 중립으로, 규칙을 둘로 나눔. `--plugin-root` 생략 | 기존 테스트 통과. 바이너리가 만든 폴더를 `claude plugin validate` 가 통과시킴. 공통 규칙이 24,000 byte 이하 | 중간 (~1,200) | 스킬 문장을 바꿔 Claude Code 에서 동작이 달라지는 것. 옛 본문과 나란히 견줘요 |
| 2 | Claude Code 의 네 명령, 선택 항목, 설치 기록. 옛 플러그인이 있으면 거절 | 옛것이 없는 임시 HOME 에서 설치, 갱신, 되돌리기, 제거. 소유 판정 표의 모든 줄. 단계마다 끊고 다시 실행. 아래 시험 | 큼 (~2,800) | 사용자의 `settings.json` 과 `CLAUDE.md` 를 망가뜨리는 것 |
| 3 | 옛 플러그인에서 옮기기, 옛 저장소의 마지막 버전, `install.sh` 연동, 안내 문서 | 0.68.1 과 마지막 버전에서 시작해 단계마다 로드된 플러그인과 hook 실행 수를 셈. 조건 12개를 하나씩 거짓으로 만듦. Orca 기본 계정에서 세션 하나 확인. 아래 시험과 실측 | 중간 (~1,600) | 옛것도 새것도 없는 상태. 조건 6 과 9~11 이 미리 거르고 7단계가 되돌려요 |
| 4 | Codex: 스킬, 규칙, guard, push-check | 승인 전, 승인 뒤, 승인이 풀린 뒤의 `status`. patch 가 다른 저장소의 보호 브랜치를 고치면 막음. 갱신 뒤에도 승인 유지. 꺼 둔 플러그인 유지. 아래 시험 | 큼 (~2,000) | 승인하지 않은 사용자가 보호받는다고 믿는 것 |
| 5 | Antigravity: 스킬, 규칙 | 설치, 갱신, 꺼 둠, 제거. 로그인한 컴퓨터에서 스킬의 이름과 규칙 로드 확인 | 작음 (~700) | 문서가 서로 다른 스킬 이름 |
| 6 | Grok Build: 스킬, 규칙, guard | 실제 앱에서 편집 입력의 필드, 차단, Claude 설정과 겹칠 때를 먼저 확인 | 중간 (~1,000) | 지금은 모두 문서예요. 확인 결과에 따라 배치가 바뀌어요 |

**완료 기준에 넣는 시험**

- **묶음 2**
  - symlink, 읽기 전용, 중복 key, 주석, BOM, CRLF, 깨진 표시.
  - 쓰는 동안 다른 프로그램이 저장함. 백업 실패. 두 명령을 동시에 실행.
  - 기록을 지운 뒤 갱신과 제거. `git setup guard`, `drift sync` 와 번갈아 실행.
  - 제거한 뒤 CLI 까지 지워도 남은 hook 이 없음. 고친 guard 를 남긴 제거는 1.
  - `--with` 로 더할 때 다른 항목이 그대로임. `--without` 으로 guard 만 뺌. 빈 값, 모르는 항목, 둘에 모두 적은 항목.
  - 직접 켠 agent team 이 제거 뒤에도 남음. 1.0.0 의 `git setup guard` 로 등록한 뒤 처음 설치.
  - 기록이 깨졌을 때와 다른 `--claude-md` 를 줬을 때의 `drift sync`.
  - `CLAUDE_CONFIG_DIR`.
- **묶음 3**
  - project, local scope 설치가 있는 폴더에서 실행. `atelier@skills-dir` 를 꺼 둔 설정. 마켓플레이스 없음.
  - 6단계의 종료 코드와 실제 상태가 다른 가짜 `claude`.
  - `--yes` 로 옮긴 뒤에도 이어받는 항목이 켜져 있음.
  - agent team 을 끈 사용자의 되돌리기. 되돌리기를 끊고 다시 실행. 제거한 뒤 안내한 한 줄로 되돌리기.
  - 4단계와 6단계 사이에서 죽인 뒤 `uninstall`. 둘 다 돌지 않는 상태에서 `--restore-plugin`. 되돌리기 도중에 `install.sh` 실행. 0.68.x 꼴의 guard 를 옮긴 뒤의 `status`.
  - **실측**: 옛 id 가 남은 신뢰한 저장소의 대화형 세션이 새것을 로드하는지. 관리 설정의 차단이 조건 6 에서 드러나는지. 관리 설정은 시스템 경로라 임시 HOME 으로 격리되지 않아서, 버릴 CI runner 에서 해요.
  - **공개 전 확인**: 묶음 1 에서 바꾼 스킬 문장을 실제 모델이 따르는지. 질문, 위임, 저장 전 승인, 보고서 script 의 경로를 봐요. 로그인이 필요해서 시작하기 전에 소유자에게 물어요.
- **묶음 4**
  - 시작하기 전에 `shared_rules()` 에 남은 Claude Code 전용 표현을 정리하고, 그것을 막는 시험이 보는 낱말을 넓힘. 지금 남은 것: communicate 출력 스타일, 자율주행 모드, `CLAUDE.md` 와 `.claude/rules/`, 메인이 정한다는 문장.
  - hook 을 끔, `[features] hooks = false`, 관리 hook 만 허용, 다른 `CODEX_HOME`. 경우마다 `status` 의 답.
  - 바이너리가 없거나 1 로 끝날 때 등록 문자열만으로 막음.

순서와 테스트의 기준이에요.

- **묶음 3 이 끝나면 기존 플러그인을 지울 수 있어요.** 묶음 2 까지는 새 사용자만 써요.
- **순서를 유지한 이유**: 버전 어긋남은 지금 Claude Code 사용자가 겪는 문제예요. Codex 는 차단까지 직접 확인했고, Antigravity 는 차단을, Grok Build 는 아무것도 확인하지 못했어요.
- Antigravity 의 guard 는 묶음에 넣지 않았어요. 로그인한 컴퓨터에서 `deny` 가 실제로 막는 것을 확인하면 그때 더해요. 새 출력 형식이 필요하고, 실패하면 통과하는 구조라 `PARTIAL` 이 한계예요.
- 테스트는 준비 단계까지 임시 HOME 을 써요. `CLAUDE_CONFIG_DIR`, `CODEX_HOME` 도 함께 지정해요. CI 는 가짜 `claude`, `codex`, `agy` 를 쓰고, 실제 CLI 로 하는 확인은 릴리즈 전에 한 번 해요. 가짜로는 목록 형식이 바뀐 것을 알 수 없어서 조건 1, 6, 11, 12 를 여기에 넣어요.

## 기존 설계에서 바꾼 것

| 기존 결정 | 바꾼 것 | 근거 |
|---|---|---|
| `current` 를 로컬 마켓플레이스로 등록 | `~/.claude/skills/atelier` 링크 | 마켓플레이스 둘은 스킬이 섞이고, 프로젝트 설정에 옛 id 가 켜진 저장소에서는 개인 설정에서 꺼도 옛것이 돌아요 [직접]. 새 방식은 Claude Code 가 하나만 로드해요 |
| "에이전트의 설정 폴더에 직접 씀"을 버림 | 스킬 폴더의 링크 하나는 허용 | 버린 이유는 약속된 형식이 아니라는 것이었어요. 이 자리는 공식 문서에 있어요 |
| 플러그인 id 가 `atelier@atelier` 로 바뀜 | `atelier@skills-dir` | 배치에서 정해지는 값이에요. 스킬 이름 `atelier:git` 은 같아요 |
| 옛 플러그인을 지우지 않고 꺼 둠 | uninstall | 꺼 두면 둘 다 로드되지 않아요 [직접] |
| 폴더 이름이 `<버전>` | `<버전>-<digest 8자>` | 선택 항목이 바뀌면 같은 버전의 내용이 달라요 |
| Codex 의 hook 만 담은 작은 플러그인을 검토 | `~/.codex/hooks.json` | 플러그인 안의 버전 값만 바뀌어도 승인이 풀려요 [직접] |
| Antigravity 의 스킬 이름에 `atelier-` 를 붙임 | 묶음 5 에서 실제 이름을 본 뒤 정함 | 접두사가 붙는지 공식 문서 둘이 서로 달라요 |
| Codex 와 Antigravity 를 한 단계로 | 두 묶음으로 나누고 Grok Build 를 더함 | 확인한 정도가 달라요 |
| 옛 `/atelier:update` 가 새 규칙을 되돌리는지 확인하지 못함 | 확인했고 막는 방법을 정함 | 실제로 되돌려요 [직접] |

그대로 쓰는 것은 네 명령의 이름, 산출물을 바이너리에 넣는 것, 강한 기본값을 선택 항목으로 두는 것, 옛 저장소의 항목을 마지막 버전으로 고정하는 것이에요.

## 버린 선택지

| 선택지 | 이유 |
|---|---|
| `~/.agents/skills/` 하나를 Codex, Antigravity, Grok Build 가 함께 읽게 함 | 가장 간단하지만 도구를 골라 적용할 수 없어요. `git`, `grill` 같은 이름이 접두사 없이 다른 스킬과 섞여요 |
| 도구가 가져오는 기능 (`agy plugin import claude`, Codex 의 `/import`) 에 맡김 | 변환과 갱신을 우리가 정할 수 없어요. 함께 쓰면 두 번 적용될 수 있어서 안내 문서에 적어요 |
| Codex 가 Claude 형식의 마켓플레이스를 읽는 것을 이용 | hook 까지 들어와 갱신할 때마다 다시 승인해야 해요 |
| 도구마다 스킬 본문을 따로 둠 | 같은 규칙을 네 곳에서 고쳐야 해요 |
| 설치된 도구를 찾아 모두에 적용 | 사용자가 고르지 않은 도구의 설정을 바꿔요 |
| 입력의 모양을 보고 도구를 알아냄 | 모르는 모양이 통과가 돼요. CLI 는 인자로 받은 만큼만 동작해요 |
| 저장소에 산출물을 커밋 | 저장소마다 버전이 어긋나는 문제가 다시 생겨요 |

## 설계 자문

되돌리기 어려운 두 관심사를 Fable 어드바이저 둘에게 물었어요. 확인한 사실만 주고 결론은 주지 않았어요.

| 관심사 | 권고 | 판단 | 이유 |
|---|---|---|---|
| 옛것 제거 | 스킬 폴더에 놓고 옛것을 uninstall | 채택 | 두 번 적용되는 구간이 없어요 |
| 옛것 제거 | 임시 설정 폴더에서 로드를 먼저 확인 | 채택 | 실제 설정에서는 옛것이 가려서 켜진 상태를 미리 볼 수 없어요 |
| 옛것 제거 | 꺼 둔 옛것은 옮기지 않고 알림 | 채택 | 사용자가 끈 이유를 몰라요 |
| 옛것 제거 | 옛 릴리즈의 digest 표 | 채택 | 고치지 않은 규칙을 고친 것으로 보지 않아요 |
| 옛것 제거 | 옛 `--plugin-root` 의 `drift sync` 를 거절 | 채택 | 새 규칙이 조용히 되돌아가요 |
| 옛것 제거 | 옮길 때 규칙은 기록만 하고 다음 `update` 에서 바꿈 | 기각 | 옮긴 직후에 스킬과 규칙의 버전이 달라요. 계획에 미리 보여 주고 백업해요 |
| 옛것 제거 | 옮겨 온 사용자도 agent team 을 꺼 둔 값으로 시작 | 기각 | 켜 둔 설정을 이어받기로 이미 정했어요. 옛 옵션을 기록에 적어 이어받아요 |
| 계약과 보안 | Codex 의 hook 문자열을 고정하고 `--input` 을 처음부터 넣음 | 채택 | 나중에 바꾸면 모두 다시 승인해야 해요 |
| 계약과 보안 | 승인을 대신 기록하지 않고 할 일로 1 | 채택 | 승인은 사용자의 결정이에요 |
| 계약과 보안 | guard 에 `OK` 를 쓰지 않음 | 채택 | 놓인 것과 막는 것은 달라요 |
| 계약과 보안 | `install` 의 `--agent` 는 필수, `update` 는 전부 | 채택 | 같은 버전을 명령 하나로 지켜요 |
| 계약과 보안 | `install.sh` 는 산출물을 갱신하지 않고 안내만 | 기각 | 버전이 다시 어긋나요. 사용자가 이미 고른 도구에서 우리가 쓴 그대로인 것만 바꾸고 목록을 보여 줘서 걱정한 위험을 줄여요 |
| 계약과 보안 | Grok Build 에도 사본을 놓고 겹침을 받아들임 | 부분 채택 | guard 는 두 번 돌아도 답이 같아요. 스킬과 `stop` hook 은 실제 앱에서 본 뒤 정해요 |

## 설계 점검

첫 설계를 따로 점검받아 꼭 고칠 것 13가지를 모두 반영했어요. 방향을 바꿔 더 단순하게 한 것은 셋이에요.

| 권고 | 바꾼 것 | 이유 |
|---|---|---|
| 쓰기 전에 "바꾸는 중"을 기록 | 쓸 내용과 견줘 이어받음 | 옛 규칙 때문에 digest 표가 이미 있어요. 상태 하나를 더하지 않아도 같은 경우를 다뤄요 |
| JSON 항목을 정렬해 digest 를 내고 계산 방식의 버전을 붙임 | 쓴 값을 그대로 기록 | 항목이 작고, 계산 방식이 없으면 버전도 필요 없어요 |
| symlink 의 대상이 기록과 다르면 쓰지 않음 | 대상을 기록하지 않고 내용으로 판정 | 대상이 바뀌어도 내용이 우리 것일 때만 써요. 쓰는 도중에 바뀐 것은 `replace_file` 이 거절해요 |

선택 사항에서 받지 않은 것이에요.

| 권고 | 이유 |
|---|---|
| root 로 실행하면 거절 | 지금의 `git setup guard` 와 같은 성질이에요. 겪은 사용자가 없어요 |
| PATH 의 `atelier` 와 고정 경로가 다르면 `status` 가 알림 | 설치할 때 `install.sh` 가 PATH 를 확인해요. 상태를 더하지 않아요 |

## 확인하지 못한 것

| 것 | 영향 | 확인할 때 |
|---|---|---|
| Orca 가 띄운 세션에서 실제로 보이는지. 특히 추가한 Codex 계정의 hook 과 승인 | 그 계정에서 guard 가 돌지 않을 수 있어요 | 묶음 3, 4 |
| Orca 가 `hooks.json` 의 어디에 자기 항목을 더하는지 | 우리 앞에 끼우면 guard 의 승인이 풀려요. `status` 가 `UNTRUSTED` 로 보여 줘요 | 묶음 4 |
| Codex 화면에서 사람이 승인하는 흐름. 승인 상태는 설정 파일에 적어 시험했어요 | 안내 문구가 화면과 다를 수 있어요 | 묶음 4 |
| Codex 의 다음 버전에서도 `onFailure` 가 유지되는지. 공개 문서에 없어요 | 빠지면 실패가 통과돼요 | Codex 를 올릴 때마다 |
| Antigravity 의 실제 차단, 스킬 이름, 앱에서의 로드 | guard 를 지원하지 못해요 | 묶음 5 |
| Grok Build 의 모든 동작 | 배치가 바뀔 수 있어요 | 묶음 6 |
| 스킬 폴더 플러그인을 지원하는 Claude Code 의 최소 버전 | 낮은 버전은 조건 6 에서 멈춰요 | 묶음 2 |
| 옛 id 가 남은 신뢰한 저장소의 대화형 세션 | 그 저장소에서 새것이 로드되지 않을 수 있어요. 로드되지 않으면 `status` 가 남은 옛 id 를 알려요 | 묶음 3 |
| 도는 Codex 세션이 `hooks.json` 의 변경을 언제 읽는지 | 제거한 guard 가 그 세션에서 계속 돌 수 있어요 | 묶음 4 |
| 관리 설정이 막는 컴퓨터에서 조건 6 이 걸러 내는지 | 걸러 내지 못하면 7단계가 되돌려요 | 묶음 3 |
| Linux | 경로와 링크의 차이 | 묶음 2 |
| 실제 모델이 바뀐 스킬 문장을 따르는지 | 도구 이름을 뺀 문장이 덜 지켜질 수 있어요 | 묶음 3 의 공개 전 확인 |

## 상태

설계를 점검 결과로 고쳤어요. 묶음 1 은 구현했고, 고친 설계가 다시 점검을 통과해 묶음 2 를 시작해요.

## 정한 것

| # | 정한 것 | 고르지 않은 것 |
|---|---|---|
| 1 | 새 사용자에게는 스킬만 켜고 나머지 6개는 설치할 때 물어요. 옮겨 오는 사용자는 쓰던 설정을 이어받아요 | 지금 플러그인처럼 말투, push-check, agent team, 모델 확인을 켜고 규칙과 guard 만 묻는 것. 다른 사람의 도구에 말투와 차단을 기본으로 넣게 돼요 |
| 2 | 묶음 1~3 을 1.1 에 계획한 PR, 멈춘 일, 답 없는 요청 점검보다 먼저 해요 | 점검을 먼저 하는 것. 버전 어긋남은 지금 쓰는 사람이 겪고 있어요 |
| 3 | 로그인과 새 앱 설치가 필요한 확인은 묶음 5 를 시작하기 전에 소유자에게 물어요. 그때까지 로그인하거나 설치하지 않아요 | 지금 정하는 것. 묶음 1~4 의 구현에는 필요하지 않아요. 묶음 3 의 공개 전 확인은 따로 물어요 |
| 4 | 사용자에게 보이는 이름은 Grok Build 이고, 처음 나올 때 옛 이름이 Cursor 라고 적어요 | 옛 이름을 계속 쓰는 것 |
| 5 | `plugins uninstall` 은 제거만 하고, 옛 플러그인으로 되돌리는 것은 `--restore-plugin` 이에요. 옮기는 도중에 실패했을 때 옛것으로 돌아가는 것은 그대로예요 | 제거가 늘 옛것을 다시 설치하는 것. 옛 마켓플레이스를 지운 사용자가 제거를 끝낼 수 없어요 |

## 용어 사전

- **guard**: 보호 브랜치에서 편집과 커밋을 막는 atelier 의 hook 이에요.
- **hook**: 도구가 정해진 순간에 부르는 명령이에요. 편집 직전의 hook 이 guard 의 자리예요.
- **마켓플레이스**: 플러그인의 목록과 출처예요. 로컬 폴더도 등록할 수 있어요.
- **`codex exec`**: 화면 없이 Codex 를 한 번 실행하는 명령이에요. hook 승인을 물을 화면이 없어요.
- **push-check**: 열린 PR 에 push 하지 않은 커밋이 있으면 응답을 끝내지 않게 하는 atelier 의 hook 이에요.
- **답변 스타일**: Claude Code 의 output style 이에요. 모든 답의 말투와 형식을 정해요.
- **함수 hook**: Claude Code 안에서 도는 JavaScript hook 이에요. 다른 도구에는 없어요.
- **관리 설정**: 조직이 컴퓨터에 배포해 사용자가 바꿀 수 없는 설정이에요. 새 배치를 막을 수 있어요.
- **include**: 파일 안에서 다른 파일을 불러오는 문법이에요. 없으면 규칙 본문을 직접 넣어야 해요.
- **`apply_patch`**: Codex 가 파일을 고치는 도구예요. 한 번에 여러 파일을 고칠 수 있어요.
- **symlink**: 다른 경로를 가리키는 파일이에요. 대상을 바꾸는 것만으로 버전이 바뀌어요.
- **digest**: 내용에서 계산한 SHA-256 값이에요. 우리가 쓴 그대로인지 판정해요.
- **hard link**: 한 파일에 이름을 여럿 붙인 것이에요. 파일을 새것으로 바꾸면 다른 이름은 옛 내용에 남아요.
- **BOM**: 텍스트 파일 맨 앞의 보이지 않는 표시예요. atelier 는 이 표시가 있는 JSON 을 거절해요.
- **matcher**: hook 이 어떤 도구에 반응할지 정하는 값이에요. 여기에 없는 도구로 쓴 파일은 guard 가 보지 못해요.
- **scope**: 플러그인을 설치하는 범위예요. user 는 이 컴퓨터의 나, project 와 local 은 저장소 하나예요.
- **MCP**: Model Context Protocol. 외부 도구를 에이전트에 연결하는 규약이에요. 이 도구로 쓴 파일은 Codex 의 guard 를 지나쳐요.
- **agent team**: Claude Code 에서 에이전트 여럿이 메시지를 주고받는 실험 기능이에요.
