//! The families' part of the realm's contract (task 8.5, D163, D164; `docs/spec/families/families.md`,
//! `docs/spec/families/warehouse.md`): what the families system asks the realm ([`FamiliesRequest`]), what the realm
//! answers ([`FamiliesAnswer`]), the durable operations it reserves ([`FamilyOp`]) and the rows they write
//! ([`FamilyWrite`]).
//!
//! The realm holds every family and decides every change of one; the shard checks what is its own (the player's gold,
//! items, party, level, its content's numbers) and sends the content's limits with each request, since the realm reads
//! no content. Wall-clock times are microseconds since the Unix epoch, given by the shard (`Ctx::wall_now`): the realm
//! has no clock (`AGENTS.md` §1.6).

pub use crate::families::MAX_STACK;
use crate::wire::{wire_enum, wire_struct};
use ids::{ChannelId, CharacterId, FamilyId, ItemInstanceId};

/// A wall-clock time: microseconds since the Unix epoch.
pub type Wall = i64;

/// A member's rank (`FamilyAuthority`: the client's codes).
///
/// Source: reference servers, the family authority enum (Head 0, Deputy 1, Keeper 2, Member 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Authority {
    /// The head: one per family.
    Head,
    /// A deputy (two at most, `families.toml`).
    Deputy,
    /// A keeper.
    Keeper,
    /// A member.
    Member,
}

impl Authority {
    /// The client's code.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Head => 0,
            Self::Deputy => 1,
            Self::Keeper => 2,
            Self::Member => 3,
        }
    }

    /// The rank of a code.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0 => Self::Head,
            1 => Self::Deputy,
            2 => Self::Keeper,
            3 => Self::Member,
            _ => return None,
        })
    }

    /// Its name in English (the `gidx` and `c_info` family tag, the history).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Head => "Head",
            Self::Deputy => "Deputy",
            Self::Keeper => "Keeper",
            Self::Member => "Member",
        }
    }

    /// Whether it holds every right (the head and the deputies: research 2 §1.5).
    #[must_use]
    pub const fn is_manager(self) -> bool {
        matches!(self, Self::Head | Self::Deputy)
    }
}

wire_enum!(Authority {
    0 => Head {},
    1 => Deputy {},
    2 => Keeper {},
    3 => Member {},
});

/// The rights keepers and members hold (`fauth`): the warehouse rights are 0 none, 1 put, 2 put and withdraw.
///
/// Source: reference servers, the family settings (`FamilyActionType`, `FamilyWarehouseAuthorityType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FamilyRights {
    /// Keepers may invite.
    pub keeper_invite: bool,
    /// Keepers may set the notice.
    pub keeper_notice: bool,
    /// Keepers may shout.
    pub keeper_shout: bool,
    /// Keepers may read the warehouse history.
    pub keeper_history: bool,
    /// Keepers' warehouse right.
    pub keeper_warehouse: u8,
    /// Members may read the warehouse history.
    pub member_history: bool,
    /// Members' warehouse right.
    pub member_warehouse: u8,
}

impl Default for FamilyRights {
    /// A new family's: keepers may invite, set the notice, shout, read the history and put; members read the history
    /// only (ours: no source gives a new family's rights, `docs/spec/families/families.md` open question).
    fn default() -> Self {
        Self {
            keeper_invite: true,
            keeper_notice: true,
            keeper_shout: true,
            keeper_history: true,
            keeper_warehouse: WAREHOUSE_PUT,
            member_history: true,
            member_warehouse: WAREHOUSE_NONE,
        }
    }
}

wire_struct!(FamilyRights {
    keeper_invite,
    keeper_notice,
    keeper_shout,
    keeper_history,
    keeper_warehouse,
    member_history,
    member_warehouse,
});

/// No warehouse right.
pub const WAREHOUSE_NONE: u8 = 0;
/// The right to open the warehouse and put items in.
pub const WAREHOUSE_PUT: u8 = 1;
/// The right to put and withdraw.
pub const WAREHOUSE_WITHDRAW: u8 = 2;

impl FamilyRights {
    /// Whether `authority` may invite.
    #[must_use]
    pub const fn may_invite(&self, authority: Authority) -> bool {
        match authority {
            Authority::Head | Authority::Deputy => true,
            Authority::Keeper => self.keeper_invite,
            Authority::Member => false,
        }
    }

    /// Whether `authority` may set the notice.
    #[must_use]
    pub const fn may_notice(&self, authority: Authority) -> bool {
        match authority {
            Authority::Head | Authority::Deputy => true,
            Authority::Keeper => self.keeper_notice,
            Authority::Member => false,
        }
    }

    /// Whether `authority` may shout.
    #[must_use]
    pub const fn may_shout(&self, authority: Authority) -> bool {
        match authority {
            Authority::Head | Authority::Deputy => true,
            Authority::Keeper => self.keeper_shout,
            Authority::Member => false,
        }
    }

    /// Whether `authority` may read the warehouse history.
    #[must_use]
    pub const fn may_read_history(&self, authority: Authority) -> bool {
        match authority {
            Authority::Head | Authority::Deputy => true,
            Authority::Keeper => self.keeper_history,
            Authority::Member => self.member_history,
        }
    }

    /// The warehouse right of `authority`.
    #[must_use]
    pub const fn warehouse(&self, authority: Authority) -> u8 {
        match authority {
            Authority::Head | Authority::Deputy => WAREHOUSE_WITHDRAW,
            Authority::Keeper => self.keeper_warehouse,
            Authority::Member => self.member_warehouse,
        }
    }
}

