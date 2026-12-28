use crate::config::core::key::Job;
use crate::sources::orca::{Precheck, PRECHECK_TIMEOUT_SECONDS};

/// What an automation is registered with.
pub struct Texts {
    pub name: &'static str,
    pub schedule: &'static str,
    /// How often the schedule comes up in a day.
    pub runs_per_day: u32,
    pub prompt: &'static str,
    pub precheck: &'static str,
    /// The last line of the prompt.
    pub mark: &'static str,
}

const INTAKE: Texts = Texts {
    name: "atelier/intake",
    schedule: "*/10 * * * *",
    runs_per_day: 144,
    prompt: r#""$HOME/.local/bin/atelier" check guide intake 를 실행하고, 나온 절차대로 처리하세요.
명령을 실행할 수 없으면 다른 일을 하지 말고 이유를 주인에게 알리세요.
[atelier:intake]"#,
    precheck: r#""$HOME/.local/bin/atelier" check run intake"#,
    mark: "[atelier:intake]",
};

const HEALTH: Texts = Texts {
    name: "atelier/health",
<<<<<<< HEAD
    schedule: "0 * * * *",
    runs_per_day: 24,
=======
    schedule: "5 * * * *",
>>>>>>> feat/ade-core
    prompt: r#""$HOME/.local/bin/atelier" check guide health 를 실행하고, 나온 절차대로 처리하세요.
명령이 없거나 실패하면 자동화 점검이 멈춘 것입니다. 종료 코드와 오류를 주인에게 알리고,
다시 설치하는 명령을 함께 적으세요: curl -fsSL https://github.com/kys0213/atelier/releases/latest/download/install.sh | sh
직접 설치하거나 설정을 고치지 마세요.
[atelier:health]"#,
    precheck: r#"A="$HOME/.local/bin/atelier"; "$A" check run health --wake-on-failure; c=$?; case $c in 0|1|3|4|5) exit $c;; esac; S="$HOME/.atelier/wake/cli"; mkdir -p "${S%/*}"; touch "$S.now"; [ -n "$(find "$S" -mmin -50 ! -newer "$S.now" 2>/dev/null)" ] && exit $c; touch "$S"; exit 0"#,
    mark: "[atelier:health]",
};

pub fn texts(job: Job) -> &'static Texts {
    match job {
        Job::Intake => &INTAKE,
        Job::Health => &HEALTH,
    }
}

pub fn is_marked(prompt: &str, job: Job) -> bool {
    prompt.trim_end().lines().next_back() == Some(texts(job).mark)
}

/// How a stored text differs from the one that was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Difference {
    Same,
    /// In a way that keeps its meaning.
    Tolerated,
    Changed,
}

impl Difference {
    fn between(sent: &str, stored: &str, tidy: fn(&str) -> String) -> Self {
        if sent == stored {
            Difference::Same
        } else if tidy(sent) == tidy(stored) {
            Difference::Tolerated
        } else {
            Difference::Changed
        }
    }
}

impl Texts {
    pub fn prompt_difference(&self, stored: &str) -> Difference {
        let tidy = |text: &str| text.replace("\r\n", "\n").trim_end().to_string();
        Difference::between(self.prompt, stored, tidy)
    }

    pub fn precheck_difference(&self, stored: Option<&Precheck>) -> Difference {
        let in_time = |stored: &&Precheck| stored.timeout_seconds == PRECHECK_TIMEOUT_SECONDS;
        let Some(stored) = stored.filter(in_time) else {
            return Difference::Changed;
        };
        let tidy = |text: &str| text.trim_end().to_string();
        Difference::between(self.precheck, &stored.command, tidy)
    }
}
