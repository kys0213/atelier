use crate::config::core::checks::advice_on_skipped;
use crate::config::core::key::Job;

/// The hint about a failure of a whole job that has nothing to look at in the
/// settings.
pub fn hint_without_units(code: &str, job: Job) -> String {
    match code {
        "items_unclaimed" => format!(
            "대기 건이 남아 있지만 볼 저장소가 설정에 없습니다. 저장소를 다시 넣고 `atelier check run {}`를 실행하세요",
            job.name()
        ),
        _ => hint(code, job, ""),
    }
}

/// What the user can do about a failure.
pub fn hint(code: &str, job: Job, unit: &str) -> String {
    let text = match code {
        "path_unusable" => "PATH에 `/usr/bin` 같은 절대 경로를 넣으세요",
        "gh_not_found" => {
            "`gh`를 찾을 수 없거나 실행할 수 없습니다. 설치했으면 `atelier config set paths.gh <절대 경로>`로 정하세요"
        }
        "timeout" => "`gh`가 제한 시간 안에 끝나지 않았습니다. 다음 실행에서 다시 읽습니다",
        "output_too_large" => "`gh`의 출력이 너무 커서 끝까지 읽지 않았습니다",
        "auth" => "`gh auth login`으로 로그인하세요",
        "repo_not_found" => "저장소 이름과 `gh`에 로그인한 계정의 권한을 확인하세요",
        "gh_incompatible" => "`gh`를 업데이트하세요",
        "network" => "GitHub에 연결하지 못했습니다. 다음 실행에서 다시 읽습니다",
        "rate_limited" => "GitHub의 요청 한도를 넘었습니다. 다음 실행에서 다시 읽습니다",
        "server_error" => "GitHub이 오류로 답했습니다. 다음 실행에서 다시 읽습니다",
        "forbidden" => "`gh` 토큰의 권한과 조직의 SAML 승인을 확인하세요",
        "issues_disabled" => "저장소의 이슈 기능이 꺼져 있습니다. 켜거나 설정의 repos에서 빼세요",
        "unexpected_format" => {
            "`gh`의 답이 예상과 다릅니다. 저장소 이름이 바뀌었는지 확인하고, 그대로이면 `gh`를 업데이트하세요"
        }
        "too_many_issues" => {
            return format!(
                "열린 이슈가 1,000건을 넘는 저장소는 1.0에서는 지원하지 않습니다. 점검 목록에서 빼기 전에 대기 건을 먼저 처리하세요. 빼면 다음 실행이 대기 건의 기록도 지웁니다. 빼려면 `atelier config set repos $(atelier config get repos | grep -vixF '{unit}')`를, 저장소가 이것 하나뿐이면 `atelier config set repos --unset`을 실행하세요"
            )
        }
        "internal_error" => "atelier의 결함입니다. `atelier --version`에 나오는 버전과 표준 오류에 나온 소스의 위치만 https://github.com/kys0213/atelier/issues 에 적어 주세요. 누구나 볼 수 있으니 저장소 이름과 이슈의 글은 적지 마세요",
        "budget_exhausted" => "시간이 모자라 읽지 못했습니다. 다시 실행하면 이어서 읽습니다",
        "baseline_required" => {
            return format!(
                "`atelier check baseline {}`로 지금 있는 것을 확인한 것으로 표시하세요",
                job.name()
            )
        }
        "round_unfinished" => {
            return format!(
                "실행이 10분 안에 끝나지 않았습니다. `atelier check run {}`를 직접 실행해 끝나는지 확인하세요",
                job.name()
            )
        }
        "ledger_unreadable" => {
            return format!(
                "처리 기록을 읽을 수 없습니다. `atelier check preview {}`가 알려 주는 원인을 확인하세요",
                job.name()
            )
        }
        "check_unknown" => return advice_on_skipped(job),
        "items_unclaimed" => {
            return format!(
                "대기 건을 아무도 가져가지 않습니다. `atelier check due {}`를 부르는 자동화가 도는지 확인하세요. 직접 실행하면 건을 받아 갑니다",
                job.name()
            )
        }
        _ => "원인을 구분하지 못했습니다. `gh issue list --repo github.com/<owner/repo>`를 직접 실행해 확인하세요",
    };
    text.to_string()
}