/// An item in the family warehouse, as the realm keeps it: what it needs to decide (its number, item, amount, whether
/// it stacks) and the whole item as its owner's world wrote it (`data`: `world::items::stash`'s text, opaque here). The
/// `reference` is the number of the transfer that put it there: its `sent` event's `ref`, which the `received` event
/// that takes it out names again (D155, `docs/spec/economy/audit.md` §4).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StashItem {
    /// The item's number (kept across the transfer).
    pub id: ItemInstanceId,
    /// Its definition.
    pub vnum: u32,
    /// How many.
    pub amount: u16,
    /// Whether it stacks at all (an item of the main or etc pocket without lines); two stacks merge only when
    /// [`StashItem::stacks_with`] says so.
    pub stacks: bool,
    /// The transfer that put it there.
    pub reference: u64,
    /// The whole item (opaque to the realm).
    pub data: Box<str>,
}

impl StashItem {
    /// Whether `self` and `other` are one kind of stack, so one merges onto the other: both stack (an item of the main
    /// or etc pocket without lines: the shard says so), of one definition, and their texts equal but for the number
    /// and the amount (rarity, upgrade, bonus, binding, expiry: what `ItemInstance::stacks_with` compares). A text
    /// that does not read as an item's never merges.
    ///
    /// Source: the items' own rule (`ItemInstance::stacks_with`); a merge keeps the stack it lands on, so two items
    /// that differ in anything but their amount would lose one's properties (PR #21 review).
    #[must_use]
    pub fn stacks_with(&self, other: &Self) -> bool {
        self.stacks
            && other.stacks
            && self.vnum == other.vnum
            && properties(&self.data).is_some_and(|own| properties(&other.data) == Some(own))
    }
}

/// An item's text without its number and amount (its first three values: number, definition, amount): what two
/// stacks of one kind share. `None` when it has fewer values.
fn properties(data: &str) -> Option<&str> {
    data.splitn(4, ',').nth(3)
}

wire_struct!(StashItem {
    id,
    vnum,
    amount,
    stacks,
    reference,
    data
});

/// One slot of the warehouse after an operation: the item now in it, or none.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StashSlot {
    /// The slot, from 0.
    pub slot: u16,
    /// What it holds now.
    pub item: Option<StashItem>,
}

wire_struct!(StashSlot { slot, item });

/// A family history entry (`ghis`): its kind (`FamilyLogType`), who and up to three values, and when.
///
/// Source: reference servers, the family log (type, actor, three arguments, time; research 2 §1.6).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FamilyLog {
    /// `FamilyLogType` (1 quote of the day … 15 used item).
    pub kind: u8,
    /// Who.
    pub actor: Box<str>,
    /// Its values.
    pub args: [Box<str>; 3],
    /// When.
    pub at: Wall,
}

wire_struct!(FamilyLog { kind, actor, args, at });

/// The family history's kinds (`FamilyLogType`).
///
/// Source: reference servers, the family log type enum.
pub mod log_kind {
    /// A member's quote of the day.
    pub const DAILY_MESSAGE: u8 = 1;
    /// Family experience given by a game master.
    pub const FAMILY_XP: u8 = 4;
    /// The family reached a level.
    pub const FAMILY_LEVEL_UP: u8 = 5;
    /// A member reached a level.
    pub const LEVEL_UP: u8 = 6;
    /// A member upgraded an item.
    pub const ITEM_UPGRADED: u8 = 7;
    /// A right changed.
    pub const RIGHT_CHANGED: u8 = 8;
    /// A member's rank changed.
    pub const AUTHORITY_CHANGED: u8 = 9;
    /// A member left or was dismissed.
    pub const MEMBER_LEAVE: u8 = 10;
    /// A member joined.
    pub const MEMBER_JOIN: u8 = 11;
    /// A member reached a hero level.
    pub const HERO_LEVEL_UP: u8 = 14;
}

/// A warehouse history entry (`fslog_stc`): put or withdrawn, by whom, what, how many, when.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StashLog {
    /// Withdrawn (else put).
    pub withdraw: bool,
    /// Who.
    pub actor: Box<str>,
    /// The item.
    pub vnum: u32,
    /// How many.
    pub amount: u32,
    /// When.
    pub at: Wall,
}

wire_struct!(StashLog {
    withdraw,
    actor,
    vnum,
    amount,
    at
});

/// A member as the realm keeps it: the window's line (`gmbr`, `gexp`, `gmsg`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Member {
    /// The character.
    pub character: CharacterId,
    /// Its name.
    pub name: Box<str>,
    /// Its rank.
    pub authority: Authority,
    /// Its family title (`FamilyTitle`, 0 to 23).
    pub title: u8,
    /// Its level, hero level and class code, as last known.
    pub level: u8,
    /// Its hero level.
    pub hero_level: u8,
    /// Its class's code.
    pub class: u8,
    /// Its gender's code.
    pub gender: u8,
    /// Its quote of the day.
    pub daily_message: Box<str>,
    /// The UTC day (days since the epoch) of its last quote.
    pub daily_message_day: u32,
    /// The family experience it brought.
    pub experience: u64,
    /// When it joined.
    pub joined_at: Wall,
    /// When it was last online.
    pub last_online_at: Wall,
}

wire_struct!(Member {
    character,
    name,
    authority,
    title,
    level,
    hero_level,
    class,
    gender,
    daily_message,
    daily_message_day,
    experience,
    joined_at,
    last_online_at,
});

