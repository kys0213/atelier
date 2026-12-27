---
paths:
  - "**/.github/**"
---

# Git Workflow Rules

## PR 타이틀과 커밋 메시지

```
<type>(<scope>): <description>
```

| Type | 설명 |
|------|------|
| `major` | 호환성이 깨지는 변경 |
| `feat` | 새 기능 |
| `fix` | 버그 수정 |
| `refactor` | 동작이 같은 구조 변경 |
| `docs`, `test`, `ci`, `chore`, `perf`, `style`, `build`, `revert` | 이름 그대로 |

- **scope** (권장): 바뀐 영역의 이름. CLI 는 모듈 이름(`git`, `drift`, `session`), 산출물은 스킬이나 디렉토리 이름(`orchestrator`, `hooks`, `rules`)
- **description**: 영어 소문자로 시작, 마침표 없음, 명령형 현재 시제, 50자 이내 권장. 버전 PR 만 예외로 버전을 그대로 적는다
- 커밋 본문에는 상세 설명을, footer 에는 `Closes #<번호>`, `BREAKING CHANGE:`, `Co-Authored-By:` 를 둘 수 있다

```
✅ feat(drift): report files removed upstream
❌ Update stuff                    # type 없음
❌ feat: Add new feature.          # 마침표, 대문자
```

커밋 메시지에서 분리 전 저장소의 PR 과 이슈는 `kys-claude-plugin PR <번호>` 로 적는다. `#번호` 는 이 저장소의 항목으로 이어진다.

## 버전 PR

배포할 때만 이 저장소에 `release/<버전>` 브랜치를 만들어 main 으로 PR 을 연다. 타이틀은 `chore(release): <버전>` 이고, 병합하면 그 버전이 바로 공개된다.

- 브랜치, 타이틀, `Cargo.toml` 의 버전이 모두 같아야 한다. 바꾸는 파일은 `Cargo.toml` 과 `Cargo.lock` 뿐이다. 다른 브랜치와 fork 에서는 버전을 올리지 않는다
- `release-notes/<버전>.md` 를 먼저 다른 PR 로 main 에 넣는다. 없거나, 비었거나, 일반 파일이 아니거나, UTF-8 이 아니거나, 50,000 byte 를 넘으면 버전 PR 의 검사가 실패한다
- `release/` 로 시작하는 브랜치와 `chore(release):` 타이틀은 버전을 올릴 때만 쓴다. squash 로 병합한 뒤 브랜치를 지운다
- 버전을 낮추는 PR 은 배포하지 않는 되돌리기다. 이 저장소의 브랜치에서 main 으로 열고 같은 두 파일만 바꾼다. GitHub 의 Revert 가 만든 브랜치와 타이틀은 그대로 둔다
- 병합과 릴리즈가 이어지므로 사용자의 승인을 받고 병합한다. 태그와 릴리즈를 손으로 만들지 않는다. Release workflow 의 직접 실행은 병합한 버전 PR 의 실패한 배포를 이어 갈 때만 쓴다

```
✅ chore(release): 1.0.0-rc.1
❌ chore(release): bump version       # 버전 없음
❌ feat(drift): add report and bump   # 다른 변경과 섞임
```

## 브랜치 이름

`<type>/<short-description>` (예: `fix/hook-path-issue`). 버전 PR 은 예외로 `release/<버전>` 을 쓴다 (예: `release/1.0.0-rc.1`)

## PR 본문

- **형식**: `왜` · `무엇을` · `어떻게` · `확인 방법` 4단. 이름을 바꾸거나 빼지 않는다
- **문체**: 한국어 해요체 단문, 개조식 우선. 코드·명령·식별자는 원문 유지
- **용어**: 표준 용어를 그대로 쓰고 본문에서 풀어 쓰지 않는다. 독자가 모를 수 있는 용어는 4단 뒤 `## 용어 사전` 에 `- **용어**: 뜻. 이 맥락에서의 영향.` 한 줄로 모은다. 풀 용어가 없으면 생략한다
- **어떻게**: 대안이 있었다면 왜 이것을 골랐는지 적는다
- **확인 방법**: 리뷰어가 따라 할 수 있는 단계로 적는다
