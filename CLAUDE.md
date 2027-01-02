# CLAUDE.md

## 배치

- crate 는 저장소 루트(`src/`, `tests/`)에, 코딩 에이전트가 읽는 산출물과 그 테스트는 `assets/` 에 둡니다. 제품 정책은 `spec/`, 설계 기록은 `plans/` 입니다.
- `assets/scripts/ensure-binary.sh` 는 crate 가 플러그인 폴더의 `cli/` 에 있던 옛 배치용입니다. 이 저장소에서는 쓰지 않고, 이 배치에 맞추려고 고치지도 않습니다. 플러그인은 아직 `kys-claude-plugin` 에서 배포합니다.

## 설계 최우선 원칙 (Design First)

코드를 쓰기 전에 요구사항 정리 → 사이드이펙트 조사 → 설계를 끝냅니다. 코드를 돌려야 답이 나오는 의문은 저장소 밖 임시 폴더에서 최소한의 코드로 확인합니다. 모호함이 없는 작은 변경은 무엇을·어디서·어떻게 바꾸는지 한 문장으로 재진술하면 충분합니다.

- **자문**: 되돌리기 어려운 결정(공개 계약 · 저장된 데이터(삭제 포함) · 보안)에서만 받습니다. 판단이 갈리는 관심사마다 Fable 어드바이저를 하나씩 `Plan` 타입의 새 agent 로 띄웁니다. 요구사항, 읽을 파일, 배제한 선택지를 넘기고 메인의 결론은 넘기지 않습니다. 어드바이저는 권고만 내고, 채택·기각은 메인이 정해 근거와 함께 plan·커밋·PR 설명에 남깁니다. Fable 을 쓸 수 없으면 그 사유를 남기고 진행합니다.
- **승인**: 아래에 걸리는 결정만 사용자의 답을 받고 시작합니다. 나머지는 직접 정하고 근거를 남깁니다.
  1. 해석이 둘 이상으로 갈리는 의도
  2. 공개 계약이나 사용자에게 보이는 동작의 변경
  3. 되돌리기 어렵거나 저장소 밖으로 나가는 행위 (강제 push · 배포 · 외부 전송 · 데이터 삭제)
  4. 요청 범위 밖으로 넓어지는 변경
  5. 도메인 의미의 결정

## 편집 전 경로 규칙 로드

파일을 편집·생성하기 전에 같은 경로의 기존 파일을 Read 로 열어 `.claude/rules/` 의 경로별 규칙을 로드합니다. `sed -i`·스크립트로 하는 수정과 여러 파일 검색으로는 로드되지 않습니다.

## 구현 원칙

- SOLID 를 따릅니다.
- 외부 시스템과 상호작용하는 기능은 `인터페이스 정의 → 인메모리 구현 → 테스트 (fail) → 코어 구현 (pass) → 실제 구현 연결` 순서로 만들고 최종 출력으로 검증합니다.

## 코드 품질 게이트

lint, format, test 가 실패하면 변경한 부분이 아니더라도 고친 뒤 push 합니다. 실행할 명령은 README 의 검사 절에 있습니다. `Cargo.lock` 이나 `NOTICE.md` 가 바뀌면 `python3 scripts/third-party-licenses.py` 로 고지를 다시 만듭니다. `rust-toolchain.toml` 의 버전이 바뀌면 `LICENSES/rust-<버전>/` 도 새 버전의 원문으로 다시 모읍니다: Rust 저장소의 그 태그에서 musl 버전은 `src/ci/docker/scripts/musl-toolchain.sh`, LLVM 은 `src/llvm-project`, crate 는 `library/Cargo.lock` 에 있고, `COPYRIGHT-library.html` 에 없는 것만 넣습니다. 원문은 공식 출처에서 받고, 파일마다 출처와 sha256 을 `components.json` 에 적습니다.

musl 과 표준 라이브러리의 소스 파일 안에만 있는 고지는 이 검사가 찾지 못합니다. toolchain 을 올릴 때는 새 원문을 모은 뒤 저장소 루트의 한 셸에서 아래 순서로 확인합니다.

1. Linux 바이너리를 link map 과 함께 빌드합니다. 고정한 toolchain 에 target 과 `rust-src` 가 설치됩니다.

   ```bash
   W=$(mktemp -d)
   rustup target add x86_64-unknown-linux-musl
   rustup component add rust-src
   cargo rustc --release --locked --target x86_64-unknown-linux-musl --target-dir "$W/target" --bin atelier -- -C linker=rust-lld -C "link-arg=-Map=$W/link.map"
   ```