/// A family's rows as the store holds them, and as the realm keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FamilyRow {
    /// Its number.
    pub id: FamilyId,
    /// Its name.
    pub name: Box<str>,
    /// Its level.
    pub level: u8,
    /// Its experience (FXP).
    pub experience: u64,
    /// Its faction (1 angel, 2 demon; 0 none).
    pub faction: u8,
    /// The gender the head shows (`%Gender`).
    pub head_gender: u8,
    /// Its notice.
    pub notice: Box<str>,
    /// The keepers' and members' rights.
    pub rights: FamilyRights,
    /// The version of its economic rows (upgrades, warehouse): each durable operation checks and raises it.
    pub version: u64,
    /// Its upgrades bought, by item.
    pub upgrades: Box<[u32]>,
    /// Its members, by character.
    pub members: Box<[Member]>,
}

wire_struct!(FamilyRow {
    id,
    name,
    level,
    experience,
    faction,
    head_gender,
    notice,
    rights,
    version,
    upgrades,
    members,
});

/// What a shard caches of a member's family (`world::social::FamilySummary`): the shard draws `in`, `c_info` and `gidx`
/// from it, its stat sheet reads the attack and defence upgrade, the potions the potion upgrade, Salim's shop the
/// upgrades.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FamilyCard {
    /// The family.
    pub id: FamilyId,
    /// Its name.
    pub name: Box<str>,
    /// Its level.
    pub level: u8,
    /// Its faction.
    pub faction: u8,
    /// The member's rank.
    pub authority: Authority,
    /// The upgrades bought, by item.
    pub upgrades: Box<[u32]>,
    /// The member's warehouse right.
    pub warehouse: u8,
}

wire_struct!(FamilyCard {
    id,
    name,
    level,
    faction,
    authority,
    upgrades,
    warehouse
});

/// What the family window's information line shows (`ginfo`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FamilyInfo {
    /// Its name.
    pub name: Box<str>,
    /// The head's name.
    pub head: Box<str>,
    /// The gender the head shows.
    pub head_gender: u8,
    /// Its level.
    pub level: u8,
    /// Its experience.
    pub experience: u64,
    /// How many members.
    pub members: u16,
    /// The rights.
    pub rights: FamilyRights,
    /// Its notice.
    pub notice: Box<str>,
}

wire_struct!(FamilyInfo {
    name,
    head,
    head_gender,
    level,
    experience,
    members,
    rights,
    notice
});

/// The content's numbers a request decides with (the realm reads no content: the shard sends them, read at use).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FamilyLimits {
    /// The members the family may hold (its members upgrade's value, else the base capacity).
    pub capacity: u16,
    /// The most deputies.
    pub max_deputies: u8,
    /// The rejoin cooldown, in microseconds.
    pub cooldown: i64,
    /// The most history entries kept.
    pub max_logs: u16,
    /// The most warehouse history entries kept.
    pub max_stash_logs: u16,
}

wire_struct!(FamilyLimits {
    capacity,
    max_deputies,
    cooldown,
    max_logs,
    max_stash_logs
});

/// A warehouse action (`f_deposit`, `f_withdraw`, `f_repos`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum StashAction {
    /// Put `item` (the whole item the player gives: a split part already numbered `item.id`) into `slot`.
    Deposit {
        /// The item, as it will be in the warehouse (its amount the amount put).
        item: StashItem,
        /// The slot.
        slot: u16,
        /// The inventory pocket it comes from (the shard's; the realm keeps it in the plan).
        pocket: u8,
        /// The inventory slot.
        from: u8,
        /// The inventory item's number (`item.id` itself when it goes whole, else the part split off is `item.id`).
        source: ItemInstanceId,
    },
    /// Take `amount` of the item in `slot`.
    Withdraw {
        /// The slot.
        slot: u16,
        /// How many.
        amount: u16,
    },
    /// Move `amount` of the item in `from` to `to` (an empty slot: moved or split; the same item that stacks: merged;
    /// another item: swapped, whole).
    Move {
        /// The slot it leaves.
        from: u16,
        /// How many.
        amount: u16,
        /// The slot it goes to.
        to: u16,
    },
}

wire_enum!(StashAction {
    0 => Deposit { item, slot, pocket, from, source },
    1 => Withdraw { slot, amount },
    2 => Move { from, amount, to },
});

