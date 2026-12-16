//! A deployment is a sequence. Unlocking is independently spendable even
//! when the player buys no squad of that type in the same round.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AtomicKind {
    PickCard,
    UnlockUnit,
    BuyPlace,
    Tech,
    Upgrade,
    Sell,
    EquipItem,
    TowerBuff,
    Device,
    Spell,
    Move,
    EndTurn,
}

/// Each backend owns its operation parameters and pricing. Ending a turn
/// is explicit even for a player who saves all supply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step<A> {
    Act(A),
    EndTurn,
}

pub trait DeploymentPlan: Sized {
    type Action;
    fn after(&self, step: &Step<Self::Action>) -> Result<Self, String>;

    /// Lazily filter proposals. The caller may rank or batch them without
    /// materializing the Cartesian product of complete deployment plans.
    fn legal<'a>(
        &'a self,
        proposals: impl IntoIterator<Item = Step<Self::Action>> + 'a,
    ) -> impl Iterator<Item = (Step<Self::Action>, Self)> + 'a
    where
        Self::Action: 'a,
    {
        proposals
            .into_iter()
            .filter_map(|step| self.after(&step).ok().map(|next| (step, next)))
    }
}
