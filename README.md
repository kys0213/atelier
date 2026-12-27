# atelier

> **In English:** atelier is a Rust command-line tool, together with the skills, hooks and rules it supports, that helps coding agents follow a consistent workflow from design to merged pull request. This repository was split from [kys-claude-plugin](https://github.com/kys0213/kys-claude-plugin) and has no release of its own yet: you can build the CLI from source, while the Claude Code plugin is still distributed from the former repository. The documentation is in Korean.

atelier는 코딩 에이전트가 설계 합의부터 구현, 리뷰, PR 병합까지 같은 기준으로 일하게 돕는 도구예요. 결정적인 판정과 변환은 Rust CLI 가 하고, 판단이 필요한 일은 스킬과 규칙이 안내해요.

## 지금 상태

- 이 저장소는 `kys-claude-plugin` 에서 atelier 만 분리한 것이에요. 이력과 `atelier/v*` 태그를 유지했어요.
- 이 저장소에서 나온 릴리즈는 아직 없어요. CLI 는 소스에서 빌드해요.
- Claude Code 플러그인은 아직 옛 저장소에서 배포해요. 플러그인을 쓰려면 Claude Code 에서 아래 두 명령을 실행해요.

```
/plugin marketplace add kys0213/kys-claude-plugin
/plugin install atelier@kys-claude-plugin
```

- `assets/` 를 플러그인으로 바로 설치하지 마세요. CLI 를 설치하는 스크립트(`assets/scripts/ensure-binary.sh`)가 옛 배치를 전제로 해서 여기서는 동작하지 않아요.

## 설치

> 아직 공개 전이에요. 아래 명령은 첫 정식 버전인 1.0.0 을 공개한 뒤부터 동작해요. 그전에는 소스에서 빌드하세요.

macOS arm64 와 Linux x86_64 에서 `~/.local/bin/atelier` 에 설치해요.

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

- **proxy**: `install.sh` 는 `~/.curlrc` 를 읽지 않아요. proxy 는 `HTTPS_PROXY` 환경 변수로 지정하세요.
- **옛 플러그인 확인**: `atelier status` 가 갱신할 플러그인과 명령을 보여 줘요.
- **제거**: `rm ~/.local/bin/atelier`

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
| `scripts/` | 문서와 고지를 검사하는 스크립트 |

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
```

## 라이선스

[MIT](LICENSE). 다른 저작물에서 가져온 내용은 [NOTICE.md](NOTICE.md), Rust 의존성은 [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md) 에 있어요.