/// What the families system asks the realm. Each request names its character; the realm answers on that character's
/// shard (and pushes what changed to every member online).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FamiliesRequest {
    /// `glmk <name>`: the founder (paying `fee`) founds `name` with its party members `deputies`; `faction` drawn by the
    /// shard; `left` the leave times of the founder then the deputies (their ledgers).
    Create {
        /// The founder.
        founder: CharacterId,
        /// The name.
        name: Box<str>,
        /// The two other party members.
        deputies: Box<[CharacterId]>,
        /// The faction drawn (1 angel, 2 demon).
        faction: u8,
        /// The fee.
        fee: u64,
        /// When each last left a family (the founder first).
        left: Box<[Option<Wall>]>,
        /// The limits.
        limits: FamilyLimits,
        /// Now.
        wall: Wall,
    },
    /// The character entered (`online`) or is leaving the world: its family at entry, `gcon` for the others.
    Online {
        /// The character.
        character: CharacterId,
        /// Entered (else leaving).
        online: bool,
        /// Now.
        wall: Wall,
    },
    /// `glrm`: the head disbands the family.
    Disband {
        /// The head.
        character: CharacterId,
        /// Now.
        wall: Wall,
    },
    /// `%Familyinvite <name>`.
    Invite {
        /// The inviter.
        character: CharacterId,
        /// The name of the character invited.
        name: Box<str>,
        /// The limits.
        limits: FamilyLimits,
        /// Now.
        wall: Wall,
    },
    /// `gjoin 2|1 <inviter>`: the answer (its shard took the pending invitation).
    Answer {
        /// The character invited.
        character: CharacterId,
        /// The inviter.
        inviter: CharacterId,
        /// Accepted.
        accept: bool,
        /// When the character last left a family (its ledger).
        left: Option<Wall>,
        /// The limits.
        limits: FamilyLimits,
        /// Now.
        wall: Wall,
    },
    /// `gleave`: the character leaves.
    Leave {
        /// The character.
        character: CharacterId,
        /// The limits (the history's length).
        limits: FamilyLimits,
        /// Now.
        wall: Wall,
    },
    /// `%Familydismiss <name>`.
    Dismiss {
        /// Who dismisses.
        character: CharacterId,
        /// The member's name.
        name: Box<str>,
        /// The limits (the history's length).
        limits: FamilyLimits,
        /// Now.
        wall: Wall,
    },
    /// `fmg`, `%Familyhead`, `%Familydeputy`, `%Familykeeper`: `target`'s rank to `authority`. A head handing over
    /// asks first (`confirmed` false: the `qna`).
    Rank {
        /// Who changes it.
        character: CharacterId,
        /// The member.
        target: CharacterId,
        /// Its new rank.
        authority: Authority,
        /// Answered yes to the head's question.
        confirmed: bool,
        /// The limits.
        limits: FamilyLimits,
        /// Now.
        wall: Wall,
    },
    /// The same as [`FamiliesRequest::Rank`], the member named (a `%` command).
    RankByName {
        /// Who changes it.
        character: CharacterId,
        /// The member's name.
        name: Box<str>,
        /// Its new rank.
        authority: Authority,
        /// The limits.
        limits: FamilyLimits,
        /// Now.
        wall: Wall,
    },
    /// `%Familydeputy <old> <new>`: the two members swap their ranks.
    Swap {
        /// Who swaps them.
        character: CharacterId,
        /// The deputy.
        old: Box<str>,
        /// The member who becomes a deputy.
        new: Box<str>,
        /// The limits.
        limits: FamilyLimits,
        /// Now.
        wall: Wall,
    },
    /// `fauth <rank> <action> <value>`.
    Rights {
        /// Who changes them.
        character: CharacterId,
        /// Keepers (2) or members (3).
        rank: u8,
        /// The action (as the client numbers it for that rank).
        action: u8,
        /// Its value.
        value: u8,
        /// The limits.
        limits: FamilyLimits,
        /// Now.
        wall: Wall,
    },
    /// `%Notice [text]`: the notice set (cleared when empty).
    Notice {
        /// Who.
        character: CharacterId,
        /// The text, cut.
        text: Box<str>,
    },
    /// `%Familyshout <text>`.
    Shout {
        /// Who.
        character: CharacterId,
        /// The text, cut.
        text: Box<str>,
    },
    /// `:<text>`: family chat.
    Chat {
        /// Who.
        character: CharacterId,
        /// The text, cut.
        text: Box<str>,
    },
    /// `today_cts`: may the character write its quote of the day (once per UTC day)?
    TodayAsk {
        /// Who.
        character: CharacterId,
        /// Today (days since the epoch).
        day: u32,
    },
    /// `%Today <text>`: the quote of the day.
    Today {
        /// Who.
        character: CharacterId,
        /// The text, cut.
        text: Box<str>,
        /// Today.
        day: u32,
        /// The limits.
        limits: FamilyLimits,
        /// Now.
        wall: Wall,
    },
    /// `%Title <name> <title>`.
    Title {
        /// Who.
        character: CharacterId,
        /// The member's name.
        name: Box<str>,
        /// The title.
        title: u8,
    },
    /// `%Gender <0|1>`: the gender the head shows.
    Gender {
        /// Who.
        character: CharacterId,
        /// The gender.
        gender: u8,
    },
    /// `glist`, `fhis_cts`, `%Familymembers`: a window's lines.
    Window {
        /// Who.
        character: CharacterId,
        /// Which.
        window: FamilyWindow,
        /// Now.
        wall: Wall,
    },
    /// The character's level or hero level changed: family experience for each level-up that gives it, every level
    /// passed since the level the realm knew counted (a jump of several levels at once misses none).
    Progressed {
        /// Who.
        character: CharacterId,
        /// Its level now.
        level: u8,
        /// Its hero level now.
        hero_level: u8,
        /// What reaching each level up to `level` gives (`families.toml`): `(level, award)` for those that give
        /// something, by level.
        level_awards: Box<[(u8, u32)]>,
        /// What reaching each hero level up to `hero_level` gives, the same way.
        hero_awards: Box<[(u8, u32)]>,
        /// The family level table.
        levels: Box<[u64]>,
        /// The limits.
        limits: FamilyLimits,
        /// Now.
        wall: Wall,
    },
    /// A member's item upgrade worth a history line (equipment above +4, a card above +7).
    Upgraded {
        /// Who.
        character: CharacterId,
        /// The item.
        vnum: u32,
        /// Its upgrade now.
        upgrade: u8,
        /// The limits.
        limits: FamilyLimits,
        /// Now.
        wall: Wall,
    },
    /// `family.xp`: experience for the family named `family` (a game master's), logged as theirs.
    Experience {
        /// The game master.
        character: CharacterId,
        /// The family's name.
        family: Box<str>,
        /// How much.
        amount: u64,
        /// The family level table.
        levels: Box<[u64]>,
        /// The limits.
        limits: FamilyLimits,
        /// Now.
        wall: Wall,
    },
    /// Salim's shop or `n_run 1602..1605`: the head buys an upgrade (its item's rule from `Item.dat`).
    Buy {
        /// The head.
        character: CharacterId,
        /// The upgrade's item.
        vnum: u32,
        /// Its price.
        price: u64,
        /// The family level it needs.
        min_level: u8,
        /// The upgrade it needs first.
        requires: Option<u32>,
    },
    /// `n_run 1600`: open the warehouse (its capacity from the upgrades, `families.toml`).
    StashOpen {
        /// Who.
        character: CharacterId,
        /// The warehouse's slots.
        capacity: u16,
    },
    /// A warehouse action. `fresh`: two numbers from the item sequence the shard took for it (a split part's number,
    /// and the transfer's reference).
    Stash {
        /// Who.
        character: CharacterId,
        /// What.
        action: StashAction,
        /// The warehouse's slots.
        capacity: u16,
        /// Two fresh numbers.
        fresh: [u64; 2],
        /// The limits.
        limits: FamilyLimits,
        /// Now.
        wall: Wall,
    },
    /// `family.cooldown`: a game master ends a character's rejoin cooldown (the leave the realm remembers is
    /// forgotten; its shard clears the one its save carries).
    ClearCooldown {
        /// The character.
        character: CharacterId,
    },
}

