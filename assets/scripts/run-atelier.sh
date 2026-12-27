#!/bin/sh
# run-atelier.sh — PATH 의 절대 경로 항목에서만 atelier 를 찾아, 받은 인자 그대로 실행한다.
# 실행하지 못하면 0이 아닌 코드로 끝난다.

# `.` 으로 읽지 못하면 sh 는 셸마다 다른 코드로 바로 끝난다. subshell 에서 먼저 읽어 127 로 맞춘다.
ABSOLUTE_PATH="${0%/*}/absolute-path.sh"
# shellcheck source=SCRIPTDIR/absolute-path.sh
(. "$ABSOLUTE_PATH") || exit 127
# shellcheck source=SCRIPTDIR/absolute-path.sh
. "$ABSOLUTE_PATH"
keep_absolute_path_entries || exit 127
exec atelier "$@"
