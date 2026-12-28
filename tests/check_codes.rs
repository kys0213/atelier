use atelier::check::core::engine::Code;
use std::collections::BTreeSet;

const SPEC: &str = include_str!("../spec/concerns/check.md");

/// The rows of the table of codes, as (code, class).
fn written() -> Vec<(&'static str, &'static str)> {
    let (_, section) = SPEC.split_once("\n## 오류 코드\n").unwrap();
    let section = section.split("\n## ").next().unwrap();
    let rows = section.lines().filter(|line| line.starts_with("| `"));
    rows.map(|row| {
        let mut cells = row.split('|').skip(1).map(|cell| cell.trim());
        let mut name = || cells.next().unwrap().trim_matches('`');
        (name(), name())
    })
    .collect()
}

#[test]
fn the_documented_codes_are_those_of_the_program() {
    let rows = written();
    let documented: BTreeSet<_> = rows.iter().copied().collect();
    let codes = Code::ALL.iter();
    let known: BTreeSet<_> = codes.map(|it| (it.name(), it.class().name())).collect();
    assert_eq!(documented, known);
    assert_eq!(rows.len(), documented.len());
    assert_eq!(Code::ALL.len(), known.len());
}
