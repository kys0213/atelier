use atelier::assets::{content, Asset, ASSETS};

/// Skills whose subject is Claude Code itself.
const CLAUDE_CODE_SKILLS: [&str; 2] = ["skills/orchestrator/", "skills/agent-design-principles/"];

fn shared_skill_texts() -> impl Iterator<Item = &'static Asset> {
    ASSETS.iter().filter(|asset| {
        asset.path.starts_with("skills/")
            && asset.path.ends_with(".md")
            && !CLAUDE_CODE_SKILLS
                .iter()
                .any(|skill| asset.path.starts_with(skill))
    })
}

fn body(text: &str) -> &str {
    text.strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
        .map_or(text, |(_, body)| body)
}

#[test]
fn ask_for_actions_and_not_for_tools_of_claude_code() {
    let mut found = Vec::new();
    for asset in shared_skill_texts() {
        for name in [
            "AskUserQuestion",
            "CLAUDE_PLUGIN_ROOT",
            "ExitPlanMode",
            "SendMessage",
            "ToolSearch",
            "Glob",
            "Write 한다",
            "Write 는",
        ] {
            if body(asset.content).contains(name) {
                found.push(format!("{}: {name}", asset.path));
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn communicate_has_the_files_its_report_steps_name() {
    let folder = "skills/communicate";
    let steps = content("skills/communicate/references/html-report.md").unwrap();
    for file in [
        "assets/report-template.html",
        "assets/report-template-change.html",
        "scripts/render-report.mjs",
    ] {
        assert!(steps.contains(file), "{file}");
        assert!(content(&format!("{folder}/{file}")).is_some(), "{file}");
    }
}
