#!/bin/sh
# install.sh — atelier CLI 를 ~/.local/bin/atelier 에 설치하거나, 업데이트하거나, 지정한 버전으로 되돌린다.
#
# 사용법: sh install.sh [버전]
#   버전을 생략하면 최신 정식 버전을 설치하고, 설치된 것이 같거나 높으면 바꾸지 않는다.

REPO=kys0213/atelier
RELEASES=https://github.com/$REPO/releases

say() {
  printf '%s\n' "$*"
}

warn() {
  printf '%s\n' "$*" >&2
}

die() {
  warn "오류: $*"
  exit 1
}

# SemVer 우선순위로 $1 이 $2 보다 낮으면 -1, 같으면 0, 높으면 1, 버전이 아니면 invalid 를 출력한다.
# awk 와 sh 의 산술은 큰 수의 자릿수를 잃으므로 숫자도 문자열로 비교한다.
version_order() {
  LEFT=$1 RIGHT=$2 LC_ALL=C awk '
    function text(x, y) {
      if ((x "") == (y "")) return 0
      return ((x "") < (y "")) ? -1 : 1
    }
    function number(x, y) {
      if (length(x) != length(y)) return length(x) < length(y) ? -1 : 1
      return text(x, y)
    }
    function identifier(x, y,    x_number, y_number) {
      x_number = x ~ /^[0-9]+$/
      y_number = y ~ /^[0-9]+$/
      if (x_number && y_number) return number(x, y)
      if (x_number) return -1
      if (y_number) return 1
      return text(x, y)
    }
    function core(version) {
      sub(/[-+].*/, "", version)
      return version
    }
    function prerelease(version) {
      sub(/[+].*/, "", version)
      return index(version, "-") ? substr(version, index(version, "-") + 1) : ""
    }
    function order(x, y,    xs, ys, x_count, y_count, i, result) {
      split(core(x), xs, /[.]/)
      split(core(y), ys, /[.]/)
      for (i = 1; i <= 3; i++) {
        result = number(xs[i], ys[i])
        if (result) return result
      }
      x_count = split(prerelease(x), xs, /[.]/)
      y_count = split(prerelease(y), ys, /[.]/)
      if (!x_count && !y_count) return 0
      if (!x_count) return 1
      if (!y_count) return -1
      for (i = 1; i <= x_count && i <= y_count; i++) {
        result = identifier(xs[i], ys[i])
        if (result) return result
      }
      if (x_count == y_count) return 0
      return x_count < y_count ? -1 : 1
    }
    BEGIN {
      number_id = "(0|[1-9][0-9]*)"
      pre_id = "(0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*)"
      build_id = "[0-9A-Za-z-]+"
      valid = "^" number_id "[.]" number_id "[.]" number_id \
        "(-" pre_id "([.]" pre_id ")*)?([+]" build_id "([.]" build_id ")*)?$"
      if (ENVIRON["LEFT"] !~ valid || ENVIRON["RIGHT"] !~ valid) print "invalid"
      else print order(ENVIRON["LEFT"], ENVIRON["RIGHT"])
    }'
}

is_release_version() {
  case $1 in
    *+*) return 1 ;;
  esac
  [ "$(version_order "$1" "$1")" = 0 ]
}

detect_asset() {
  system="$(uname -s) $(uname -m)"
  if [ "$system" = "Darwin x86_64" ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null)" = 1 ]; then
    system="Darwin arm64"
  fi
  case $system in
    "Darwin arm64") asset=atelier-aarch64-apple-darwin.tar.gz ;;
    "Linux x86_64") asset=atelier-x86_64-unknown-linux-musl.tar.gz ;;
    *) die "지원하지 않는 환경입니다: $system. macOS arm64 와 Linux x86_64 만 지원합니다." ;;
  esac
}

require_commands() {
  for name in awk curl grep mktemp tar; do
    command -v "$name" >/dev/null || die "\`$name\` 명령이 필요합니다."
  done
  if command -v sha256sum >/dev/null; then
    sha256_command=sha256sum
  elif command -v shasum >/dev/null; then
    sha256_command='shasum -a 256'
  else
    die "sha256 을 계산할 \`sha256sum\` 이나 \`shasum\` 명령이 필요합니다."
  fi
}