/// A family window's lines ([`FamiliesRequest::Window`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FamilyWindow {
    /// `glist 0`: the members (`gmbr`, `gexp`, `gmsg`).
    Members,
    /// `glist 2`: the information line (`ginfo`).
    Info,
    /// `fhis_cts`: the history (`ghis`).
    History,
    /// `n_run 1601`, `fslog_cts`: the warehouse history.
    StashHistory,
    /// `%Familymembers`: the members as chat lines.
    MemberList,
}

wire_enum!(FamilyWindow {
    0 => Members {},
    1 => Info {},
    2 => History {},
    3 => StashHistory {},
    4 => MemberList {},
});

wire_enum!(FamiliesRequest {
    0 => Create { founder, name, deputies, faction, fee, left, limits, wall },
    1 => Disband { character, wall },
    2 => Invite { character, name, limits, wall },
    3 => Answer { character, inviter, accept, left, limits, wall },
    4 => Leave { character, limits, wall },
    5 => Dismiss { character, name, limits, wall },
    6 => Rank { character, target, authority, confirmed, limits, wall },
    7 => RankByName { character, name, authority, limits, wall },
    8 => Swap { character, old, new, limits, wall },
    9 => Rights { character, rank, action, value, limits, wall },
    10 => Notice { character, text },
    11 => Shout { character, text },
    12 => Chat { character, text },
    13 => TodayAsk { character, day },
    14 => Today { character, text, day, limits, wall },
    15 => Title { character, name, title },
    16 => Gender { character, gender },
    17 => Window { character, window, wall },
    18 => Progressed { character, level, hero_level, level_awards, hero_awards, levels, limits, wall },
    19 => Upgraded { character, vnum, upgrade, limits, wall },
    20 => Experience { character, family, amount, levels, limits, wall },
    21 => Buy { character, vnum, price, min_level, requires },
    22 => StashOpen { character, capacity },
    23 => Stash { character, action, capacity, fresh, limits, wall },
    24 => Online { character, online, wall },
    25 => ClearCooldown { character },
});

impl FamiliesRequest {
    /// The character it is for (the answer goes to its shard).
    #[must_use]
    pub const fn character(&self) -> CharacterId {
        match self {
            Self::Create { founder, .. } => *founder,
            Self::Disband { character, .. }
            | Self::Invite { character, .. }
            | Self::Answer { character, .. }
            | Self::Leave { character, .. }
            | Self::Dismiss { character, .. }
            | Self::Rank { character, .. }
            | Self::RankByName { character, .. }
            | Self::Swap { character, .. }
            | Self::Rights { character, .. }
            | Self::Notice { character, .. }
            | Self::Shout { character, .. }
            | Self::Chat { character, .. }
            | Self::TodayAsk { character, .. }
            | Self::Today { character, .. }
            | Self::Title { character, .. }
            | Self::Gender { character, .. }
            | Self::Window { character, .. }
            | Self::Progressed { character, .. }
            | Self::Upgraded { character, .. }
            | Self::Experience { character, .. }
            | Self::Buy { character, .. }
            | Self::StashOpen { character, .. }
            | Self::Stash { character, .. }
            | Self::Online { character, .. }
            | Self::ClearCooldown { character } => *character,
        }
    }
}

/// Why the realm refused a family request (the player is told).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FamilyRefusal {
    /// The player is not in a family.
    NoFamily,
    /// The player is in a family already.
    InFamily,
    /// Another character named is in a family (founding).
    MemberInFamily,
    /// The rank does not allow it.
    NotAllowed,
    /// The name is taken.
    NameTaken,
    /// Nobody of that name is online (an invitation), or in the family.
    NotFound,
    /// The character left a family less than the cooldown ago.
    Cooldown,
    /// The family is full.
    Full,
    /// The invited character blocks family invitations.
    Blocked,
    /// A blacklist is between them.
    Blacklisted,
    /// The deputies are full.
    TooManyDeputies,
    /// The head cannot leave or be dismissed.
    HeadCannotLeave,
    /// The warehouse holds items (disband).
    WarehouseNotEmpty,
    /// The quote of the day was written today.
    TodayDone,
    /// The upgrade is bought already.
    UpgradeOwned,
    /// The family's level is too low for the upgrade.
    LevelTooLow,
    /// The upgrade before it is not bought.
    UpgradeMissing,
    /// The family has no warehouse.
    NoWarehouse,
    /// The warehouse action does not fit (an empty slot, a full one, beyond the capacity).
    StashSlot,
    /// Another operation of the family is being stored: try again.
    Busy,
}

