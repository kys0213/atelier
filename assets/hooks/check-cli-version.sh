#!/bin/sh
# shellcheck shell=bash
# check-cli-version.sh — SessionStart hook
# 세션 시작 시 설치된 atelier CLI 버전이 활성 플러그인 버전과 일치하는지 확인합니다.
#
# 트리거: SessionStart (글로벌 등록 — atelier 설치 여부로 스스로 판단)
# 동작:
#   - PATH 에 절대 경로 항목 없음, atelier CLI 나 bash 미설치 → exit 0 (무음 — atelier 미사용 환경 배려)
#   - 설치 버전 < 플러그인 버전 → 업데이트 안내 한 줄 출력 후 exit 0
#   - 최신/상위 버전 → exit 0 (무음)
#   - SemVer 가 아닌 버전, 비교할 수 없음 → exit 0 (업데이트 안내 없음)
#   - atelier --version 이 5초 안에 버전 줄을 내지 않음 → 그 프로세스와 자식을 끝내고 exit 0 (무음)
#   - atelier 를 띄울 셸이 4초 안에 PID 를 내지 않음 → exit 0 (무음, atelier 를 띄우지 않음)

if [ "${1-}" != in-bash ]; then
  # `.` 으로 읽지 못하면 sh 는 0 이 아닌 코드로 바로 끝난다. subshell 에서 먼저 읽어 원인만 stderr 에 남긴다.
  ABSOLUTE_PATH="${0%/*}/../scripts/absolute-path.sh"
  # shellcheck source=SCRIPTDIR/../scripts/absolute-path.sh
  (. "$ABSOLUTE_PATH") || exit 0
  # shellcheck source=SCRIPTDIR/../scripts/absolute-path.sh
  . "$ABSOLUTE_PATH"
  keep_absolute_path_entries || exit 0

  # atelier 미설치 환경은 가장 싼 builtin 검사로 먼저 가른다 — 이 hook 은 모든 세션에서
  # 실행되므로(미설치가 다수), plugin.json 파싱·stdin 처리 전에 즉시 종료한다.
  command -v atelier > /dev/null 2>&1 || exit 0
  command -v bash > /dev/null 2>&1 || exit 0
  exec bash "$0" in-bash
fi

set -euo pipefail

# stdin 소비 (SessionStart hook은 session info를 stdin으로 받음)
cat > /dev/null

# --- plugin.json에서 버전 읽기 ---
PLUGIN_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PLUGIN_JSON="${PLUGIN_ROOT}/.claude-plugin/plugin.json"

if [[ ! -f "$PLUGIN_JSON" ]]; then
  exit 0
fi

PLUGIN_VERSION=$(grep -o '"version"[[:space:]]*:[[:space:]]*"[^"]*"' "$PLUGIN_JSON" | head -1 | sed 's/.*"\([^"]*\)"$/\1/')

if [[ -z "$PLUGIN_VERSION" ]]; then
  exit 0
fi

# --- 설치된 CLI 버전 확인 ---
pid=""
line=""
end_cli() {
  # 1 이하의 값을 kill 에 음수로 주면 다른 프로세스까지 닿는다.
  [[ "$pid" =~ ^[0-9]+$ ]] && ((pid > 1)) || return 0
  # pid 를 id 로 하는 process group 은 그 프로세스가 대표일 때만 있다. 없으면 그 프로세스만 끝낸다.
  if kill -0 -- "-$pid" 2>/dev/null; then
    kill -9 -- "-$pid" 2>/dev/null || true
  else
    kill -9 "$pid" 2>/dev/null || true
  fi
}
# macOS bash 3.2 는 read 가 줄을 읽는 도중에도 trap 을 실행하고, 그때까지 읽은 글자는 trap 에서 보이지 않는다.
cut=""
trap 'cut=1' HUP INT TERM
{
  read -r -t 4 pid || exit 0
  trap 'end_cli; exit 0' HUP INT TERM
  if [[ -n "$cut" ]]; then end_cli; exit 0; fi
  status=0
  # macOS bash 3.2 의 read -t 는 정수만 받고 시간 초과에 1 을, bash 4 이상은 128 보다 큰 값을 돌려준다.
  # bash 4.4 이상은 시간 초과에도 그때까지 읽은 조각을 변수에 남긴다.
  read -r -t 5 line || status=$?
  if ((status > 128)); then line=""; fi
  end_cli
} < <(
  exec 2>/dev/null
  # job control 을 켜면 뒤에 띄운 명령이 자기 process group 의 대표가 된다.
  set -m
  /bin/sh -c 'echo $$ && exec atelier --version' < /dev/null &
)
trap - HUP INT TERM
INSTALLED_VERSION=$(printf '%s\n' "$line" | awk '{print $NF}' || echo "")

if [[ -z "$INSTALLED_VERSION" ]]; then
  exit 0
fi

# --- SemVer 비교 ---
VERSION_ORDER="${PLUGIN_ROOT}/scripts/version-order.sh"
# 읽다가 실패하면 이 셸이 바로 끝날 수 있어 subshell 에서 먼저 읽는다.
# shellcheck source=SCRIPTDIR/../scripts/version-order.sh
(. "$VERSION_ORDER") || exit 0
# shellcheck source=SCRIPTDIR/../scripts/version-order.sh
. "$VERSION_ORDER"
ORDER=$(compare_versions "$INSTALLED_VERSION" "$PLUGIN_VERSION") || exit 0

if [[ "$ORDER" == "-1" ]]; then
  echo "atelier CLI 업데이트 필요: v${INSTALLED_VERSION} → v${PLUGIN_VERSION}. /atelier:update 를 실행하세요."
fi

exit 0