# `sudo` 는 HOME 을 그대로 두기도 해서, 사용자의 폴더에 root 소유의 파일이 생길 수 있다.
refuse_root_in_another_home() {
  [ "$(id -u)" = 0 ] || return 0
  # shellcheck disable=SC2012 # 소유자를 읽는 stat 의 옵션은 macOS 와 Linux 가 다르다.
  owner=$(ls -ldn "$HOME/" | awk 'NR == 1 { print $3 }')
  [ "$owner" = 0 ] ||
    die "root 로 실행했지만 HOME 이 root 의 폴더가 아닙니다: $HOME
sudo 없이 다시 실행하세요. root 용으로 설치하려면 HOME 을 root 의 폴더로 지정하세요."
}

refuse_directory() {
  if [ -d "$dest" ]; then
    die "$dest 이(가) 폴더이거나 폴더를 가리키는 링크라서 설치할 수 없습니다. 옮기거나 지운 뒤 다시 실행하세요."
  fi
}

version_of() {
  shown=$("$1" --version) || return 1
  case $shown in
    "atelier "*) shown=${shown#atelier } ;;
    *) return 1 ;;
  esac
  [ "$(version_order "$shown" "$shown")" = 0 ] || return 1
  printf '%s' "$shown"
}

# 파일이 없으면 아무것도 출력하지 않고, 버전을 읽을 수 없으면 ? 를 출력한다.
installed_version() {
  if [ -e "$dest" ] || [ -L "$dest" ]; then
    version_of "$dest" 2>/dev/null || printf '?'
  fi
}

# 셸은 앞에서 도는 자식이 끝나야 trap 을 실행하지만, `wait` 중에는 바로 실행한다.
run() {
  waiting=1
  "$@" &
  wait "$!"
  code=$?
  waiting=
  return "$code"
}

fetch() {
  # curl 은 -q 가 첫 인자일 때만 ~/.curlrc 를 읽지 않는다. 그 파일이 아래 옵션을 약하게 만들 수 있다.
  run curl -q -fsS --proto '=https' --tlsv1.2 --connect-timeout 15 \
    --speed-limit 1024 --speed-time 30 "$@"
}