wire_enum!(FamilyRefusal {
    0 => NoFamily {},
    1 => InFamily {},
    2 => MemberInFamily {},
    3 => NotAllowed {},
    4 => NameTaken {},
    5 => NotFound {},
    6 => Cooldown {},
    7 => Full {},
    8 => Blocked {},
    9 => Blacklisted {},
    10 => TooManyDeputies {},
    11 => HeadCannotLeave {},
    12 => WarehouseNotEmpty {},
    13 => TodayDone {},
    14 => UpgradeOwned {},
    15 => LevelTooLow {},
    16 => UpgradeMissing {},
    17 => NoWarehouse {},
    18 => StashSlot {},
    19 => Busy {},
});

/// What a family member's shard is told (`FamiliesAnswer`); every answer names its characters, the shard skips those
/// it no longer holds.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FamiliesAnswer {
    /// A refusal for one player.
    Refused {
        /// The player.
        to: CharacterId,
        /// Why.
        why: FamilyRefusal,
    },
    /// A character's family now (at entry, joining, leaving, a change of what the shard caches): `card` none when it is
    /// in none (`fclear` and the map's `gidx` when `cleared`); `left` when it last left one; `notice` the family notice
    /// shown at entry.
    State {
        /// The character.
        character: CharacterId,
        /// Its family.
        card: Option<FamilyCard>,
        /// When it last left a family.
        left: Option<Wall>,
        /// It just left one (its window cleared).
        cleared: bool,
        /// The notice to show (at entry).
        notice: Option<Box<str>>,
    },
    /// `ginfo` for these members (each with its rank).
    Info {
        /// The members.
        to: Box<[(CharacterId, Authority)]>,
        /// The line.
        info: FamilyInfo,
    },
    /// `gmbr`, `gexp`, `gmsg` for these members: every member, each with whether it is online.
    Members {
        /// The members told.
        to: Box<[CharacterId]>,
        /// The members, by join time, each with whether it is online.
        members: Box<[(Member, bool)]>,
        /// Now.
        wall: Wall,
    },
    /// `%Familymembers`: the members as chat lines for one player.
    MemberList {
        /// The player.
        to: CharacterId,
        /// Name, rank, online.
        members: Box<[(Box<str>, Authority, bool)]>,
    },
    /// A member came online or went offline (`gcon`, and a chat line when it came).
    Online {
        /// The members told.
        to: Box<[CharacterId]>,
        /// The member.
        character: CharacterId,
        /// Its name.
        name: Box<str>,
        /// Its rank.
        authority: Authority,
        /// Online now.
        online: bool,
    },
    /// `ghis` for one player.
    History {
        /// The player.
        to: CharacterId,
        /// The entries, newest first.
        logs: Box<[FamilyLog]>,
        /// Now.
        wall: Wall,
    },
    /// `fhis_stc`: the history changed.
    HistoryChanged {
        /// The members told.
        to: Box<[CharacterId]>,
    },
    /// `dlg`: an invitation to `family`.
    Invited {
        /// The character invited.
        to: CharacterId,
        /// The inviter.
        inviter: CharacterId,
        /// Its name.
        inviter_name: Box<str>,
        /// The family's name.
        family: Box<str>,
    },
    /// A message for these players: what happened (`msg` or `info`).
    Notice {
        /// The players.
        to: Box<[CharacterId]>,
        /// What.
        notice: FamilyNotice,
    },
    /// `%Familyshout`: `msg 0` to the members.
    Shout {
        /// The members told.
        to: Box<[CharacterId]>,
        /// The sender's name.
        name: Box<str>,
        /// The text.
        text: Box<str>,
    },
    /// Family chat for the members of one shard (`spk 1 <id> 1` on the sender's channel, `say 1 -1 6` on others).
    Chat {
        /// The members told.
        to: Box<[CharacterId]>,
        /// The sender.
        from: CharacterId,
        /// Its name.
        name: Box<str>,
        /// Its channel.
        channel: ChannelId,
        /// The text.
        text: Box<str>,
    },
    /// `today_stc`: the quote's input opens.
    TodayOpen {
        /// The player.
        to: CharacterId,
    },
    /// `fmg`'s question to a head handing the family over (`qna #fmg^0^<target>^1`).
    ConfirmHead {
        /// The head.
        to: CharacterId,
        /// The member.
        target: CharacterId,
        /// Its name.
        name: Box<str>,
    },
    /// `f_stash_all` for one player.
    Stash {
        /// The player.
        to: CharacterId,
        /// The slots.
        capacity: u16,
        /// The items, by slot.
        items: Box<[StashSlot]>,
    },
    /// `fslog_stc` for one player.
    StashHistory {
        /// The player.
        to: CharacterId,
        /// The entries, newest first.
        logs: Box<[StashLog]>,
        /// Now.
        wall: Wall,
    },
    /// `f_stash` for each slot a stored operation changed, to the player who made it.
    StashChanged {
        /// The player.
        to: CharacterId,
        /// The slots.
        slots: Box<[StashSlot]>,
    },
}

/// A message of the family windows, by what happened (the shard writes the text).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FamilyNotice {
    /// The family was founded.
    Founded {
        /// Its name.
        name: Box<str>,
    },
    /// The family was disbanded.
    Disbanded,
    /// A member joined.
    Joined {
        /// Its name.
        name: Box<str>,
    },
    /// A member left.
    Left {
        /// Its name.
        name: Box<str>,
    },
    /// A member was dismissed.
    Dismissed {
        /// Its name.
        name: Box<str>,
    },
    /// An invitation was refused.
    InviteRefused {
        /// The invited character's name.
        name: Box<str>,
    },
    /// An invitation was sent.
    InviteSent {
        /// The invited character's name.
        name: Box<str>,
    },
    /// A member's rank changed.
    RankChanged {
        /// Its name.
        name: Box<str>,
        /// Its rank.
        authority: Authority,
    },
    /// The rights changed.
    RightsChanged,
    /// The notice changed.
    NoticeChanged,
    /// The family reached a level.
    LevelUp {
        /// The level.
        level: u8,
    },
    /// An upgrade was bought.
    UpgradeBought {
        /// Its item.
        vnum: u32,
    },
    /// The quote of the day was written.
    TodayWritten,
}

