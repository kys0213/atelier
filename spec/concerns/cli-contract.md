# 명령의 계약

> 다른 프로그램이 기대도 되는 것은 종료 코드, 인자, JSON, 그리고 [script 가 읽는 출력](#script-가-읽는-출력) 넷이에요. 나머지 글은 바뀔 수 있어요.

## 역할

script, hook, 자동화, 스킬이 `atelier` 를 불러요. 무엇이 고정이고 무엇이 바뀌는지 명령마다 다시 정하지 않게, 모든 명령에 걸치는 규칙을 여기에 모아요. 명령마다 더 고정하는 것(파일의 형식, 오류 코드, JSON 의 필드)은 그 명령의 spec 이 정해요.

## 정책

1. **계약의 범위** — 1.0 부터 종료 코드, 인자, JSON, 그리고 [script 가 읽는 출력](#script-가-읽는-출력) 넷만 계약이에요. 나머지 사람이 읽는 글은 문구, 순서, 줄 수가 바뀔 수 있어요. 그 글을 잘라 판단하지 말고 종료 코드나 JSON 을 쓰세요. JSON 가운데 hook 과 플러그인만 읽는 것은 [내부 형식](#계약이-아닌-json)이라 계약이 아니에요.
2. **종료 코드의 뜻은 명령마다 달라요** — 같은 숫자를 다른 명령의 뜻으로 읽지 않아요. 틀린 인자도 명령에 따라 달라요. 표는 아래 [종료 코드](#종료-코드)에 있어요.
3. **JSON 의 표기** — 지금 있는 JSON 의 필드 이름은 그대로 두고, 새로 만드는 JSON 은 `snake_case` 로 써요. 있던 이름을 맞추면 읽는 쪽이 깨져요. 다른 프로그램이 정한 형식(Claude Code 의 hook 과 `settings.json`)은 그 프로그램의 이름을 써요.

   | JSON | 표기 |
   |---|---|
   | `check due` 의 출력, `~/.atelier` 의 파일 | `snake_case` |
   | `git reviews`, `git setup guard` 의 출력 | `camelCase` |
   | `git hook list` 의 출력 | Claude Code 의 `settings.json` 의 이름. 모양은 아래 [`git hook list`](#git-hook-list)에 있어요 |

4. **읽는 쪽은 모르는 필드를 무시해요** — `atelier` 가 출력하는 모든 JSON 에 해당해요. 새 버전이 필드를 더할 수 있어요. 모르는 필드가 있다고 실패하면 업데이트한 것만으로 멈춰요. 모르는 **값**을 어떻게 다루는지는 그 JSON 의 spec 이 정해요. `check due` 는 [점검](check.md#due-의-json)에 있어요.
5. **쓰는 쪽은 모르는 필드를 보존해요** — `atelier` 가 읽고 다시 쓰는 파일의 규칙이에요. `~/.atelier` 의 설정, 설치 기록, 처리 기록, `code-style` 의 `installed.json`, Claude Code 의 `settings.json` 에서 모르는 필드를 지우지 않아요. 더 새 버전이나 사용자가 쓴 것일 수 있어요.

4번과 5번은 다른 일이에요. 4번은 출력을 받는 프로그램이 그 필드를 건너뛰어도 된다는 뜻이고, 5번은 `atelier` 가 파일에서 그 필드를 지우면 안 된다는 뜻이에요.

## 종료 코드

`--help` 는 출력했으면 0 이에요. `--version` 은 `atelier` 와 표의 첫 단어(`atelier check --version`)에 있고 0 이에요. 그 아래 명령에 붙이면 모르는 옵션이에요. 모르는 명령은 `session` 과 `orchestrator` 를 빼고 2 예요.

UTF-8 이 아닌 인자는 명령에 닿기 전에 거절해서 모두 2 예요. `session`, `orchestrator`, `git guard`, `git pr-guard` 도 같아요. 아래의 표는 인자가 UTF-8 일 때의 코드예요.

| 명령 | 0 | 1 | 2 | 그 밖 |
|---|---|---|---|---|
| `check` | [점검](check.md#정책)의 1번 | | 틀린 명령이나 인자 | 3, 4, 5 |
| `ade` | [Orca 자동화](orca-automation.md#정책)의 13번 | | 틀린 인자나 환경 변수 | |
| `status` | 할 일이 있거나 일부를 읽지 못해도 0 | 답을 출력하지 못함 | 틀린 인자 | |
| `config` | 성공 | `get` 의 값이 없음 | 틀린 명령, 인자, key | 3: 틀린 값, 또는 설정이 잘못됐거나 읽고 쓸 수 없음. 5: 답을 출력하지 못함 |
| `drift check` | 할 일이 없음. 설치하지 않은 것만 있어도 0 | 원본과 다르거나 새로 생긴 것이 있음 | 틀린 인자, 실행하지 못함 | |
| `code-style check` | 할 일이 없음 | 원본과 다르거나, 새로 생겼거나, 원본에서 없어진 것이 있음 | 틀린 인자, 실행하지 못함, 설치된 언어가 없음 | |
| `drift sync`, `code-style` 의 나머지 | 성공 | | 틀린 인자, 실행하지 못함 | |
| `git guard`, `git pr-guard` | 허용하거나 사용자에게 물음 | 틀린 인자. 호출을 검사하지 않음 | 막음. git 의 답을 얻지 못해 막는 것도 2 | |
| `git hook`, `git reviews`, `git setup guard` | 성공 | 실패. `git hook` 의 하위 명령이 없거나 틀린 것, 종류나 명령이 빠졌거나 빈 것, `git hook` 의 남는 인자도 1 | 모르는 옵션, 틀린 값, 빠진 필수 인자. `git hook register` 의 1 보다 작은 `--timeout` 과, `register` 에만 있는 `--timeout`, `--on-failure` 를 `unregister` 나 `list` 에 준 것도 2. `git reviews` 와 `git setup guard` 는 남는 인자도 2 | |
| `session`, `orchestrator` | 출력하지 못한 때를 빼고 언제나 0. 틀린 인자도 0 | | | |

- `git guard` 와 `git pr-guard` 의 2 는 Claude Code 가 도구 호출을 막는 신호라서, guard 는 막을 때에만 2 로 답해요. 없거나 틀린 대상, 모르는 옵션, 틀리거나 빠진 값, 남는 인자는 모두 1 이에요. 다만 `atelier git --x guard write` 처럼 `guard` 앞에 놓인 틀린 옵션과 UTF-8 이 아닌 인자는 guard 에 닿기 전에 거절해서 2 예요. 1 일 때 무엇이 틀렸는지와 이번 호출을 검사하지 않았다는 것을 표준 오류에 적어요.
- 그 1 이 도구 호출을 막는지는 hook 에 적힌 명령이 정해요. 전체는 아래 [guard 를 부르는 hook](#guard-를-부르는-hook)에 있어요.
- `session push-check` 의 판정은 표준 출력의 JSON 으로 답해요. hook 이 0 이 아닌 코드로 세션이 끝나는 것을 막지 않게 하려는 거예요.
- 읽는 쪽이 닫힌 pipe 처럼 답을 출력하지 못했을 때, `drift`, `code-style`, `git`, `session`, `orchestrator` 의 코드는 정하지 않아요. 지금은 101 일 때가 많아요. `--help` 와 `--version` 을 빼면 `check`, `ade`, `status`, `config` 는 정한 코드로 답해요.
- `code-style` 의 모든 명령은 설치 기록 `installed.json` 이 있는데 읽지 못하면 2 로 끝나고 아무것도 바꾸지 않아요. 끊긴 symlink, 폴더, 권한이 없는 것도 읽지 못한 것이에요. 아무것도 없을 때만 설치 기록이 없는 것으로 봐요.
- **1.0.0 의 한계**: `installed.json` 이 끊긴 symlink, 폴더, 장치 파일, FIFO 이면 일부 명령은 0 으로 끝나거나 파일을 바꾼 뒤 2 로 끝나고, FIFO 이면 끝나지 않을 수 있어요. `code-style check` 는 2 가 아닌 0 이나 1 로 답할 수 있어요. 다음 patch 에서 고쳐요. 룰이나 그룹 폴더가 있는데 읽지 못하면 `code-style check` 가 `EXCLUDED` 와 0 으로 답할 수 있고, 다음 patch 에서 2 로 바뀌어요.
- 하위 명령 없이 부르면 `drift`, `code-style`, `git`, `session`, `orchestrator` 는 도움말을 보여 주고 0 이에요. `check`, `ade`, `config` 와 `atelier` 만 부른 것은 2 예요.

### guard 를 부르는 hook

Claude Code 는 2 가 아닌 실패를 기본으로 통과시켜요. 그래서 guard 가 1 로 끝났을 때의 결과는 등록한 방법에 따라 달라요.

| hook 에 적힌 명령 | guard 가 1 로 끝나면 |
|---|---|
| `git setup guard` 가 등록한 명령(개인, 프로젝트) | 막아요. 0 이 아닌 코드를 모두 2 로 바꾸고, 다시 설치하는 방법과 guard 를 끄는 방법을 알려요 |
| 옛 버전이 등록했거나 직접 적은 `atelier git guard …`, `atelier git pr-guard` | 검사 없이 통과해요. `git setup guard` 를 실행하면 위의 명령으로 바뀌어요 |
| 직접 적은 것 가운데 `atelier` 를 경로로 적은 것 | 검사 없이 통과해요. `git setup guard` 가 바꾸지 않으니 지우고 실행하세요 |
| 다른 명령으로 감싼 것 | 감싼 명령의 종료 코드를 따라요 |

검사 없이 통과하는 두 방법도 hook 에 `"onFailure": "block"` 이 있으면 Claude Code 2.1.295 부터 막아요. 직접 적기보다 `git setup guard` 로 등록하는 것을 권해요. 프로젝트에 등록한 명령은 이 컴퓨터에 `atelier` 가 없을 때만 경고하고 통과해요.

## script 가 읽는 출력

JSON 이 아니지만 형식을 고정한 표준 출력이에요. 표준 오류의 글은 여기에 들지 않아요.

| 명령 | 고정한 것 |
|---|---|
| `atelier --version` | 출력은 `atelier <버전>` 한 줄뿐이에요 |
| `drift check` | 점검한 것마다 [상태 줄](#상태-줄) 하나가 나와요 |
| `code-style check` | 점검한 룰마다 [상태 줄](#상태-줄) 하나가 나와요. 설치된 언어가 없으면 한 줄뿐이에요 |
| `config get <key>` | 값마다 한 줄이고, 다른 글은 나오지 않아요 |

### 상태 줄

`drift check` 와 `code-style check` 는 `<이름>=<STATUS>` 로 시작하는 줄로 답해요. 읽는 규칙은 둘이 같아요.

- `<이름>` 은 첫 `=` 앞까지, `<STATUS>` 는 그 뒤 첫 공백이나 줄 끝까지예요. STATUS 뒤에 ` (경로나 까닭)` 이 붙을 수 있고, 괄호 안의 글은 계약이 아니에요.
- 이 모양이 아닌 줄은 무시하세요. 지금은 끝의 요약 한 줄(`→ 5 checked, …`)이 그래요.
- 줄의 순서는 약속하지 않아요. 몇 번째 줄인지 보지 말고 이름으로 찾으세요.
- 모르는 이름은 새 항목으로 받아들이세요.
- 모르는 STATUS 는 문제가 있는 것으로 다루세요. 파일 이름에 `=` 가 있으면 이름이 거기서 잘려서 STATUS 가 모르는 값이 될 수 있어요. 그때도 같아요.
- 줄바꿈 같은 제어 문자는 이름과 괄호 안에서 `\u{a}` 처럼 바꿔 보여 줘요. 그래서 하나는 언제나 한 줄이에요.

### `drift check`

`<STATUS>` 는 넷이에요.

| STATUS | 뜻 |
|---|---|
| `OK` | 원본과 같음 |
| `DRIFTED` | 원본과 다르거나, 표시나 파일이 깨짐 |
| `NEW` | 같이 설치한 다른 파일은 있는데 이 파일만 없음 |
| `NOT_INSTALLED` | 설치하지 않음 |

### `code-style check`

이름은 `code-style/<그룹>/<파일>` 이에요. `EXCLUDED` 인 룰은 `code-style/` 뒤를 `code-style restore --rule` 에 그대로 쓸 수 있어요. 파일 이름에 `=` 나 제어 문자가 있으면 쓸 수 없어요. `<STATUS>` 는 여섯이에요.

| STATUS | 뜻 | 이 STATUS 만 있을 때의 종료 코드 |
|---|---|---|
| `OK` | 원본과 같음 | 0 |
| `EXCLUDED` | 프로젝트에 설치한 룰을 프로젝트가 지움 | 0 |
| `DRIFTED` | 원본과 다르거나 UTF-8 이 아님 | 1 |
| `NEW` | 원본에 있는 룰이 프로젝트에 없음. 지웠다는 기록도 없음 | 1 |
| `ORPHANED` | 원본에 없는 룰이 프로젝트에 남아 있음 | 1 |
| `NOT_INSTALLED` | 설치된 언어가 없음 | 2 |

- 앞의 다섯은 섞여 나와요. `DRIFTED`, `NEW`, `ORPHANED` 가 하나라도 있으면 1 이에요.
- `--lang` 이나 `--app` 을 주면 설치하지 않았어도 고른 것과 base 를 점검해요. 없는 룰은 `NEW` 예요.
- 설치된 언어가 없으면 `code-style=NOT_INSTALLED (<설치 폴더>)` 한 줄만 나와요. 이름은 룰이 아니라 `code-style` 이에요. `--lang` 과 `--app` 을 모두 주지 않았을 때만 나오고, `--project-dir` 의 폴더가 없어도 같아요.
- `drift check` 의 `NOT_INSTALLED` 는 0 이지만 여기서는 2 예요. 괄호는 `drift check` 처럼 사람이 볼 경로이고, 상태 줄의 규칙대로 계약이 아니에요.
- 2 인데 상태 줄이 없으면 점검하지 못한 것이에요. 설치 기록이 깨졌거나 읽지 못한 때도 그래요. 까닭은 표준 오류에 있어요.
- 설치된 언어가 없는지는 종료 코드 2 와 이 상태 줄로 판단하세요. 플러그인의 스킬도 이 줄을 읽어요. 표준 오류의 `Error: no code-style language installed` 는 계약이 아니에요. 이 문구로 판단하는 옛 플러그인이 있어서 남겨 둬요.

### `config get`

| 경우 | 표준 출력 | 종료 코드 |
|---|---|---|
| 값이 하나 | 값과 줄바꿈 하나 | 0 |
| 목록(`repos`, `jobs.*.checks`) | 항목마다 값과 줄바꿈 하나. 순서는 설정 그대로예요 | 0 |
| 설정 파일에 빈 목록 `[]` 을 적음 | 아무것도 없음 | 0 |
| 정한 값이 없고 기본값이 있음 | 기본값과 줄바꿈 하나 | 0 |
| 정한 값도 기본값도 없음 | 아무것도 없음 | 1 |

- 값 안에는 줄바꿈이 없어요. 줄바꿈 같은 제어 문자가 든 값은 틀린 값이라 3 으로 끝나요.
- 점검 이름만은 이 버전이 모르는 이름도 받아서 제어 문자가 들어 있을 수 있어요. 그런 문자는 `\u{a}` 처럼 바꿔 보여 주므로 여전히 한 줄이에요.

## `git hook list`

`<project-dir>/.claude/settings.json` 의 `hooks` 를 그대로 보여 줘요. hook 의 종류가 key 이고 값은 `settings.json` 의 그 목록이에요. 이름은 모두 Claude Code 의 것이고, atelier 가 모르는 필드도 그대로 나와요.

```json
{ "Stop": [{ "matcher": "*", "hooks": [{ "type": "command", "command": "bash hook.sh" }] }] }
```

| 경우 | 표준 출력 | 종료 코드 |
|---|---|---|
| 종류를 주지 않음 | 모든 종류 | 0 |
| 종류를 줌 | 그 종류 하나만 | 0 |
| 종류를 줬는데 등록된 것이 없음. 설정 파일이 없는 것도 같아요 | `{"<종류>": []}` | 0 |
| 종류를 주지 않았고 설정 파일이나 `hooks` 가 없음 | `{}` | 0 |
| 설정 파일이 깨졌거나 읽을 수 없음. `hooks` 가 `null` 이나 `[]` 처럼 객체가 아닌 것도 같아요 | 아무것도 없음 | 1 |

## `code-style` 과 symlink

설치 폴더는 `<project-dir>/.claude/rules/atelier/code-style` 이에요. 여러 프로젝트가 룰 한 벌을 나눠 쓰려고 이 경로에 symlink 를 둘 수 있어요.

- **`uninstall` 은 링크 너머의 파일을 지우지 않아요.**
  - 언어, 앱 성격, base 의 폴더나 룰 파일이 링크이면 링크만 지워요. 가리키는 곳이 프로젝트 안이어도 같아요. 끊긴 링크와, 폴더가 아닌 것을 가리키는 그룹 폴더의 링크는 정하지 않아요.
  - `.claude` 부터 `code-style` 까지의 링크 때문에 설치 폴더가 프로젝트 바깥에 있으면, 아무것도 바꾸지 않고 2 로 끝나요. 프로젝트 안에 있으면 링크가 없을 때처럼 지워요.
  - 안과 바깥은 링크를 모두 따라간 실제 경로로 견줘요. `--project-dir` 자체나 그 앞의 경로가 링크인 것은 바깥이 아니에요.
  - macOS 에서 프로젝트 안을 `/System/Volumes/Data` 로 적은 링크는 지금 바깥으로 봐요. 1.x 에서 안으로 바뀔 수 있어요.
  - 이 약속은 명령이 도는 동안 경로의 링크가 바뀌지 않을 때의 것이에요.
- **`install`, `update`, `restore` 는 링크를 따라가요.** `install` 과 `update` 는 바깥의 룰도 원본에 맞게 고치고 새 룰을 만들어요. `restore` 는 뺀 룰을 바깥에 되살려요. `update` 는 원본에서 없어진 룰(`ORPHANED`)도 링크된 폴더에서 백업하고 지워요. 나눠 쓰는 모든 프로젝트에 적용돼요.
- `installed.json` 이 링크이면 지금은 기록을 바꾸는 명령이 가리키는 파일을 고쳐요. `uninstall` 도 그래요. 이 동작은 계약이 아니라서 바뀔 수 있어요. 룰을 나눠 쓰려면 기록만 링크하지 말고 `code-style` 폴더나 그 상위 폴더를 링크하세요.

## 계약이 아닌 JSON

아래는 hook 과 플러그인만 읽는 내부 형식이에요. 버전이 바뀌면 모양이 바뀔 수 있으니 script 에서 읽지 마세요. 종료 코드는 계약이에요.

| 명령 | 읽는 쪽 |
|---|---|
| `git hook register`, `git hook unregister` | 플러그인의 설정 명령 |
| `git guard` 가 사용자에게 물을 때 | Claude Code |
| `session push-check` 가 세션의 종료를 막을 때 | Claude Code |
| `orchestrator spawn-check`, `orchestrator compact-note` | 플러그인의 hook 모듈 |

## 제약 조건

- 신호로 끝난 것과 결함으로 멈춘 것의 종료 코드는 정하지 않아요. 표에 없는 코드는 실패로 다루세요. `check` 는 결함으로 멈춰도 정한 코드로 답해요.

## 미결정 사항

없음
