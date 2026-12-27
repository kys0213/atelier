//! A command and the user who answers it.

use atelier::ade::commands::output::{Ask, Output};

/// Gives the answers in turn, and acts on the world before each.
pub struct Answers<'a> {
    pub given: Vec<&'a str>,
    pub before: &'a dyn Fn(),
}

impl Ask for Answers<'_> {
    fn answer(&mut self) -> Option<String> {
        (self.before)();
        (!self.given.is_empty()).then(|| self.given.remove(0).to_string())
    }
}

pub struct Said {
    pub code: i32,
    pub out: String,
    pub err: String,
}

impl Said {
    pub fn by(command: impl FnOnce(&mut Output) -> i32) -> Self {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = command(&mut Output::new(&mut out, &mut err));
        let text = |bytes| String::from_utf8(bytes).unwrap();
        Said {
            code,
            out: text(out),
            err: text(err),
        }
    }
}

#[track_caller]
pub fn assert_says(said: &Said, code: i32, parts: &[&str]) {
    assert_eq!(said.code, code, "{}{}", said.out, said.err);
    for part in parts {
        let all = said.out.contains(part) || said.err.contains(part);
        assert!(all, "no {part:?} in\n{}{}", said.out, said.err);
    }
}