wire_enum!(FamilyNotice {
    0 => Founded { name },
    1 => Disbanded {},
    2 => Joined { name },
    3 => Left { name },
    4 => Dismissed { name },
    5 => InviteRefused { name },
    6 => InviteSent { name },
    7 => RankChanged { name, authority },
    8 => RightsChanged {},
    9 => NoticeChanged {},
    10 => LevelUp { level },
    11 => UpgradeBought { vnum },
    12 => TodayWritten {},
});

wire_enum!(FamiliesAnswer {
    0 => Refused { to, why },
    1 => State { character, card, left, cleared, notice },
    2 => Info { to, info },
    3 => Members { to, members, wall },
    4 => MemberList { to, members },
    5 => Online { to, character, name, authority, online },
    6 => History { to, logs, wall },
    7 => HistoryChanged { to },
    8 => Invited { to, inviter, inviter_name, family },
    9 => Notice { to, notice },
    10 => Shout { to, name, text },
    11 => Chat { to, from, name, channel, text },
    12 => TodayOpen { to },
    13 => ConfirmHead { to, target, name },
    14 => Stash { to, capacity, items },
    15 => StashHistory { to, logs, wall },
    16 => StashChanged { to, slots },
});

impl FamiliesAnswer {
    /// The one character it is for, if one.
    #[must_use]
    pub const fn character(&self) -> Option<CharacterId> {
        match self {
            Self::Refused { to, .. }
            | Self::MemberList { to, .. }
            | Self::History { to, .. }
            | Self::Invited { to, .. }
            | Self::TodayOpen { to }
            | Self::ConfirmHead { to, .. }
            | Self::Stash { to, .. }
            | Self::StashHistory { to, .. }
            | Self::StashChanged { to, .. } => Some(*to),
            Self::State { character, .. } => Some(*character),
            Self::Info { .. }
            | Self::Members { .. }
            | Self::Online { .. }
            | Self::HistoryChanged { .. }
            | Self::Notice { .. }
            | Self::Shout { .. }
            | Self::Chat { .. } => None,
        }
    }

    /// The characters it names, for routing to their shards.
    #[must_use]
    pub fn receivers(&self) -> Vec<CharacterId> {
        match self {
            Self::Info { to, .. } => to.iter().map(|&(c, _)| c).collect(),
            Self::Members { to, .. }
            | Self::Online { to, .. }
            | Self::HistoryChanged { to }
            | Self::Notice { to, .. }
            | Self::Shout { to, .. }
            | Self::Chat { to, .. } => to.to_vec(),
            other => other.character().into_iter().collect(),
        }
    }

    /// The same answer for only the characters `keep` accepts (one shard's share); `None` when none is left.
    #[must_use]
    pub fn only(&self, keep: &dyn Fn(CharacterId) -> bool) -> Option<Self> {
        let filter = |to: &[CharacterId]| -> Box<[CharacterId]> { to.iter().copied().filter(|&c| keep(c)).collect() };
        let answer = match self {
            Self::Info { to, info } => Self::Info {
                to: to.iter().copied().filter(|&(c, _)| keep(c)).collect(),
                info: info.clone(),
            },
            Self::Members { to, members, wall } => Self::Members {
                to: filter(to),
                members: members.clone(),
                wall: *wall,
            },
            Self::Online {
                to,
                character,
                name,
                authority,
                online,
            } => Self::Online {
                to: filter(to),
                character: *character,
                name: name.clone(),
                authority: *authority,
                online: *online,
            },
            Self::HistoryChanged { to } => Self::HistoryChanged { to: filter(to) },
            Self::Notice { to, notice } => Self::Notice {
                to: filter(to),
                notice: notice.clone(),
            },
            Self::Shout { to, name, text } => Self::Shout {
                to: filter(to),
                name: name.clone(),
                text: text.clone(),
            },
            Self::Chat {
                to,
                from,
                name,
                channel,
                text,
            } => Self::Chat {
                to: filter(to),
                from: *from,
                name: name.clone(),
                channel: *channel,
                text: text.clone(),
            },
            other => return other.character().is_some_and(keep).then(|| other.clone()),
        };
        (!answer.receivers().is_empty()).then_some(answer)
    }
}

/// A family's durable operation (D156): reserved by the realm (its key is the family, or the founding), saved with the
/// acting character, made final when stored.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FamilyOp {
    /// Founding: the founder pays `fee`; the family's rows are written with its save.
    Create {
        /// The family as it will be.
        family: Box<FamilyRow>,
        /// The fee.
        fee: u64,
    },
    /// The head buys an upgrade.
    Buy {
        /// The family.
        family: FamilyId,
        /// The version the write expects.
        version: u64,
        /// The upgrade's item.
        vnum: u32,
        /// Its price.
        price: u64,
    },
    /// A warehouse action: the acting character's side and the warehouse's rows.
    Stash {
        /// The family.
        family: FamilyId,
        /// The version the write expects.
        version: u64,
        /// The plan.
        plan: Box<StashPlan>,
    },
}

