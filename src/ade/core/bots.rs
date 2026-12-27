use crate::config::core::key::{Job, Key};
use crate::sources::orca::Bot;

/// The bots that Orca lists.
#[derive(Clone, Copy)]
pub struct Bots<'a>(pub &'a [Bot]);

/// Why a name does not lead to a bot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotNamed {
    Unknown,
    Ambiguous,
    Unusable,
}

impl<'a> Bots<'a> {
    /// The bots that can be told to Orca by their names.
    pub fn usable(self) -> Vec<&'a Bot> {
        let bots = self.0.iter();
        bots.filter(|bot| self.named(&bot.name).is_ok()).collect()
    }

    pub fn named(self, name: &str) -> Result<&'a Bot, NotNamed> {
        let mut found = self.0.iter().filter(|bot| bot.name == name);
        match (found.next(), found.next()) {
            (None, _) => Err(NotNamed::Unknown),
            (Some(_), Some(_)) => Err(NotNamed::Ambiguous),
            (Some(bot), None) if is_usable(bot) => Ok(bot),
            (Some(_), None) => Err(NotNamed::Unusable),
        }
    }

    /// The bot that needs no question. One that is in the settings but not in
    /// the list is not replaced by another.
    pub fn settled(self, requested: Option<&'a Bot>, configured: Option<&str>) -> Option<&'a Bot> {
        requested.or_else(|| match (configured, self.0) {
            (Some(id), _) => self.usable().into_iter().find(|bot| bot.id == id),
            (None, [only]) => Some(only).filter(|bot| is_usable(bot)),
            (None, _) => None,
        })
    }
}

fn is_usable(bot: &Bot) -> bool {
    let id = std::slice::from_ref(&bot.id);
    !bot.name.is_empty() && !bot.name.starts_with('-') && Key::Bot(Job::Intake).validate(id).is_ok()
}