cleanup() {
  trap '' INT TERM HUP PIPE
  if [ -n "$work" ]; then
    rm -f "$work"/*
    rmdir "$work"
  fi
  for created in $created_dirs; do
    rmdir "$home/$created" 2>/dev/null
  done
}

on_signal() {
  trap '' INT TERM HUP PIPE
  if [ -n "$waiting" ]; then
    kill "$!" 2>/dev/null
    wait "$!" 2>/dev/null
  fi
  warn "중단했습니다."
  exit "$1"
}

prepare_work_dir() {
  waiting=
  work=
  created_dirs=
  trap cleanup EXIT
  trap 'on_signal 129' HUP
  trap 'on_signal 130' INT
  trap 'on_signal 141' PIPE
  trap 'on_signal 143' TERM

  [ -d "$dir" ] || created_dirs=.local/bin
  [ -d "$home/.local" ] || created_dirs="$created_dirs .local"
  mkdir -p "$dir" || die "$dir 폴더를 만들 수 없습니다."
  # Ctrl-C 는 자식에게도 간다. mktemp 가 폴더를 만들고 이름을 출력하기 전에 끝나면 그 폴더가 남는다.
  work=$(trap '' INT TERM HUP PIPE; mktemp -d "$dir/.atelier-install.XXXXXX") ||
    die "$dir 에 쓸 수 없습니다."
}

resolve_latest() {
  fetch -o /dev/null -w '%{redirect_url}' "$RELEASES/latest" >"$work/latest" ||
    die "최신 버전을 확인하지 못했습니다. 네트워크를 확인하고 다시 실행하세요."
  location=$(cat "$work/latest")
  target=${location#"$RELEASES/tag/v"}
  if [ "$location" = "$RELEASES" ]; then
    die "정식 릴리즈가 아직 없습니다. $RELEASES 에서 버전을 고른 뒤 그 버전을 지정하세요:
  curl -fsSL $RELEASES/download/v<버전>/install.sh | sh -s -- <버전>"
  elif [ "$target" = "$location" ] || ! is_release_version "$target"; then
    die "최신 버전을 알 수 없습니다. GitHub 의 응답: ${location:-(redirect 없음)}"
  fi
}

needs_no_change() {
  case $1 in
    '' | '?') return 1 ;;
  esac
  if [ -n "$requested" ]; then
    [ "$1" = "$target" ]
    return
  fi
  order=$(version_order "$1" "$target")
  [ "$order" = 0 ] || [ "$order" = 1 ]
}

say_unchanged() {
  if [ "$(version_order "$1" "$target")" = 0 ]; then
    say "이미 설치되어 있어 바꾸지 않았습니다: atelier $1"
  else
    say "설치된 버전이 최신 정식 버전 $target 보다 높아 바꾸지 않았습니다: atelier $1"
    say "낮은 버전으로 되돌리려면 버전을 지정하세요:"
    say "  curl -fsSL $RELEASES/latest/download/install.sh | sh -s -- $target"
  fi
}

download() {
  url=$RELEASES/download/v$target/$1
  fetch -L -o "$work/$1" "$url"
  case $? in
    0) ;;
    # curl 은 받은 내용을 파일에 쓰지 못하면 23 으로 끝난다.
    23) die "내려받은 내용을 $dir 에 쓰지 못했습니다. 디스크의 남은 공간을 확인하세요." ;;
    *)
      die "내려받지 못했습니다: $url
네트워크를 확인하고, 버전 $target 이(가) $RELEASES 에 있는지 확인하세요."
      ;;
  esac
}

check_sha256() {
  expected=$(ASSET=$asset awk '
    $2 == ENVIRON["ASSET"] || $2 == "*" ENVIRON["ASSET"] { count++; hash = $1; fields = NF }
    END { if (count == 1 && fields == 2) print hash }' "$work/SHA256SUMS")
  [ -n "$expected" ] || die "SHA256SUMS 에 $asset 의 줄이 정확히 하나 있어야 합니다. 설치하지 않았습니다."
  actual=$($sha256_command <"$work/$asset") || die "sha256 을 계산하지 못했습니다."
  [ "${actual%% *}" = "$expected" ] ||
    die "$asset 의 sha256 이 SHA256SUMS 와 다릅니다. 설치하지 않았습니다."
}

# gh 는 GH_HOST 가 가리키는 서버에서 attestation 을 찾는다.
github_cli() {
  run env GH_HOST=github.com gh "$@" >"$work/gh" 2>&1
}

check_attestation() {
  if ! command -v gh >/dev/null; then
    say "attestation 은 확인하지 않았습니다: \`gh\` 가 없습니다."
  elif ! github_cli attestation verify --help || ! grep -q -e --signer-workflow "$work/gh"; then
    say "attestation 은 확인하지 않았습니다: 이 \`gh\` 로는 확인할 수 없습니다. 실행되지 않거나 필요한 기능이 없는 버전일 수 있습니다."
  elif ! github_cli auth status --hostname github.com; then
    say "attestation 은 확인하지 않았습니다: \`gh\` 의 GitHub 로그인을 확인하지 못했습니다."
  elif github_cli attestation verify "$work/$asset" --repo "$REPO" \
    --signer-workflow "$REPO/.github/workflows/release.yml"; then
    say "attestation 을 확인했습니다."
  else
    cat "$work/gh" >&2
    die "attestation 검증에 실패했거나 GitHub 에 연결하지 못했습니다. 설치하지 않았습니다."
  fi
}

unpack() {
  # $dest 가 도중에 폴더로 바뀌면 `mv` 는 그 안으로 옮긴다. 겹치지 않는 이름이라야 안의 파일을 덮어쓰지 않고,
  # 옮겨진 파일만 골라 지울 수 있다.
  binary=${work##*/.}
  tar -xzOf "$work/$asset" atelier >"$work/$binary" || die "$asset 의 압축을 풀지 못했습니다."
  chmod 755 "$work/$binary" || die "실행 권한을 줄 수 없습니다."
  unpacked=$(version_of "$work/$binary") ||
    die "내려받은 atelier 를 실행할 수 없습니다. 설치하지 않았습니다.
위에 Permission denied 가 있으면 $dir 이(가) 실행을 막는(noexec) 파일 시스템인지 확인하세요."
  [ "$unpacked" = "$target" ] ||
    die "내려받은 atelier 의 버전이 $target 이(가) 아니라 $unpacked 입니다. 설치하지 않았습니다."
}

has_installed_skills() {
  grep -q '"folder":' "$home/.atelier/install.json" 2>/dev/null
}

moved_from_old_plugin() {
  grep -q '"moved":' "$home/.atelier/install.json"
}

keep_what_skills_need() {
  has_installed_skills || return 0
  if run "$work/$binary" plugins --help >/dev/null 2>&1; then
    return
  fi
  if moved_from_old_plugin; then
    advice="먼저 옛 플러그인으로 되돌린 뒤 다시 실행하세요. \`--restore-plugin\` 없이 지우면 규칙과 guard 도 지워지고, 나중에 되돌릴 수 없습니다:
  atelier plugins uninstall --agent claude-code --restore-plugin"
  else
    advice="먼저 지운 뒤 다시 실행하세요:
  atelier plugins uninstall --agent claude-code"
  fi
  die "atelier $target 에는 \`plugins\` 명령이 없어서, 놓은 스킬과 hook 을 갱신하거나 지울 수 없습니다. 바꾸지 않았습니다.
$advice"
}

