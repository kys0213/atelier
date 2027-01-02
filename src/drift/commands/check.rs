use crate::drift::commands::{require_source, scope_installed, DriftDeps};
use crate::drift::core::types::{
    scan_markers, template_policy_rule_rel, ArtifactContent, ArtifactStatus, CheckFinding,
    CheckReport, DriftPaths, CLAUDE_MD_CHECK, POLICY_RULES, TEMPLATE_CLAUDE_MD_REL,
};

pub fn run(deps: &DriftDeps, paths: &DriftPaths) -> Result<CheckReport, String> {
    require_source(deps, paths, TEMPLATE_CLAUDE_MD_REL)?;
    for name in POLICY_RULES {
        require_source(deps, paths, &template_policy_rule_rel(name))?;
    }

    let mut findings = vec![check_claude_md(deps, paths)?];
    findings.extend(check_user_rules(deps, paths)?);
    Ok(CheckReport { findings })
}

/// A set of copies installed together: once any is there, a missing one is a
/// file a newer plugin version added.
fn check_user_rules(deps: &DriftDeps, paths: &DriftPaths) -> Result<Vec<CheckFinding>, String> {
    let copies: Vec<String> = POLICY_RULES
        .iter()
        .map(|name| paths.user_rule_copy(name))
        .collect();
    let absent = if scope_installed(deps, &copies) {
        ArtifactStatus::New
    } else {
        ArtifactStatus::NotInstalled
    };
    POLICY_RULES
        .iter()
        .zip(&copies)
        .map(|(name, copy)| check_user_rule(deps, paths, name, copy, absent))
        .collect()
}

fn finding(name: &str, status: ArtifactStatus, detail: Option<&str>) -> CheckFinding {
    CheckFinding {
        name: name.to_string(),
        status,
        detail: detail.map(|d| d.to_string()),
    }
}

fn check_claude_md(deps: &DriftDeps, paths: &DriftPaths) -> Result<CheckFinding, String> {
    let user_path = paths.claude_md.as_str();
    if !deps.fs.exists(user_path) {
        return Ok(finding(
            CLAUDE_MD_CHECK,
            ArtifactStatus::NotInstalled,
            Some(user_path),
        ));
    }
    let content = match deps.fs.read(user_path)? {
        ArtifactContent::NonUtf8 => {
            return Ok(finding(
                CLAUDE_MD_CHECK,
                ArtifactStatus::Drifted,
                Some("not valid UTF-8"),
            ))
        }
        ArtifactContent::Utf8(content) => content,
    };
    let lines: Vec<&str> = content.lines().collect();
    let scan = scan_markers(&lines);
    match (scan.begin, scan.end) {
        (None, None) => Ok(finding(
            CLAUDE_MD_CHECK,
            ArtifactStatus::NotInstalled,
            Some(user_path),
        )),
        (None, Some(_)) => Ok(finding(
            CLAUDE_MD_CHECK,
            ArtifactStatus::Drifted,
            Some("begin marker missing"),
        )),
        (Some(_), None) => Ok(finding(
            CLAUDE_MD_CHECK,
            ArtifactStatus::Drifted,
            Some("end marker missing"),
        )),
        (Some(begin), Some(end)) => {
            // The template carries both markers, so the inclusive marker range
            // compares against the whole template. `lines()` strips `\r`, so a
            // CRLF block with the template's content is OK here even though
            // sync refuses to rewrite it.
            let template = paths.source.read(deps.fs, TEMPLATE_CLAUDE_MD_REL)?;
            let intact = scan.begin_count == 1
                && scan.end_count == 1
                && begin < end
                && lines[begin..=end].iter().copied().eq(template.lines());
            if intact {
                Ok(finding(CLAUDE_MD_CHECK, ArtifactStatus::Ok, None))
            } else {
                Ok(finding(
                    CLAUDE_MD_CHECK,
                    ArtifactStatus::Drifted,
                    Some(user_path),
                ))
            }
        }
    }
}

fn check_user_rule(
    deps: &DriftDeps,
    paths: &DriftPaths,
    rule: &str,
    copy_path: &str,
    absent: ArtifactStatus,
) -> Result<CheckFinding, String> {
    let name = &format!("user-rules/{rule}");
    if !deps.fs.exists(copy_path) {
        return Ok(finding(name, absent, Some(copy_path)));
    }
    let copy = match deps.fs.read(copy_path)? {
        ArtifactContent::NonUtf8 => {
            return Ok(finding(
                name,
                ArtifactStatus::Drifted,
                Some("not valid UTF-8"),
            ))
        }
        ArtifactContent::Utf8(copy) => copy,
    };
    let original = paths
        .source
        .read(deps.fs, &template_policy_rule_rel(rule))?;
    if copy == original {
        Ok(finding(name, ArtifactStatus::Ok, None))
    } else {
        Ok(finding(name, ArtifactStatus::Drifted, Some(copy_path)))
    }
}