2. 링크된 musl 소스 가운데 고지가 든 파일을 찾습니다. 다른 아키텍처 폴더(`aarch64`, `x32` 등)의 결과는 버립니다.

   ```bash
   RUST=$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)
   MUSL=$(basename "LICENSES/rust-$RUST"/musl-*)
   curl -fsSL "https://musl.libc.org/releases/$MUSL.tar.gz" | tar -xzf - -C "$W"
   grep -oE 'libc\.a\([^)]*\)' "$W/link.map" | sed -E 's/.*\((.*)\.l?o\)/\1/' | sort -u | while read -r name; do find "$W/$MUSL/src" -name "$name.[csS]" -exec grep -liE 'copyright|licen[sc]e' {} +; done
   ```

3. 표준 라이브러리 소스 가운데 고지나 다른 저작물에서 가져왔다는 표시가 든 파일을 찾습니다. `libm` 의 고지는 모아 둔 `libm/LICENSE.txt` 에 있어 뺍니다. 파일의 코드가 링크됐는지는 모듈 경로로 봅니다. 아래는 `core/src/slice/memchr.rs` 의 예입니다. 인라인된 함수는 link map 에 나오지 않으므로 0 이 나와도 빠졌다는 근거는 아닙니다. macro 에서 온 코드는 파일 이름이나 모듈 경로가 아니라 macro 가 펼쳐진 심볼로 찾습니다. `compiler-builtins` 의 `asymmetric.rs` 는 `u128_div_rem` 으로 펼쳐져 `__udivti3`, `__umodti3`, `__divti3`, `__modti3` 에 들어갑니다. 원본의 라이선스를 확인하지 못해서, 이름에 아래 마지막 명령의 패턴이 든 코드나 `compiler_builtins` 의 코드가 링크되면 Linux 릴리즈 빌드도 실패합니다. 이 패턴은 `scripts/release/link_map.py` 의 `DIVISION` 과 같게 둡니다.

   ```bash
   LIB="$(rustc --print sysroot)/lib/rustlib/src/rust/library"
   grep -rlIiE 'copyright|licen[sc]e|(adapted|taken|ported) from' --include='*.rs' "$LIB" | grep -v '/compiler-builtins/libm/'
   grep -c '4core5slice6memchr' "$W/link.map"
   grep -nE '__(u?div|u?mod|u?divmod)ti[34]|u128_div_rem' "$W/link.map"
   ```

4. 찾은 파일의 저작권 줄과 조건이 `THIRD-PARTY-LICENSES.md` 에 있는지 봅니다. 가져왔다는 표시만 있으면 원본의 라이선스를 공식 출처에서 확인합니다. 없으면 파일과 원문을 사용자에게 알리고 넣을지 정합니다.

## PR 과 커밋

- PR 타이틀과 커밋은 `<type>(<scope>): <description>` 형식입니다. description 은 영어 소문자로 시작하는 명령형이고 마침표가 없습니다.
- PR 본문은 `.github/pull_request_template.md` 의 4단(왜 · 무엇을 · 어떻게 · 확인 방법)을 씁니다. 작성 전에 그 파일을 Read 로 엽니다.

## 책임 경계 (CLI vs Skill/Agent)

**변환**은 CLI 에, **결정**은 Skill/Agent 에 둡니다. "두 번 호출해서 결과가 항상 같아야 하나?" 같아야 하면 CLI 입니다. CLI 는 인자로 받은 만큼만 동작하고, 환경을 보고 추측하지 않습니다.

## 문서 계층 (Spec / Rules / Plan)

| | Spec (`spec/`) | Rules (CLAUDE.md, `.claude/rules/`) | Plan (`plans/`) |
|---|---|---|---|
| 관점 | 제품이 **무엇**이어야 하는가 | 작업자가 **어떻게** 일하는가 | 그 시점에 **왜** 그렇게 결정했는가 |
| 현실과 어긋나면 | spec 또는 코드를 고칩니다 | 지침을 고칩니다 | 고치지 않습니다 |
| 판단 근거로 | 씁니다 | 씁니다 | 쓰지 않습니다 |

동작·계약이 그대로인 리팩토링에 spec 본문을 고쳐야 한다면 spec 이 구현 세부에 결합된 것입니다.