replace() {
  refuse_directory
  mv -f "$work/$binary" "$dest" || die "$dest 을(를) 바꾸지 못했습니다."
  if [ -d "$dest" ]; then
    rm -f "$dest/$binary"
    refuse_directory
  fi
  after=$(installed_version)
  [ "$after" = "$target" ] ||
    die "설치한 직후 $dest 의 버전이 $target 과(와) 다릅니다(읽은 값: ${after:-없음}). 다른 설치가 끝난 뒤 다시 실행하세요."
}

install_target() {
  say "내려받는 중: atelier $target"
  download "$asset"
  download SHA256SUMS
  check_sha256
  check_attestation
  unpack

  now=$(installed_version)
  if [ -n "$requested" ] && [ "$now" != "$before" ]; then
    die "설치하는 동안 $dest 이(가) 바뀌었습니다. 바꾸지 않았습니다. 다른 설치가 끝난 뒤 다시 실행하세요."
  elif needs_no_change "$now"; then
    say_unchanged "$now"
    return
  fi
  keep_what_skills_need
  replace

  case $now in
    '') say "설치했습니다: atelier $target ($dest)" ;;
    '?') say "버전을 읽을 수 없던 파일을 바꿨습니다: atelier $target ($dest)" ;;
    *) say "바꿨습니다: atelier $now -> $target ($dest)" ;;
  esac
}

update_skills() {
  has_installed_skills || return 0
  say ""
  say "놓은 스킬과 규칙을 맞추는 중입니다."
  run "$dest" plugins update --yes 2>&1 ||
    say "할 일이 남았습니다. 위의 내용을 해결한 뒤 실행하세요: atelier plugins update"
}

report_path() {
  found=$(command -v atelier)
  # shellcheck disable=SC3013 # -ef 는 bash, dash, BusyBox 가 모두 지원한다.
  if [ -n "$found" ] && [ "$found" -ef "$dest" ]; then
    return
  fi
  case ":$PATH:" in
    *":$dir:"* | *":$dir/:"*) ;;
    *) say "PATH 에 $dir 이(가) 없습니다. 셸 설정에 추가하세요: export PATH=\"\$HOME/.local/bin:\$PATH\"" ;;
  esac
  if [ -n "$found" ]; then
    say "PATH 에서 다른 atelier 가 먼저 잡혀 $dest 을(를) 가립니다: $found"
  fi
}

report_old_plugin() {
  say ""
  if report=$("$dest" status 2>/dev/null); then
    say "$report"
  else
    say "옛 플러그인을 확인하지 못했습니다."
    say "atelier 플러그인을 쓰고 있다면 0.68.1 이상으로 갱신한 뒤 최신 atelier 를 설치하세요."
  fi
}

main() {
  [ "$#" -le 1 ] || die "인자는 버전 하나만 받습니다. 예: sh -s -- 1.0.0"
  requested=
  if [ "$#" -eq 1 ]; then
    requested=$1
  fi
  case ${HOME:-} in
    /*) ;;
    *) die "HOME 이 절대 경로가 아닙니다. HOME 을 설정한 뒤 다시 실행하세요." ;;
  esac
  [ -d "$HOME" ] || die "HOME 이 가리키는 폴더가 없습니다: $HOME"
  refuse_root_in_another_home
  home=${HOME%/}
  dir=$home/.local/bin
  dest=$dir/atelier

  detect_asset
  require_commands
  if [ "$#" -eq 1 ] && ! is_release_version "$requested"; then
    die "버전 형식이 잘못됐습니다: '$requested'. 1.0.0 이나 1.0.0-rc.1 처럼 지정하세요. v 와 + 뒤의 값은 붙이지 않습니다."
  fi
  refuse_directory
  before=$(installed_version)

  prepare_work_dir
  if [ -n "$requested" ]; then
    target=$requested
  else
    resolve_latest
  fi
  if needs_no_change "$before"; then
    say_unchanged "$before"
  else
    install_target
  fi
  update_skills
  report_path
  report_old_plugin
}

# 이 줄의 중간에서 잘린 다운로드는 중괄호가 닫히지 않아 실행되지 않는다.
{ main "$@" </dev/null; }
