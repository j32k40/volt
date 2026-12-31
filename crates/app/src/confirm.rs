//! Seconde validation des commandes qui font perdre du travail.

use crate::engine::Action;
use std::time::{Duration, Instant};

/// Au-dessous, c'est le second clic d'un double-clic, ou une touche qui rebondit.
const TOO_SOON: Duration = Duration::from_millis(600);

/// Commande que l'utilisateur doit valider une seconde fois.
pub struct Pending {
    pub action: Action,
    since: Instant,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// Autre commande : il faut d'abord poser la question.
    Ask,
    /// Trop tôt pour être une réponse à la question.
    Ignore,
    Confirmed,
}

impl Pending {
    pub fn new(action: Action, now: Instant) -> Self {
        Self { action, since: now }
    }
}

pub fn answer(pending: Option<&Pending>, action: &Action, now: Instant) -> Answer {
    match pending {
        Some(p) if p.action == *action => {
            if now.duration_since(p.since) < TOO_SOON {
                Answer::Ignore
            } else {
                Answer::Confirmed
            }
        }
        _ => Answer::Ask,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use volt_core::commands::SystemCommand;

    #[test]
    fn a_double_click_does_not_restart_the_computer() {
        let start = Instant::now();
        let restart = Action::System(SystemCommand::Restart);
        let after = |ms| start + Duration::from_millis(ms);
        assert_eq!(answer(None, &restart, start), Answer::Ask);
        let asked = Pending::new(restart.clone(), start);
        assert_eq!(answer(Some(&asked), &restart, after(500)), Answer::Ignore);
        assert_eq!(
            answer(Some(&asked), &restart, after(700)),
            Answer::Confirmed
        );
        let other = Action::System(SystemCommand::ShutDown);
        assert_eq!(answer(Some(&asked), &other, after(700)), Answer::Ask);
    }
}
