use std::io::{self, Write};
use std::panic::set_hook;
use std::path::{Component, Path, PathBuf};

/// From now on a panic in this process tells only where it happened. Its
/// message can hold text that other people wrote.
pub fn hide_panic_messages() {
    set_hook(Box::new(|panic| {
        if let Some(place) = panic.location() {
            let file = without_home_of_source(Path::new(place.file()));
            let place = format!("{}:{}", file.display(), place.line());
            let _ = writeln!(io::stderr(), "오류 위치: {place}");
        }
    }));
}

/// The compiler writes the files of a dependency with the folder that the
/// builder keeps them in. What is left begins with the name of the crate.
fn without_home_of_source(file: &Path) -> PathBuf {
    if file.is_relative() {
        return file.to_path_buf();
    }
    let parts: Vec<_> = file.components().collect();
    let source = parts.iter().rposition(|part| part.as_os_str() == "src");
    let kept = parts[source.unwrap_or(parts.len()) - 1..].iter();
    kept.filter(|part| matches!(part, Component::Normal(_)))
        .collect()
}
