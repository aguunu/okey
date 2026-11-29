//! What the player is optimising for.
//!
//! Every goal is expressed as a utility of the final score, so any policy or
//! solver maximises the expected utility `E[goal.utility(final_score)]`:
//!
//! - `AverageScore`: utility = score, i.e. maximise the mean score.
//! - `ReachTarget`: utility = 1 if score >= target else 0, i.e. maximise
//!   P(score >= target). The default target is 400 (Golden chest).
//! - `ChestValue`: utility = value of the chest the score earns, using values
//!   the user assigns to each tier.

use std::fmt;

pub const SILVER_THRESHOLD: u32 = 300;
pub const GOLD_THRESHOLD: u32 = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Chest {
    Bronze,
    Silver,
    Gold,
}

impl Chest {
    pub fn for_score(score: u32) -> Chest {
        if score >= GOLD_THRESHOLD {
            Chest::Gold
        } else if score >= SILVER_THRESHOLD {
            Chest::Silver
        } else {
            Chest::Bronze
        }
    }
}

/// User-assigned worth of each chest tier, in any unit (Yang, "gold
/// equivalents", ...). Only the ratios between tiers matter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChestValues {
    pub bronze: f64,
    pub silver: f64,
    pub gold: f64,
}

impl ChestValues {
    pub fn value(&self, chest: Chest) -> f64 {
        match chest {
            Chest::Bronze => self.bronze,
            Chest::Silver => self.silver,
            Chest::Gold => self.gold,
        }
    }
}

impl Default for ChestValues {
    /// Placeholder ratios; users should pass their own market values.
    fn default() -> Self {
        ChestValues { bronze: 1.0, silver: 3.0, gold: 10.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goal {
    AverageScore,
    ReachTarget { target: u32 },
    ChestValue(ChestValues),
}

impl Goal {
    pub fn utility(&self, score: u32) -> f64 {
        match self {
            Goal::AverageScore => score as f64,
            Goal::ReachTarget { target } => f64::from(u8::from(score >= *target)),
            Goal::ChestValue(values) => values.value(Chest::for_score(score)),
        }
    }

    /// Short label for the expected utility, used as a table header.
    pub fn metric_label(&self) -> String {
        match self {
            Goal::AverageScore => "E[score]".to_string(),
            Goal::ReachTarget { target } => format!("P(>={target})"),
            Goal::ChestValue(_) => "E[chest value]".to_string(),
        }
    }
}

impl fmt::Display for Goal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Goal::AverageScore => write!(f, "highest average score"),
            Goal::ReachTarget { target } => write!(f, "highest chance of reaching {target}"),
            Goal::ChestValue(v) => {
                write!(f, "highest expected chest value (bronze={}, silver={}, gold={})", v.bronze, v.silver, v.gold)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chest_thresholds() {
        assert_eq!(Chest::for_score(0), Chest::Bronze);
        assert_eq!(Chest::for_score(299), Chest::Bronze);
        assert_eq!(Chest::for_score(300), Chest::Silver);
        assert_eq!(Chest::for_score(399), Chest::Silver);
        assert_eq!(Chest::for_score(400), Chest::Gold);
    }

    #[test]
    fn utilities() {
        assert_eq!(Goal::AverageScore.utility(370), 370.0);
        let reach = Goal::ReachTarget { target: 400 };
        assert_eq!(reach.utility(390), 0.0);
        assert_eq!(reach.utility(400), 1.0);
        let chest = Goal::ChestValue(ChestValues { bronze: 1.0, silver: 2.0, gold: 5.0 });
        assert_eq!(chest.utility(250), 1.0);
        assert_eq!(chest.utility(350), 2.0);
        assert_eq!(chest.utility(450), 5.0);
    }
}