/// What a stored warehouse action does (D164, `docs/spec/families/warehouse.md` §3): the warehouse's slots before and
/// after, what the acting character gives or takes, and the history entry.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StashPlan {
    /// The action.
    pub action: StashAction,
    /// The slots it touches, as they were.
    pub before: Box<[StashSlot]>,
    /// The same slots, as they will be.
    pub after: Box<[StashSlot]>,
    /// What the character takes out (a withdrawal): the item with the amount taken.
    pub taken: Option<StashItem>,
    /// The number of this transfer (the `ref` of each `sent` it logs).
    pub reference: u64,
    /// The history entry (none for a move).
    pub log: Option<StashLog>,
    /// The most warehouse history entries kept.
    pub max_logs: u16,
}

wire_struct!(StashPlan {
    action,
    before,
    after,
    taken,
    reference,
    log,
    max_logs
});

wire_enum!(FamilyOp {
    0 => Create { family, fee },
    1 => Buy { family, version, vnum, price },
    2 => Stash { family, version, plan },
});

impl FamilyOp {
    /// What it locks: the family (one durable operation of a family at once, so each version check holds), or the
    /// founding (one at once: names and numbers never collide).
    #[must_use]
    pub const fn key(&self) -> u64 {
        match self {
            Self::Create { .. } => 0,
            Self::Buy { family, .. } | Self::Stash { family, .. } => family.get(),
        }
    }

    /// The rows its save writes.
    #[must_use]
    pub fn write(&self) -> FamilyWrite {
        match self {
            Self::Create { family, .. } => FamilyWrite::Create { family: family.clone() },
            Self::Buy {
                family, version, vnum, ..
            } => FamilyWrite::Upgrade {
                family: *family,
                version: *version,
                vnum: *vnum,
            },
            Self::Stash { family, version, plan } => FamilyWrite::Stash {
                family: *family,
                version: *version,
                slots: plan.after.clone(),
                log: plan.log.clone(),
                max_logs: plan.max_logs,
            },
        }
    }
}

/// Family rows to write: with a character's save (founding, an upgrade, the warehouse: checked against the family's
/// version, which they raise) or by the realm's write-behind (the rest, no version).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FamilyWrite {
    /// A new family, its members and its rows.
    Create {
        /// The family.
        family: Box<FamilyRow>,
    },
    /// An upgrade bought.
    Upgrade {
        /// The family.
        family: FamilyId,
        /// The version expected.
        version: u64,
        /// The upgrade.
        vnum: u32,
    },
    /// Warehouse slots set, and a history entry (trimmed to `max_logs`).
    Stash {
        /// The family.
        family: FamilyId,
        /// The version expected.
        version: u64,
        /// The slots as they are after it.
        slots: Box<[StashSlot]>,
        /// The history entry.
        log: Option<StashLog>,
        /// The entries kept.
        max_logs: u16,
    },
    /// The family's own row (level, experience, faction, head gender, notice, rights): write-behind.
    Family {
        /// The family.
        family: FamilyId,
        /// Its level.
        level: u8,
        /// Its experience.
        experience: u64,
        /// Its faction.
        faction: u8,
        /// The head's gender.
        head_gender: u8,
        /// The notice.
        notice: Box<str>,
        /// The rights.
        rights: FamilyRights,
    },
    /// A member's row, set (joined, rank, title, quote, experience, last online) or deleted: write-behind.
    Member {
        /// The family.
        family: FamilyId,
        /// The character.
        character: CharacterId,
        /// Its row; none deletes it.
        member: Option<Member>,
    },
    /// Several members' rows set together, in one transaction (a head handing the family over, two members swapping
    /// ranks): the store never holds two heads, nor none, between them. Written in order, so the realm puts the
    /// member who stops being the head first: write-behind.
    Members {
        /// The family.
        family: FamilyId,
        /// Their rows, in order.
        members: Box<[Member]>,
    },
    /// A history entry, the oldest beyond `max_logs` dropped: write-behind.
    Log {
        /// The family.
        family: FamilyId,
        /// The entry.
        log: FamilyLog,
        /// The entries kept.
        max_logs: u16,
    },
    /// The family is disbanded (soft: its rows stay, its members go): write-behind.
    Disband {
        /// The family.
        family: FamilyId,
        /// When.
        at: Wall,
    },
}

wire_enum!(FamilyWrite {
    0 => Create { family },
    1 => Upgrade { family, version, vnum },
    2 => Stash { family, version, slots, log, max_logs },
    3 => Family { family, level, experience, faction, head_gender, notice, rights },
    4 => Member { family, character, member },
    5 => Log { family, log, max_logs },
    6 => Disband { family, at },
    7 => Members { family, members },
});

impl FamilyWrite {
    /// Its name in logs.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Create { .. } => "family create",
            Self::Upgrade { .. } => "family upgrade",
            Self::Stash { .. } => "family warehouse",
            Self::Family { .. } => "family",
            Self::Member { .. } => "family member",
            Self::Members { .. } => "family members",
            Self::Log { .. } => "family log",
            Self::Disband { .. } => "family disband",
        }
    }
}

/// The families as the store holds them, for the realm at its start: every live family with its warehouse and the
/// newest history entries, and the next family number.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct LoadedFamilies {
    /// The live families, each with its warehouse and histories.
    pub families: Vec<LoadedFamily>,
    /// The number the next family takes (above every family stored, disbanded ones too).
    pub next_id: u64,
}

/// One family as loaded.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LoadedFamily {
    /// Its rows.
    pub row: FamilyRow,
    /// Its warehouse, by slot.
    pub stash: Vec<StashSlot>,
    /// Its history, oldest first.
    pub logs: Vec<FamilyLog>,
    /// Its warehouse history, oldest first.
    pub stash_logs: Vec<StashLog>,
}

wire_struct!(LoadedFamily {
    row,
    stash,
    logs,
    stash_logs
});
