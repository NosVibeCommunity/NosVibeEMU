//! The kinds of game content and the pieces they are built from: each kind's document schema (what is written) and
//! definition (what code reads), the tables that hold them, grids, problems and the reload parts. The crate
//! `content` loads, checks, versions and serves them, and re-exports everything here: code outside the two crates
//! names these items through `content`.

pub mod chunk;
pub mod digest;
pub mod grid;
pub mod kinds;
pub mod problem;
pub mod reload;
pub mod table;

pub use chunk::{ChunkedTable, IDS_PER_FILE, NumberedId};
pub use digest::fnv1a;
pub use grid::{CellFlags, CellPos, Grid, GridError, TextGridError};
pub use kinds::bazaar::{
    BazaarCategory, BazaarKeys, BazaarRules, BazaarRulesDoc, BazaarSubCategory, BazaarTier, ItemFacts, ListingFee,
    MAX_DURATIONS, Medal, MedalTier, level_band,
};
pub use kinds::card::{CARD_EFFECTS, CardDef, CardDoc, CardSlot, Category, Disposition, OnExpiry};
pub use kinds::card_upgrade::{
    Blessing, BlessingCard, BlessingGem, CardGroup, CardStones, CardUpgradeStep, CardUpgrades, FreeScroll,
    GroupMaterial, MAX_CARD_UPGRADE, PERFECTION_LIMITS, PerfectionEffects, PerfectionStep, PerfectionWeights, Sigil,
    UpgradeBuff, WingsItem, WingsLook,
};
pub use kinds::class::{ByKind, ClassDoc, ClassStats, Classes, ClassesDoc};
pub use kinds::companion::{
    AgilityGain, ByAttack, CompanionExperience, CompanionRegeneration, Companions, CompanionsDoc, Decimal, HpCurve,
    Limits, MAX_COMPANION_LEVEL, MAX_RANK, MeleeRanged, Member, MpCurve, OwnerMultipliers, PartnerCard, PartnerCards,
    PartnerGear, PetBuffs, RaceStats, Rank, Revival, Shares,
};
pub use kinds::cost::{Material, RATE_UNIT};
pub use kinds::dialog::{DialogDef, DialogDoc, Dialogs, DialogsDoc, SERVICE_RUNS, SignDef, SignDoc};
pub use kinds::drop::{Drop, DropDoc, MapDropDef, MapDropDoc, MapDrops, MapDropsDoc, MonsterDrops, MonsterDropsDoc};
pub use kinds::effect::{CardEffectDoc, EffectDoc, MonsterEffectDoc, ScaleName, Slot, parse_bcard};
pub use kinds::family::{
    FamilyCreate, FamilyExperience, FamilyHistory, FamilyMembers, FamilyRules, FamilyRulesDoc, FamilyTexts,
    FamilyUpgrade, FamilyUpgradeItem, FamilyUpgradeKind, MAX_FAMILY_LEVEL,
};
pub use kinds::format::{FORMAT, FormatDoc};
pub use kinds::formula::{
    BaseConstants, Combine, CritConstants, CritMidpoint, CritReceivedChance, CritReceivedDamage, DEFAULT_LEVEL_BANDS,
    ELEMENTS, ElementConstants, ElementTaken, FactorBand, Formula, FormulaDoc, HiddenDefencePlace, HitConstants,
    LowDamage, Mismatch, PctMaxHp, Plus15, PvpConstants, PvpDisplay, RangePenalty, RoundingChoice, Switches,
    UPGRADE_LEADS, UpgradeConstants,
};
pub use kinds::item::{
    AttackKind, CellonSlots, Crit, DEFAULT_STACK, Defence, Element, ElementDoc, Elements, Heal, ITEM_EFFECTS,
    ItemAttributes, ItemDef, ItemDoc, ItemFlag, ItemStats, Miniland, POCKET_SLOTS, Resistances, Sex, ShellItem,
    ShellKind, Specialist, Unknown, Usage, XpTable,
};
pub use kinds::map::{MapAttributesRef, MapDef, MapDoc, MapFlag, MapFlags};
pub use kinds::monster::{
    AddedDefence, MONSTER_SKILLS, MONSTER_SLOTS, MonsterAttack, MonsterDef, MonsterDefence, MonsterDoc, MonsterEffect,
    MonsterSkill, MonsterSkillDoc, Race,
};
pub use kinds::names::{Name, class_name};
pub use kinds::portal::{Destination, PortalDef, PortalDoc};
pub use kinds::progression::{
    Ai, ClassRegen, ClassRegenDoc, DropRulesDoc, ExperienceDoc, GOLD_ITEM, GoldDoc, Ground, GroupShare, GroupsDoc,
    LevelBand, LevelTimes, Penalty, Progression, ProgressionDoc, Rates, RegenerationDoc, Revive,
};
pub use kinds::recipe::{Producer, RecipeDef, RecipeDoc, Recipes, RecipesDoc};
pub use kinds::rules::{
    AmuletEffect, ConvertSlot, GoldScroll, MAX_RARITY, PartnerConversion, PartnerResult, Perfume, PerfumeBand,
    PerfumeRow, Protection, Rarity, RarityAmulet, RaritySuccess, RarityWeight, SumStep, UpgradeRules, UpgradeRulesDoc,
    UpgradeStep,
};
pub use kinds::shop::{
    MapShops, SHOP_RARITY, ShopDef, ShopDoc, ShopFileDoc, ShopItem, ShopItemDoc, ShopSkill, ShopTabDoc, Shops,
};
pub use kinds::skill::{
    Cell, ClassLevels, Combo, SKILL_EFFECTS, SkillAffects, SkillAttack, SkillDef, SkillDoc, SkillHit, SkillKind,
    SkillTarget,
};
pub use kinds::social::{
    ChatRules, ChatScope, FriendRules, GroupRules, MAX_GROUP_MEMBERS, NoteRules, SocialRules, SocialRulesDoc,
};
pub use kinds::spawn::{
    MAX_DIR, MONSTER_DIR, MapSpawns, MonsterSpawnDoc, NpcExtras, NpcSpawnDoc, SpawnDef, SpawnFileDoc, Spawns,
};
pub use kinds::specialist::{
    ByPointKind, FreePoints, LevelBonus, MAX_CARD_LEVEL, PointKind, Points, SpecialistExperience, Specialists,
    SpecialistsDoc, Tier, Transform, UpgradeCap, Wings,
};
pub use kinds::text::{Lang, Template, TemplateDoc, Templates, TemplatesDoc, TextReport, Texts, placeholders};
pub use kinds::upgrade::{
    CellonOptionDef, CellonOptionDoc, Cellons, CellonsDoc, FIRST_ARMOR_SHELL_OPTION, GradeRanges, RuneDef, RuneDoc,
    RuneLevelDoc, RuneLimits, Runes, RunesDoc, ShellCategory, ShellCategoryDoc, ShellDraw, ShellDrawDoc, ShellGrade,
    ShellOptionDef, ShellOptionDoc, Shells, ShellsDoc, TattooDef, TattooDoc, TattooEffects, Tattoos, TattoosDoc,
};
pub use kinds::upgrade_costs::{
    CarvingSide, CarvingSides, CellonCost, CellonCosts, RuneCarving, RuneScrolls, RuneStep, ShellApply, ShellIdentify,
    ShellRules, ShellUpgradeItems, ShellUpgradeMode, ShellUpgradeModes, ShellUpgradeStep, TattooChange, TattooCosts,
    TattooLearn, TattooStep,
};
pub use kinds::world::{
    BaseSpeedDoc, ChatLink, Economy, EconomyDoc, FullPotion, MapsDoc, Place, PlaceDoc, PortalRulesDoc,
    Respawn as SavePoint, RespawnDoc, SavesDoc, StartDoc, StartItem, StartItemDoc, StartPoint, StartSkillsDoc, TaxDoc,
    WalkDoc, WalkRules, WorldDoc, WorldSettings, WorldSettingsRef,
};
pub use problem::{Location, Problem, Reason, Refused};
pub use table::{Definition, Table};
