use crate::config::core::key::{Job, Key};
use crate::sources::orca::Bot;

/// The bots that Orca lists.
#[derive(Clone, Copy)]
pub struct Bots<'a>(pub &'a [Bot]);

/// Why the ID or the name that the user gave does not lead to a bot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotFound {
    Unknown,
    /// More than one has the name.
    Ambiguous,
    /// It is on another computer, where Orca does not run these automations.
    Elsewhere,
    /// Its ID cannot be an argument or a value of the settings.
    Unusable,
}

impl<'a> Bots<'a> {
    /// The bots that can get an automation.
    pub fn usable(self) -> Vec<&'a Bot> {
        self.here().filter(|bot| is_usable(bot)).collect()
    }

    fn here(self) -> impl Iterator<Item = &'a Bot> {
        self.0.iter().filter(|bot| bot.server.is_none())
    }

    /// Looks for an ID first, as Orca does.
    pub fn find(self, given: &str) -> Result<&'a Bot, NotFound> {
        let mut named = self.here().filter(|bot| bot.name == given);
        let bot = match self.here().find(|bot| bot.id == given) {
            Some(bot) => bot,
            None => match (named.next(), named.next()) {
                (Some(bot), None) => bot,
                (Some(_), Some(_)) => return Err(NotFound::Ambiguous),
                (None, _) => return Err(self.why_missing(given)),
            },
        };
        is_usable(bot).then_some(bot).ok_or(NotFound::Unusable)
    }

    fn why_missing(self, given: &str) -> NotFound {
        let mut all = self.0.iter();
        if all.any(|bot| bot.id == given || bot.name == given) {
            NotFound::Elsewhere
        } else {
            NotFound::Unknown
        }
    }

    /// The bot that needs no question. One that is in the settings but not in
    /// the list is not replaced by another.
    pub fn settled(self, requested: Option<&'a Bot>, configured: Option<&str>) -> Option<&'a Bot> {
        let only = || {
            let mut here = self.here();
            here.next().filter(|_| here.next().is_none())
        };
        requested.or_else(|| {
            let bot = match configured {
                Some(id) => self.here().find(|bot| bot.id == id),
                None => only(),
            };
            bot.filter(|bot| is_usable(bot))
        })
    }
}

fn is_usable(bot: &Bot) -> bool {
    let id = std::slice::from_ref(&bot.id);
    Key::Bot(Job::Intake).validate(id).is_ok()
}
