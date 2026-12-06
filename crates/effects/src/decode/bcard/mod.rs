//! The decode table: one `const` row per server id (1,314), by family of types, in table order (D60).
//!
//! Each family file holds the rows of a range of types, `x1` then `x2` for each sub-type. A test checks that every
//! server id has exactly one row, at its own position.

mod t001_010;
mod t011_020;
mod t021_030;
mod t031_040;
mod t041_050;
mod t051_060;
mod t061_070;
mod t071_080;
mod t081_090;
mod t091_100;
mod t101_110;
mod t111_120;
mod t121_132;

use crate::action::TriggerEvent;
use crate::condition::Condition;
use crate::model::{Evidence, Stacking, Verification};
use crate::raw::{BCardId, ServerId, Sign};

use super::row::{Also, Field, Meaning, Row, When};

/// What the family files use.
mod prelude {
    pub(super) use super::r;
    pub(super) use crate::action::{
        Action as A, Bar, Basis, BossScript, Cleanse as Cl, ExtraHit, MonsterHook, Movement, Party as P, Pool, Reflect,
        RunePower, SpecialId as Sp, Summon, TriggerEvent as E,
    };
    pub(super) use crate::bucket::Bucket as B;
    pub(super) use crate::condition::Condition as C;
    pub(super) use crate::decode::row::{Field as F, Meaning, Row};
    pub(super) use crate::model::{Inert, Op, Stacking as St};
    pub(super) use crate::raw::Sign::{X1, X2};
    pub(super) use crate::stat_id::StatId as S;
    pub(super) use crate::state::StateFlag as F2;
}

/// A row with the defaults: held, the row's own party, no condition, stacking by kind (stats and buckets add, states
/// are set, the rest per source), assumed.
const fn r(kind: u8, sub: u8, sign: Sign, format: u8, meaning: Meaning, first: Field, second: Field) -> Row {
    let Some(bcard) = BCardId::new(kind, sub) else {
        panic!("a row outside the client's table");
    };
    let stacking = match meaning {
        Meaning::Stat(..) | Meaning::Damage(..) => Stacking::Sum,
        Meaning::State(_) => Stacking::Max,
        Meaning::Proc(_) | Meaning::Special(_) | Meaning::Inert(_) => Stacking::UniquePerSource,
    };
    Row {
        id: ServerId::new(bcard, sign),
        format,
        meaning,
        first,
        second,
        when: When::Held,
        party_by_cast: false,
        condition: Condition::None,
        stacking,
        status: Verification::Assumed,
        also: None,
    }
}

impl Row {
    /// Acts as the container says.
    const fn by_container(mut self) -> Self {
        self.when = When::ByContainer;
        self
    }

    /// An aura with its own cadence (`When::Aura`).
    const fn aura(mut self) -> Self {
        self.when = When::Aura;
        self
    }

    /// Acts on an event, whatever the container.
    const fn on(mut self, event: TriggerEvent) -> Self {
        self.when = When::Trigger(event);
        self
    }

    /// The action's party comes from the slot's cast type.
    const fn by_cast(mut self) -> Self {
        self.party_by_cast = true;
        self
    }

    /// Counts only under a condition.
    const fn cond(mut self, condition: Condition) -> Self {
        self.condition = condition;
        self
    }

    /// Stacks otherwise than its kind's default.
    const fn stack(mut self, stacking: Stacking) -> Self {
        self.stacking = stacking;
        self
    }

    /// A second effect of the same slot.
    const fn also(mut self, meaning: Meaning, first: Field, second: Field, condition: Condition) -> Self {
        self.also = Some(Also {
            meaning,
            first,
            second,
            condition,
        });
        self
    }

    /// Verified: the reference server's behaviour, right by its audit or fixed after it.
    const fn ok(mut self) -> Self {
        self.status = Verification::Verified(Evidence::ReferenceServer);
        self
    }

    /// Verified: the owner's decision.
    const fn owner(mut self) -> Self {
        self.status = Verification::Verified(Evidence::Owner);
        self
    }

    /// Verified: the community damage calculator's answers (`evidence/combat/`, phase 5 D94).
    const fn calc(mut self) -> Self {
        self.status = Verification::Verified(Evidence::Calculator);
        self
    }

    /// No source says what it does.
    const fn unknown(mut self) -> Self {
        self.status = Verification::Unknown;
        self
    }
}

/// The families: first type and rows.
static FAMILIES: [(u8, &[Row]); 13] = [
    (1, &t001_010::ROWS),
    (11, &t011_020::ROWS),
    (21, &t021_030::ROWS),
    (31, &t031_040::ROWS),
    (41, &t041_050::ROWS),
    (51, &t051_060::ROWS),
    (61, &t061_070::ROWS),
    (71, &t071_080::ROWS),
    (81, &t081_090::ROWS),
    (91, &t091_100::ROWS),
    (101, &t101_110::ROWS),
    (111, &t111_120::ROWS),
    (121, &t121_132::ROWS),
];

/// The row of a server id.
pub(crate) fn row(id: ServerId) -> &'static Row {
    let kind = id.bcard().kind();
    let (first, rows) = FAMILIES
        .iter()
        .rev()
        .find(|(first, _)| *first <= kind)
        .copied()
        .unwrap_or(FAMILIES[0]);
    let start = BCardId::new(first, 1).map_or(0, |bcard| ServerId::new(bcard, Sign::X1).index());
    &rows[id.index() - start]
}
