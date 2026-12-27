# absolute-path.sh — PATH 에 절대 경로 항목만 남긴다. 다른 스크립트가 source 로 읽는다.
# 상대 경로와 빈 항목은 현재 폴더에서 명령을 찾게 하므로, 외부 명령을 하나라도 찾기 전에 부른다.

# 남는 항목이 없으면 PATH 를 그대로 두고 1 을 돌려준다. 빈 PATH 도 현재 폴더로 읽힌다.
keep_absolute_path_entries() {
  local rest="${PATH-}:" entry kept=""
  while [ -n "$rest" ]; do
    entry="${rest%%:*}"
    rest="${rest#*:}"
    case "$entry" in
      /*) kept="${kept:+$kept:}$entry" ;;
    esac
  done
  [ -n "$kept" ] || return 1
  export PATH="$kept"
}
