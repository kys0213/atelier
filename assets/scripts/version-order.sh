# shellcheck shell=sh
# version-order.sh — SemVer 우선순위 비교. sh 와 bash 스크립트가 `.` 이나 source 로 읽는다.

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

# version_order 와 같고, 앞의 `v` 하나를 떼고 비교한다.
compare_versions() {
  version_order "${1#v}" "${2#v}"
}
