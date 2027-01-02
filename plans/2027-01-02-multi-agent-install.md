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
- 지금 `--plugin-root` 가 필요한 `drift` 와 `code-style` 은 생략하면 바이너리에 든 원본을 써요. 값을 주면 지금과 같아요.
- **스킬 본문은 하나예요.** `AskUserQuestion` 같은 도구 이름을 "사용자에게 묻는다"처럼 동작으로 바꿔 써요. 도구마다 본문을 만들지 않아요.
- **상시 규칙은 둘로 나눠요.** 모든 도구가 쓰는 부분과 Claude Code 에만 맞는 부분이에요. 지금 템플릿은 26,283 byte 라서 Antigravity 에서 잘려요. 가장 큰 작업 흐름 절(7,774 byte)의 `orchestrator` 부분이 Claude 전용이에요. 공통 부분이 24,000 byte 를 넘으면 테스트가 실패해요.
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
"$HOME"/.local/bin/atelier git guard write --input codex --project-dir .
"$HOME"/.local/bin/atelier git guard commit --input codex --project-dir .
"$HOME"/.local/bin/atelier session push-check --project-dir .
```

- `--input codex` 는 새 인자예요. guard 가 `apply_patch` 의 본문에서 모든 경로를 읽고, 기대한 필드가 없으면 막아요. 나중에 더하면 모든 사용자가 다시 승인해야 해서 첫 버전부터 넣어요. 인자가 없는 지금의 호출은 바뀌지 않아요.
- matcher 는 차례로 `apply_patch`, `Bash` 이고 `timeout` 은 30초예요. 이 값도 승인에 묶여서 함께 고정해요. 셸로 파일을 고치는 명령은 지금처럼 `commit` 쪽이 봐요.
- guard 둘에는 `onFailure: "block"` 을 함께 적어요. push-check 에는 적지 않아요. 확인이 실패했다고 대화를 계속하게 만들지 않으려는 거예요.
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
| `atelier plugins uninstall --agent <도구>…` | 우리가 쓴 그대로인 것만 지워요 |
| `atelier plugins status [--agent <도구>]` | 놓인 것, 버전, 사용자가 고친 것, 할 일을 보여 줘요. 아무것도 바꾸지 않아요 |

- `--agent` 는 정해진 값만 받아요: `claude-code`, `codex`, `antigravity`. `grok-build` 는 실측한 뒤에 더해요. 값도 지금의 제품 이름을 따르고, 놓는 폴더는 그대로 `.cursor` 예요. `orca` 는 값이 아니에요. `install` 과 `uninstall` 은 생략하면 2 예요. 설치된 도구를 찾아 알아서 놓지 않아요.
- `install --with <항목>,…` 으로 선택 항목을 골라요: `style`, `rules`, `guard`, `push-check`, `agent-teams`, `model-check`. 터미널에서 생략하면 하나씩 물어요. 터미널이 아니면 기본값을 쓰고 계획에 적어요.
- `--yes` 와 `--dry-run` 은 `ade plugin` 과 같아요. 터미널이 아닌 곳에서 `--yes` 가 없으면 계획만 보여 줘요.

**종료 코드**

| 코드 | 뜻 |
|---|---|
| 0 | 끝났고 할 일이 없어요. "지원 안 함"과 사용자가 고쳐 둔 것만 있어도 0 이에요 |
| 1 | 거절했거나, 실패했거나, 확인하지 못했거나, 사용자가 할 일이 남았어요. Codex 에 hook 을 처음 놓으면 승인이 남아 1 이에요 |
| 2 | 인자가 틀렸어요 |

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
| `ENFORCED` | guard 만. 실측한 도구이고, 등록, 바이너리, 승인을 모두 확인함 | 0 |
| `PARTIAL` | guard 만. 위와 같지만 알려진 빈틈이 있음. Codex 가 여기예요 | 0 |
| `MODIFIED`, `DISABLED` | 사용자가 고치거나 껐음. 건드리지 않음 | 0 |
| `UNSUPPORTED`, `NOT_INSTALLED` | 지원하지 않음, 고르지 않음 | 0 |
| `OUTDATED` | 바이너리와 버전이 다름 | 1 |
| `SHADOWED` | 옛 플러그인이 새것을 가림. 나중에 옛것을 다시 설치한 때도 같음 | 1 |
| `UNTRUSTED` | 승인하지 않아 돌지 않음 | 1 |
| `UNKNOWN` | 읽지 못함. 없다고 말하지 않음 | 1 |

- guard 에는 `OK` 를 쓰지 않아요. "놓였다"가 "막는다"로 읽혀요.
- Codex 의 승인 상태는 `codex app-server` 의 `hooks/list` 로 읽어요. 로그인 없이 나왔어요 [직접]. 실험 기능이라 읽지 못하면 `UNKNOWN` 이에요.
- 최상위 `atelier status` 에는 도구마다 한 줄 요약과 할 일을 더해요. 종료 코드는 지금처럼 0 이에요.

### 사용자가 고친 파일

Orca 자동화에서 쓰는 [소유 규칙](../spec/concerns/orca-automation.md)을 그대로 써요. 쓴 것마다 digest 를 `~/.atelier/install.json` 의 새 최상위 key `agents` 에 남겨요. `schema` 는 올리지 않아요. 1.0.0 은 모르는 key 를 보존하고, `schema` 가 높으면 자동화의 등록과 제거를 멈춰요.

| 지금 내용 | `update` | `uninstall` |
|---|---|---|
| 우리가 쓴 그대로 | 새것으로 바꿈 | 지움 |
| 사용자가 고침, 판정할 수 없음 | 두고 `MODIFIED` | 두고 알림 |
| 사용자가 지움 | 다시 만들지 않음 | 할 일 없음 |
| 전부터 있던 다른 것 | 건드리지 않음 | 건드리지 않음 |

- **함께 쓰는 파일** (`CLAUDE.md`, `AGENTS.md`): 시작과 끝 표시 사이만 다뤄요.
- **JSON** (`settings.json`, `hooks.json`): 우리 항목만 다루고 모르는 필드와 순서를 보존해요. 새 항목은 배열 끝에 더해요. 내용이 같으면 파일을 쓰지 않아요. 읽은 뒤에 다른 프로그램이 바꿨으면 쓰지 않아요.
- **스킬 폴더를 직접 고친 경우**: 링크 너머의 버전 폴더가 바뀌어요. 갱신할 때 digest 가 다르면 그 폴더의 스킬을 그대로 두고 다른 파일을 보여 줘요. 바이너리가 새것이면 이때 버전이 어긋나고, `status` 는 `MODIFIED` 와 놓인 버전을 함께 보여 줘요.
- **Codex 의 `hooks.json` 에서 지울 때**: 승인이 배열 위치에 묶여서, 우리 항목 뒤에 있는 다른 hook 의 승인도 풀려요 [추측]. 뒤에 항목이 있으면 계획에 그 이름을 보여 주고, 지운 뒤 다시 승인하라고 할 일로 알려요.
- **우리 내용으로 되돌리기**: 그 파일이나 블록을 직접 지우고 `install` 을 다시 실행해요. 덮어쓰는 인자는 만들지 않아요.

### 갱신과 되돌리기

1. `install.sh` 가 바이너리를 바꿔요.
2. 설치 기록에 도구가 있으면 새 바이너리의 `plugins update --yes` 를 불러요. 우리가 쓴 그대로인 것만 바꾸고 바꾼 목록을 보여 줘요.
3. 2 가 실패해도 `install.sh` 는 0 으로 끝나고, 할 일과 다시 실행할 명령을 보여 줘요. 바이너리 설치는 이미 성공했어요.

옛 버전을 지정하면 그 바이너리가 자기 산출물로 맞춰서, 되돌리기도 같은 길이에요. **`plugins` 명령이 없는 1.0.x 로 내릴 때는 먼저 `atelier plugins uninstall` 을 실행해야 해요.** 건너뛰면 Codex 의 guard 가 `--input` 을 모르는 바이너리를 불러 1 로 끝나고 [직접], `onFailure` 때문에 편집과 셸을 모두 막아요. 조용히 통과하지는 않아요. `install.sh` 가 이 경우를 미리 알려요. CLI 를 지울 때도 같은 이유로 `plugins uninstall` 이 먼저예요. README 의 제거 순서에 더해요.

## 기존 플러그인을 지우는 순서

### 두 번 적용되지 않는 이유

같은 이름의 플러그인 둘을 여러 방법으로 놓아 봤어요 [직접].

| 상태 | 결과 |
|---|---|
| 마켓플레이스 플러그인 둘을 모두 켬 | 스킬은 두 버전이 섞이고, hook 은 설정 파일에서 먼저 적힌 쪽만 돌아요 |
| 옛것을 켜 둔 채 `~/.claude/skills/atelier` 를 놓음 | 옛것만 로드돼요. 새것은 "이름이 이미 쓰임"으로 목록에 나와요 |
| 위에서 옛것을 **끄기만** 함 | **둘 다 로드되지 않아요** |
| 위에서 옛것을 uninstall 함 | 새것만 로드돼요 |
| 위에서 옛것을 다시 설치함 | 옛것만 로드돼요. 인터넷이 끊긴 상태에서도 설치됐어요 |
| 옛것을 uninstall 했고 프로젝트 설정에 옛 id 가 남음 | 새것이 로드돼요 |

전환은 `claude plugin uninstall atelier@kys-claude-plugin` 명령 하나예요. 그 앞뒤 어디에서 멈춰도 둘이 함께 도는 상태가 없어요.

### 순서

`atelier plugins install --agent claude-code` 가 user scope 의 옛 설치를 찾으면 계획을 보여 주고 확인받은 뒤 진행해요. 없으면 4~6 과 아래 조건 2, 8 을 건너뛰어요.

1. 버전 폴더를 임시 이름으로 만들고 digest 를 확인한 뒤 이름을 바꿔요.
2. 아래 조건 1~8 을 검사해요. 하나라도 거짓이면 할 일을 알리고 1 로 끝내요. 지금까지 만든 것은 로드되지 않아서 해가 없어요.
3. `current` 와 `~/.claude/skills/atelier` 링크를 만들어요.
4. 설치 기록에 "옮기는 중"과 옛 버전, 옛 옵션을 적어요. 옛 옵션은 uninstall 할 때 지워져요 [문서].
5. 옛것을 user scope 에서 uninstall 해요.
6. 조건 9 를 확인해요. 거짓이면 옛것을 다시 설치하고 1 로 끝내요.
7. `CLAUDE.md` 블록과 정책 규칙을 이어받아요. 옛 릴리즈의 내용 그대로인 것은 백업하고 새 내용으로 바꿔요. 나머지는 두고 `MODIFIED` 로 보여 줘요. guard 는 등록을 그대로 두고 기록만 해요.
8. 기록의 "옮기는 중"을 지우고, 열린 세션을 다시 시작하라고 알려요.

### 지워도 되는 조건

모두 명령으로 판정해요. `--dry-run` 은 임시 폴더에서 1~8 을 검사해 항목마다 결과를 보여 주고, 실제 설정은 바꾸지 않아요.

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
| 9 | **지운 뒤**: 새것만 켜져 있음 | 실제 설정의 `claude plugin list --json` 에서 옛 id 가 user scope 에 없고, `atelier@skills-dir` 가 켜져 있고 버전이 같음 |

관리 설정이 막는 경우는 6 에서 드러날 거예요 [추측]. 관리 설정은 시스템 경로에 있어서 임시 설정 폴더에서도 적용될 거예요.

### 지우지 않는 것

- **옛 마켓플레이스**: 지우면 거기서 설치한 다른 플러그인까지 모두 지워져요 [직접]. atelier 가 아닌 플러그인이 5개 더 있어요.
- **옛 cache 폴더**: 도는 세션의 hook 이 쓰고 있어요. Claude Code 가 14일 뒤 정리해요 [문서].
- **다른 저장소의 project scope 설치**: 그 저장소의 설정 파일을 바꾸게 돼요. `status` 가 경로와 명령을 알려요. 그 저장소에서는 옛것이 돌고, 다른 저장소의 새것을 가리지 않아요 [직접].
- **`.bak-*` 파일**: 사용자의 이전 내용이에요.

### 중간에 실패했을 때

| 멈춘 곳 | 남는 상태 | 이어 하는 방법 |
|---|---|---|
| 1~4 | 옛것이 그대로 돎 | 같은 명령 |
| 5 가 실패 | 옛것이 그대로 돎 | 오류를 풀고 같은 명령 |
| 5 와 6 사이에서 죽음 | 새것만 돎 | 같은 명령. 기록의 "옮기는 중"을 보고 6 부터 이어 해요 |
| 6 이 거짓이고 다시 설치도 실패 | 스킬과 플러그인 hook 이 없음. guard 와 규칙은 플러그인 밖이라 남음 | 1 로 끝나고 복구 명령을 보여 줘요 |
| 7 | 새것이 돌고 규칙은 옛 내용 | 같은 명령 |

**되돌리기**: `atelier plugins uninstall --agent claude-code` 가 옮겨 온 설치이면 옛것을 먼저 다시 설치하고, 목록에서 확인한 뒤 링크를 지워요. 다시 설치하는 순간 옛것만 로드돼서 빈 구간이 없어요. 규칙과 guard 는 옛 설치에도 있던 것이라 남겨요. 옛 내용이 필요하면 7 에서 만든 백업이나 옛 플러그인의 `/atelier:update` 로 되돌려요.

**전환 전에 시작한 세션**은 옛 내용으로 끝까지 돌아요. 그 세션의 `/atelier:update` 는 `drift sync` 로 새 규칙을 옛 내용으로 되돌려요 [직접]. 설치 기록이 그 규칙을 관리하면, 옛 `--plugin-root` 를 받은 `drift sync` 는 쓰지 않고 2 로 끝내요.

**이어받는 선택 항목**: `style`, `push-check`, `model-check` 는 옛 플러그인이 늘 켜던 것이라 켜요. `agent-teams` 는 옛 옵션의 값을 따라요. `rules` 와 `guard` 는 이미 있는 것만 이어받고 새로 만들지 않아요.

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

옛 저장소의 atelier 항목은 기존 설계대로 지우지 않고 마지막 버전으로 고정해요. 그 버전은 세션을 시작할 때 새 설치 명령을 안내하고, 소스 빌드와 규칙 갱신을 하지 않아요.

## 나눠 내는 순서

크기는 테스트를 포함한 변경 줄 수의 추정이에요.

| 묶음 | 내용 | 완료 기준 | 크기 | 가장 큰 위험 |
|---|---|---|---|---|
| 1 | 산출물을 바이너리에 넣음. 스킬을 도구 중립으로, 규칙을 둘로 나눔. `--plugin-root` 생략 | 기존 테스트 통과. 바이너리가 만든 폴더를 `claude plugin validate` 가 통과시킴. 공통 규칙이 24,000 byte 이하 | 중간 (~1,200) | 스킬 문장을 바꿔 Claude Code 에서 동작이 달라지는 것. 옛 본문과 나란히 견줘요 |
| 2 | Claude Code 의 네 명령, 선택 항목, 설치 기록. 옛 플러그인이 있으면 거절 | 옛것이 없는 임시 HOME 에서 설치, 갱신, 되돌리기, 제거. 고친 파일 네 상태. 단계마다 끊고 다시 실행 | 큼 (~2,500) | 사용자의 `settings.json` 과 `CLAUDE.md` 를 망가뜨리는 것 |
| 3 | 옛 플러그인에서 옮기기, 옛 저장소의 마지막 버전, `install.sh` 연동, 안내 문서 | 0.68.1 과 마지막 버전에서 시작해 단계마다 로드된 플러그인과 hook 실행 수를 셈. 조건 9개를 하나씩 거짓으로 만듦. Orca 기본 계정에서 세션 하나 확인 | 중간 (~1,300) | 옛것도 새것도 없는 상태. 조건 6 과 9 가 막아요 |
| 4 | Codex: 스킬, 규칙, guard, push-check | 승인 전, 승인 뒤, 승인이 풀린 뒤의 `status`. patch 가 다른 저장소의 보호 브랜치를 고치면 막음. 갱신 뒤에도 승인 유지. 꺼 둔 플러그인 유지 | 큼 (~2,000) | 승인하지 않은 사용자가 보호받는다고 믿는 것 |
| 5 | Antigravity: 스킬, 규칙 | 설치, 갱신, 꺼 둠, 제거. 로그인한 컴퓨터에서 스킬의 이름과 규칙 로드 확인 | 작음 (~700) | 문서가 서로 다른 스킬 이름 |
| 6 | Grok Build: 스킬, 규칙, guard | 실제 앱에서 편집 입력의 필드, 차단, Claude 설정과 겹칠 때를 먼저 확인 | 중간 (~1,000) | 지금은 모두 문서예요. 확인 결과에 따라 배치가 바뀌어요 |

- **묶음 3 이 끝나면 기존 플러그인을 지울 수 있어요.** 묶음 2 까지는 새 사용자만 써요.
- **순서를 유지한 이유**: 버전 어긋남은 지금 Claude Code 사용자가 겪는 문제예요. Codex 는 차단까지 직접 확인했고, Antigravity 는 차단을, Grok Build 는 아무것도 확인하지 못했어요.
- Antigravity 의 guard 는 묶음에 넣지 않았어요. 로그인한 컴퓨터에서 `deny` 가 실제로 막는 것을 확인하면 그때 더해요. 새 출력 형식이 필요하고, 실패하면 통과하는 구조라 `PARTIAL` 이 한계예요.
- 테스트는 준비 단계까지 임시 HOME 을 써요. `CLAUDE_CONFIG_DIR`, `CODEX_HOME` 도 함께 지정해요. CI 는 가짜 `claude`, `codex`, `agy` 를 쓰고, 실제 CLI 로 하는 확인은 릴리즈 전에 한 번 해요.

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
| 옛것 제거 | 임시 설정 폴더에서 로드를 먼저 확인 | 채택 | 실제 설정에서는 옛것이 가려서 미리 볼 수 없어요 |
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
| 관리 설정이 막는 컴퓨터에서 조건 6 이 걸러 내는지 | 걸러 내지 못하면 조건 9 가 되돌려요 | 묶음 3 |
| Linux | 경로와 링크의 차이 | 묶음 2 |
| 실제 모델이 바뀐 스킬 문장을 따르는지 | 도구 이름을 뺀 문장이 덜 지켜질 수 있어요 | 묶음 1 |

## 상태

설계를 마쳤고 묶음 1 을 시작해요.

## 정한 것

| # | 정한 것 | 고르지 않은 것 |
|---|---|---|
| 1 | 새 사용자에게는 스킬만 켜고 나머지 6개는 설치할 때 물어요. 옮겨 오는 사용자는 쓰던 설정을 이어받아요 | 지금 플러그인처럼 말투, push-check, agent team, 모델 확인을 켜고 규칙과 guard 만 묻는 것. 다른 사람의 도구에 말투와 차단을 기본으로 넣게 돼요 |
| 2 | 묶음 1~3 을 1.1 에 계획한 PR, 멈춘 일, 답 없는 요청 점검보다 먼저 해요 | 점검을 먼저 하는 것. 버전 어긋남은 지금 쓰는 사람이 겪고 있어요 |
| 3 | 로그인과 새 앱 설치가 필요한 확인은 묶음 5 를 시작하기 전에 소유자에게 물어요. 그때까지 로그인하거나 설치하지 않아요 | 지금 정하는 것. 묶음 1~4 에는 필요하지 않아요 |
| 4 | 사용자에게 보이는 이름은 Grok Build 이고, 처음 나올 때 옛 이름이 Cursor 라고 적어요 | 옛 이름을 계속 쓰는 것 |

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
- **scope**: 플러그인을 설치하는 범위예요. user 는 이 컴퓨터의 나, project 는 저장소 하나예요.
- **agent team**: Claude Code 에서 에이전트 여럿이 메시지를 주고받는 실험 기능이에요.
