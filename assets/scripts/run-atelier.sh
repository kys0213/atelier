#!/bin/bash
# run-atelier.sh — PATH 의 절대 경로 항목에서만 atelier 를 찾아, 받은 인자 그대로 실행한다.
source "${BASH_SOURCE[0]%/*}/absolute-path.sh" || exit 127
keep_absolute_path_entries || exit 127
exec atelier "$@"
