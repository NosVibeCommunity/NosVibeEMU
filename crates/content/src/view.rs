//! [`View`] and [`PinnedView`]: a reader's way into a version, with only the parts it declared
//! (`docs/spec/content/reload.md` §3, decision D38); [`ReadLog`]: which reader read which part at which version, for
//! the probe (decision D47).

use crate::grid::Grid;
use crate::index::PortalsOn;
use crate::kinds::bazaar::BazaarRules;
use crate::kinds::card::CardDef;
use crate::kinds::class::ClassStats;
use crate::kinds::companion::Companions;
use crate::kinds::dialog::Dialogs;
use crate::kinds::drop::{MapDropDef, MonsterDrops};
use crate::kinds::effect::Slot as EffectSlot;
use crate::kinds::family::FamilyRules;
use crate::kinds::formula::Formula;
use crate::kinds::item::{ItemAttributes, ItemStats};
use crate::kinds::map::{MapAttributesRef, MapDef};
use crate::kinds::monster::MonsterDef;
use crate::kinds::portal::PortalDef;
use crate::kinds::progression::Progression;
use crate::kinds::recipe::Recipes;
use crate::kinds::rules::UpgradeRules;
use crate::kinds::shop::Shops;
use crate::kinds::skill::SkillDef;
use crate::kinds::social::SocialRules;
use crate::kinds::spawn::{MapSpawns, SpawnDef};
use crate::kinds::specialist::Specialists;
use crate::kinds::text::Lang;
use crate::kinds::upgrade::{CellonOptionDef, Cellons, Runes, ShellOptionDef, Shells, TattooDef, Tattoos};
use crate::kinds::world::WorldSettingsRef;
use crate::parts::{self, Declared, ReadsNow, ReadsPinned};
use crate::reload::{ContentPart, ReadDeclaration, ReloadPolicy, declares};
use crate::version::{Content, ContentVersion};
use core::cell::Cell;
use core::fmt;
use core::marker::PhantomData;
use effects::{BCardId, Sign};
use ids::{
    CardId, CellonOptionId, Class, ItemVnum, MapId, MonsterVnum, PortalId, ShellOptionId, SkillVnum, SpawnId, TextKey,
};

/// A BCard sub-type's text in a language, as a view gives it ([`View::template`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TemplateText<'c> {
    /// The text, the client's `%s` and `%%` kept.
    pub text: &'c str,
    /// The value format: what fills the `%s` (catalogue §5).
    pub format: u8,
}

/// The accessors of the game-data parts, for [`View`] (`ReadsNow`) and [`PinnedView`] (`ReadsPinned`).
macro_rules! data_accessors {
    ($reads:ident, $pinned:literal) => {
        /// An item's stats ([`ContentPart::ItemStats`]): what the sheet and the equip and inventory rules read.
        #[must_use]
        pub fn item(&self, item: ItemVnum) -> Option<&'c ItemStats>
        where
            R: $reads<parts::ItemStats>,
        {
            listed!(ItemStats, $pinned);
            self.note(ContentPart::ItemStats);
            self.content.item(item).map(|def| def.stats())
        }

        /// An item's attributes ([`ContentPart::ItemAttributes`]): name, description, price, icon, flags, look.
        #[must_use]
        pub fn item_attributes(&self, item: ItemVnum) -> Option<&'c ItemAttributes>
        where
            R: $reads<parts::ItemAttributes>,
        {
            listed!(ItemAttributes, $pinned);
            self.note(ContentPart::ItemAttributes);
            self.content.item(item).map(|def| def.attributes())
        }

        /// A buff card ([`ContentPart::Cards`]).
        #[must_use]
        pub fn card(&self, card: CardId) -> Option<&'c CardDef>
        where
            R: $reads<parts::Cards>,
        {
            listed!(Cards, $pinned);
            self.note(ContentPart::Cards);
            self.content.card(card)
        }

        /// A skill ([`ContentPart::Skills`]).
        #[must_use]
        pub fn skill(&self, skill: SkillVnum) -> Option<&'c SkillDef>
        where
            R: $reads<parts::Skills>,
        {
            listed!(Skills, $pinned);
            self.note(ContentPart::Skills);
            self.content.skill(skill)
        }

        /// Every skill, by number ([`ContentPart::Skills`]): for a command that lists them (a game master's "learn
        /// every skill of the class"), never for the game path.
        pub fn all_skills(&self) -> impl Iterator<Item = &'c SkillDef> + 'c
        where
            R: $reads<parts::Skills>,
        {
            listed!(Skills, $pinned);
            self.note(ContentPart::Skills);
            self.content.skills().iter()
        }

        /// Every item's attributes, by number ([`ContentPart::ItemAttributes`]): for a command that lists them (a
        /// game master's search), never for the game path.
        pub fn all_item_attributes(&self) -> impl Iterator<Item = (ItemVnum, &'c ItemAttributes)> + 'c
        where
            R: $reads<parts::ItemAttributes>,
        {
            listed!(ItemAttributes, $pinned);
            self.note(ContentPart::ItemAttributes);
            self.content
                .items()
                .iter()
                .map(|def| (def.id(), def.attributes()))
        }

        /// Every buff card, by number ([`ContentPart::Cards`]): for a command that lists them, never for the game
        /// path.
        pub fn all_cards(&self) -> impl Iterator<Item = &'c CardDef> + 'c
        where
            R: $reads<parts::Cards>,
        {
            listed!(Cards, $pinned);
            self.note(ContentPart::Cards);
            self.content.cards().iter()
        }

        /// Every monster and NPC, by number ([`ContentPart::Monsters`]): for a command that lists them, never for
        /// the game path.
        pub fn all_monsters(&self) -> impl Iterator<Item = &'c MonsterDef> + 'c
        where
            R: $reads<parts::Monsters>,
        {
            listed!(Monsters, $pinned);
            self.note(ContentPart::Monsters);
            self.content.monsters().iter()
        }

        /// A monster or NPC ([`ContentPart::Monsters`]).
        #[must_use]
        pub fn monster(&self, monster: MonsterVnum) -> Option<&'c MonsterDef>
        where
            R: $reads<parts::Monsters>,
        {
            listed!(Monsters, $pinned);
            self.note(ContentPart::Monsters);
            self.content.monster(monster)
        }

        /// A shell option ([`ContentPart::Shells`]).
        #[must_use]
        pub fn shell_option(&self, option: ShellOptionId) -> Option<&'c ShellOptionDef>
        where
            R: $reads<parts::Shells>,
        {
            listed!(Shells, $pinned);
            self.note(ContentPart::Shells);
            self.content.shells().option(option)
        }

        /// The shell options, categories, draw tables and the options by grade ([`ContentPart::Shells`]).
        #[must_use]
        pub fn shells(&self) -> &'c Shells
        where
            R: $reads<parts::Shells>,
        {
            listed!(Shells, $pinned);
            self.note(ContentPart::Shells);
            self.content.shells()
        }

        /// A rune line ([`ContentPart::Runes`]).
        #[must_use]
        pub fn rune(&self, rune: ids::RuneId) -> Option<&'c crate::kinds::upgrade::RuneDef>
        where
            R: $reads<parts::Runes>,
        {
            listed!(Runes, $pinned);
            self.note(ContentPart::Runes);
            self.content.runes().rune(rune)
        }

        /// The rune lines and what carving gives at each level ([`ContentPart::Runes`]).
        #[must_use]
        pub fn runes(&self) -> &'c Runes
        where
            R: $reads<parts::Runes>,
        {
            listed!(Runes, $pinned);
            self.note(ContentPart::Runes);
            self.content.runes()
        }

        /// A cellon option ([`ContentPart::Cellons`]).
        #[must_use]
        pub fn cellon_option(&self, option: CellonOptionId) -> Option<&'c CellonOptionDef>
        where
            R: $reads<parts::Cellons>,
        {
            listed!(Cellons, $pinned);
            self.note(ContentPart::Cellons);
            self.content.cellons().option(option)
        }

        /// Every cellon option ([`ContentPart::Cellons`]).
        #[must_use]
        pub fn cellons(&self) -> &'c Cellons
        where
            R: $reads<parts::Cellons>,
        {
            listed!(Cellons, $pinned);
            self.note(ContentPart::Cellons);
            self.content.cellons()
        }

        /// A tattoo design, by its item ([`ContentPart::Tattoos`]).
        #[must_use]
        pub fn tattoo(&self, design: ItemVnum) -> Option<&'c TattooDef>
        where
            R: $reads<parts::Tattoos>,
        {
            listed!(Tattoos, $pinned);
            self.note(ContentPart::Tattoos);
            self.content.tattoos().design(design)
        }

        /// Every tattoo design, and learning, upgrading and changing tattoos ([`ContentPart::Tattoos`]).
        #[must_use]
        pub fn tattoos(&self) -> &'c Tattoos
        where
            R: $reads<parts::Tattoos>,
        {
            listed!(Tattoos, $pinned);
            self.note(ContentPart::Tattoos);
            self.content.tattoos()
        }

        /// The tattoo design a skill belongs to ([`ContentPart::Tattoos`]; the index "tattoo designs by skill").
        #[must_use]
        pub fn tattoo_of_skill(&self, skill: SkillVnum) -> Option<&'c TattooDef>
        where
            R: $reads<parts::Tattoos>,
        {
            listed!(Tattoos, $pinned);
            self.note(ContentPart::Tattoos);
            self.content.tattoos().design_of_skill(skill)
        }

        /// A tattoo skill's effect slots decoded as a tattoo: passive while held, procs by cast type and side
        /// ([`ContentPart::Skills`] for the slots, [`ContentPart::Tattoos`] for which skills are tattoos); none for a
        /// skill no design names.
        #[must_use]
        pub fn tattoo_effects(&self, skill: SkillVnum) -> Option<&'c [EffectSlot]>
        where
            R: $reads<parts::Skills> + $reads<parts::Tattoos>,
        {
            listed!(Skills, $pinned);
            listed!(Tattoos, $pinned);
            self.note(ContentPart::Skills);
            self.note(ContentPart::Tattoos);
            self.content.tattoo_effects().get(skill)
        }

        /// A class's base-stat constants ([`ContentPart::BaseStats`]); none when the content has no `classes.toml`.
        #[must_use]
        pub fn class_stats(&self, class: Class) -> Option<&'c ClassStats>
        where
            R: $reads<parts::BaseStats>,
        {
            listed!(BaseStats, $pinned);
            self.note(ContentPart::BaseStats);
            self.content.classes().get(class)
        }

        /// The damage pipeline's constants and switches ([`ContentPart::Formula`]); the defaults when the content
        /// has no `formula.toml`.
        #[must_use]
        pub fn formula(&self) -> &'c Formula
        where
            R: $reads<parts::Formula>,
        {
            listed!(Formula, $pinned);
            self.note(ContentPart::Formula);
            self.content.formula()
        }

        /// A text in a language, `uk`'s when the language lacks it ([`ContentPart::Texts`]).
        #[must_use]
        pub fn text(&self, lang: Lang, key: TextKey) -> Option<&'c str>
        where
            R: $reads<parts::Texts>,
        {
            listed!(Texts, $pinned);
            self.note(ContentPart::Texts);
            self.content.texts().get(lang, key)
        }

        /// A BCard sub-type's text for a sign (`x2`: its negative text) in a language, with its value format
        /// ([`ContentPart::Texts`]).
        #[must_use]
        pub fn template(&self, id: BCardId, sign: Sign, lang: Lang) -> Option<TemplateText<'c>>
        where
            R: $reads<parts::Texts>,
        {
            listed!(Texts, $pinned);
            self.note(ContentPart::Texts);
            let texts = self.content.texts();
            let template = texts.templates().get(id)?;
            Some(TemplateText {
                text: texts.get(lang, template.key(sign))?,
                format: template.format,
            })
        }

        /// A map's placements of monsters and NPCs ([`ContentPart::Spawns`]); none when the map has no file.
        #[must_use]
        pub fn spawns(&self, map: MapId) -> Option<&'c MapSpawns>
        where
            R: $reads<parts::Spawns>,
        {
            listed!(Spawns, $pinned);
            self.note(ContentPart::Spawns);
            self.content.spawns().on(map)
        }

        /// A placement and its map ([`ContentPart::Spawns`]).
        #[must_use]
        pub fn spawn(&self, id: SpawnId) -> Option<(MapId, &'c SpawnDef)>
        where
            R: $reads<parts::Spawns>,
        {
            listed!(Spawns, $pinned);
            self.note(ContentPart::Spawns);
            self.content.spawns().get(id)
        }

        /// A monster's drop list ([`ContentPart::Drops`]); none when it has none.
        #[must_use]
        pub fn drops(&self, monster: MonsterVnum) -> Option<&'c MonsterDrops>
        where
            R: $reads<parts::Drops>,
        {
            listed!(Drops, $pinned);
            self.note(ContentPart::Drops);
            self.content.drops().get(monster)
        }

        /// The drops of a map, in ID order ([`ContentPart::Drops`]).
        pub fn map_drops(&self, map: MapId) -> impl Iterator<Item = &'c MapDropDef> + 'c
        where
            R: $reads<parts::Drops>,
        {
            listed!(Drops, $pinned);
            self.note(ContentPart::Drops);
            self.content.map_drops().on(map)
        }

        /// The progression tables and constants ([`ContentPart::Progression`]).
        #[must_use]
        pub fn progression(&self) -> &'c Progression
        where
            R: $reads<parts::Progression>,
        {
            listed!(Progression, $pinned);
            self.note(ContentPart::Progression);
            self.content.progression()
        }

        /// The specialist cards' rules and tables ([`ContentPart::SpecialistRules`]).
        #[must_use]
        pub fn specialists(&self) -> &'c Specialists
        where
            R: $reads<parts::SpecialistRules>,
        {
            listed!(SpecialistRules, $pinned);
            self.note(ContentPart::SpecialistRules);
            self.content.specialists()
        }

        /// The companions' rules and tables ([`ContentPart::CompanionRules`]).
        #[must_use]
        pub fn companions(&self) -> &'c Companions
        where
            R: $reads<parts::CompanionRules>,
        {
            listed!(CompanionRules, $pinned);
            self.note(ContentPart::CompanionRules);
            self.content.companions()
        }

        /// What each NPC dialog's buttons send ([`ContentPart::Dialogs`]).
        #[must_use]
        pub fn dialogs(&self) -> &'c Dialogs
        where
            R: $reads<parts::Dialogs>,
        {
            listed!(Dialogs, $pinned);
            self.note(ContentPart::Dialogs);
            self.content.dialogs()
        }

        /// The NPC shops ([`ContentPart::Shops`]).
        #[must_use]
        pub fn shops(&self) -> &'c Shops
        where
            R: $reads<parts::Shops>,
        {
            listed!(Shops, $pinned);
            self.note(ContentPart::Shops);
            self.content.shops()
        }

        /// The crafting recipes ([`ContentPart::Recipes`]).
        #[must_use]
        pub fn recipes(&self) -> &'c Recipes
        where
            R: $reads<parts::Recipes>,
        {
            listed!(Recipes, $pinned);
            self.note(ContentPart::Recipes);
            self.content.recipes()
        }

        /// The equipment upgrade rules ([`ContentPart::UpgradeRules`]).
        #[must_use]
        pub fn upgrade_rules(&self) -> &'c UpgradeRules
        where
            R: $reads<parts::UpgradeRules>,
        {
            listed!(UpgradeRules, $pinned);
            self.note(ContentPart::UpgradeRules);
            self.content.upgrade_rules()
        }

        /// Chat, groups, friends and notes ([`ContentPart::SocialRules`]).
        #[must_use]
        pub fn social_rules(&self) -> &'c SocialRules
        where
            R: $reads<parts::SocialRules>,
        {
            listed!(SocialRules, $pinned);
            self.note(ContentPart::SocialRules);
            self.content.social_rules()
        }

        /// Families ([`ContentPart::FamilyRules`]).
        #[must_use]
        pub fn family_rules(&self) -> &'c FamilyRules
        where
            R: $reads<parts::FamilyRules>,
        {
            listed!(FamilyRules, $pinned);
            self.note(ContentPart::FamilyRules);
            self.content.family_rules()
        }

        /// NosBazaar ([`ContentPart::BazaarRules`]).
        #[must_use]
        pub fn bazaar_rules(&self) -> &'c BazaarRules
        where
            R: $reads<parts::BazaarRules>,
        {
            listed!(BazaarRules, $pinned);
            self.note(ContentPart::BazaarRules);
            self.content.bazaar_rules()
        }
    };
}

/// Fails to compile when `R` does not list `part` with the policy the accessor needs (a `ReadsNow` or `ReadsPinned`
/// implemented by hand, outside [`crate::declare_reads!`]).
macro_rules! listed {
    ($part:ident, $pinned:expr) => {
        const {
            assert!(
                declares(R::READS, ContentPart::$part, $pinned),
                "the reader's declaration does not list this part with this policy"
            );
        }
    };
}

/// The reader a view notes its reads for, and where.
#[derive(Clone, Copy)]
struct Noted<'c> {
    log: &'c ReadLog,
    reader: &'static str,
}

/// A version seen by a reader `R` ([`crate::declare_reads!`]): its accessors exist only for the parts `R` declared to
/// be read at the current version (`ReadAtUse` or `Reconcile`), so an undeclared read does not compile. Borrowed for
/// one step; allocates nothing.
///
/// With a [`ReadLog`], every accessor notes the reader, the part and the version; without one it costs one branch.
pub struct View<'c, R> {
    content: &'c Content,
    noted: Option<Noted<'c>>,
    reader: PhantomData<fn() -> R>,
}

impl<R> Clone for View<'_, R> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<R> Copy for View<'_, R> {}

impl<R> fmt::Debug for View<'_, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("View")
            .field("version", &self.content.version())
            .field("reader", &core::any::type_name::<R>())
            .finish_non_exhaustive()
    }
}

impl<'c, R: Declared> View<'c, R> {
    /// The view of a version, reads not noted.
    #[must_use]
    pub const fn new(content: &'c Content) -> Self {
        Self {
            content,
            noted: None,
            reader: PhantomData,
        }
    }

    /// The view of a version whose reads are noted in `log` for `reader`.
    #[must_use]
    pub const fn noted(content: &'c Content, log: &'c ReadLog, reader: &'static str) -> Self {
        Self {
            content,
            noted: Some(Noted { log, reader }),
            reader: PhantomData,
        }
    }

    /// The version it shows.
    #[must_use]
    pub const fn version(&self) -> ContentVersion {
        self.content.version()
    }

    fn note(&self, part: ContentPart) {
        if let Some(Noted { log, reader }) = self.noted {
            log.note(reader, part, false, self.content.version());
        }
    }

    /// A map's grid ([`ContentPart::MapGrid`]); none for a map the version does not define.
    #[must_use]
    pub fn grid(&self, map: MapId) -> Option<&'c Grid>
    where
        R: ReadsNow<parts::MapGrid>,
    {
        listed!(MapGrid, false);
        self.note(ContentPart::MapGrid);
        self.content.map(map).map(MapDef::grid)
    }

    /// The client map a map is drawn as ([`ContentPart::MapGrid`]).
    #[must_use]
    pub fn client_map(&self, map: MapId) -> Option<MapId>
    where
        R: ReadsNow<parts::MapGrid>,
    {
        listed!(MapGrid, false);
        self.note(ContentPart::MapGrid);
        self.content.map(map).map(MapDef::client_map)
    }

    /// A map's attributes: its name, music, flags and linked map ([`ContentPart::MapAttributes`]); none for a map the
    /// version does not define. They compare and show as the attributes alone, not the grid.
    #[must_use]
    pub fn map(&self, map: MapId) -> Option<MapAttributesRef<'c>>
    where
        R: ReadsNow<parts::MapAttributes>,
    {
        listed!(MapAttributes, false);
        self.note(ContentPart::MapAttributes);
        self.content.map(map).map(MapAttributesRef::new)
    }

    /// The portals on a map, in ID order ([`ContentPart::Portals`]).
    #[must_use]
    pub fn portals_on(&self, map: MapId) -> PortalsOn<'c>
    where
        R: ReadsNow<parts::Portals>,
    {
        listed!(Portals, false);
        self.note(ContentPart::Portals);
        self.content.portals_on(map)
    }

    /// A portal ([`ContentPart::Portals`]).
    #[must_use]
    pub fn portal(&self, id: PortalId) -> Option<&'c PortalDef>
    where
        R: ReadsNow<parts::Portals>,
    {
        listed!(Portals, false);
        self.note(ContentPart::Portals);
        self.content.portal(id)
    }

    /// The world settings ([`ContentPart::WorldSettings`]; the base speeds are [`View::base_speed`]). They compare and
    /// show as those settings alone, not the base speeds.
    #[must_use]
    pub fn world(&self) -> WorldSettingsRef<'c>
    where
        R: ReadsNow<parts::WorldSettings>,
    {
        listed!(WorldSettings, false);
        self.note(ContentPart::WorldSettings);
        WorldSettingsRef::new(self.content.world())
    }

    /// A class's base speed ([`ContentPart::BaseSpeed`]).
    #[must_use]
    pub fn base_speed(&self, class: Class) -> u8
    where
        R: ReadsNow<parts::BaseSpeed>,
    {
        listed!(BaseSpeed, false);
        self.note(ContentPart::BaseSpeed);
        self.content.world().base_speed(class)
    }

    data_accessors!(ReadsNow, false);
}

/// A version a reader `R` pinned, seen through the parts it declared `Pin` ([`ReadsPinned`]). Otherwise as [`View`].
pub struct PinnedView<'c, R> {
    content: &'c Content,
    noted: Option<Noted<'c>>,
    reader: PhantomData<fn() -> R>,
}

impl<R> Clone for PinnedView<'_, R> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<R> Copy for PinnedView<'_, R> {}

impl<R> fmt::Debug for PinnedView<'_, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PinnedView")
            .field("version", &self.content.version())
            .field("reader", &core::any::type_name::<R>())
            .finish_non_exhaustive()
    }
}

impl<'c, R: Declared> PinnedView<'c, R> {
    /// The view of a pinned version, reads not noted.
    #[must_use]
    pub const fn new(content: &'c Content) -> Self {
        Self {
            content,
            noted: None,
            reader: PhantomData,
        }
    }

    /// The view of a pinned version whose reads are noted in `log` for `reader`.
    #[must_use]
    pub const fn noted(content: &'c Content, log: &'c ReadLog, reader: &'static str) -> Self {
        Self {
            content,
            noted: Some(Noted { log, reader }),
            reader: PhantomData,
        }
    }

    /// The version it shows.
    #[must_use]
    pub const fn version(&self) -> ContentVersion {
        self.content.version()
    }

    fn note(&self, part: ContentPart) {
        if let Some(Noted { log, reader }) = self.noted {
            log.note(reader, part, true, self.content.version());
        }
    }

    /// A map's grid ([`ContentPart::MapGrid`]).
    #[must_use]
    pub fn grid(&self, map: MapId) -> Option<&'c Grid>
    where
        R: ReadsPinned<parts::MapGrid>,
    {
        listed!(MapGrid, true);
        self.note(ContentPart::MapGrid);
        self.content.map(map).map(MapDef::grid)
    }

    /// The client map a map is drawn as ([`ContentPart::MapGrid`]).
    #[must_use]
    pub fn client_map(&self, map: MapId) -> Option<MapId>
    where
        R: ReadsPinned<parts::MapGrid>,
    {
        listed!(MapGrid, true);
        self.note(ContentPart::MapGrid);
        self.content.map(map).map(MapDef::client_map)
    }

    /// A map's attributes ([`ContentPart::MapAttributes`]), as [`View::map`].
    #[must_use]
    pub fn map(&self, map: MapId) -> Option<MapAttributesRef<'c>>
    where
        R: ReadsPinned<parts::MapAttributes>,
    {
        listed!(MapAttributes, true);
        self.note(ContentPart::MapAttributes);
        self.content.map(map).map(MapAttributesRef::new)
    }

    /// The portals on a map, in ID order ([`ContentPart::Portals`]).
    #[must_use]
    pub fn portals_on(&self, map: MapId) -> PortalsOn<'c>
    where
        R: ReadsPinned<parts::Portals>,
    {
        listed!(Portals, true);
        self.note(ContentPart::Portals);
        self.content.portals_on(map)
    }

    /// A portal ([`ContentPart::Portals`]).
    #[must_use]
    pub fn portal(&self, id: PortalId) -> Option<&'c PortalDef>
    where
        R: ReadsPinned<parts::Portals>,
    {
        listed!(Portals, true);
        self.note(ContentPart::Portals);
        self.content.portal(id)
    }

    /// The world settings ([`ContentPart::WorldSettings`]), as [`View::world`].
    #[must_use]
    pub fn world(&self) -> WorldSettingsRef<'c>
    where
        R: ReadsPinned<parts::WorldSettings>,
    {
        listed!(WorldSettings, true);
        self.note(ContentPart::WorldSettings);
        WorldSettingsRef::new(self.content.world())
    }

    /// A class's base speed ([`ContentPart::BaseSpeed`]).
    #[must_use]
    pub fn base_speed(&self, class: Class) -> u8
    where
        R: ReadsPinned<parts::BaseSpeed>,
    {
        listed!(BaseSpeed, true);
        self.note(ContentPart::BaseSpeed);
        self.content.world().base_speed(class)
    }

    data_accessors!(ReadsPinned, true);
}

impl Content {
    /// This version seen by reader `R`, reads not noted.
    #[must_use]
    pub const fn view<R: Declared>(&self) -> View<'_, R> {
        View::new(self)
    }
}

/// What one reader read of one part since the log was cleared ([`ReadLog::records`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadRecord {
    /// The reader.
    pub reader: &'static str,
    /// The part.
    pub part: ContentPart,
    /// Whether the reader declared it `Pin` (read through a [`PinnedView`]).
    pub pinned: bool,
    /// How many reads.
    pub reads: u64,
    /// The oldest version read; none without reads.
    pub oldest: Option<ContentVersion>,
    /// The newest version read; none without reads.
    pub newest: Option<ContentVersion>,
}

/// One (reader, part) of a [`ReadLog`].
#[derive(Debug)]
struct Slot {
    reader: &'static str,
    part: ContentPart,
    pinned: bool,
    reads: Cell<u64>,
    /// `u64::MAX` before a read.
    oldest: Cell<u64>,
    /// 0 before a read.
    newest: Cell<u64>,
}

/// Which reader read which part at which versions, for the probe (decision D47): attached to a shard, every view the
/// shard builds notes its reads here. One slot per declared (reader, part), made up front: noting a read allocates
/// nothing. Owned by one thread (its counters are `Cell`s).
#[derive(Debug)]
pub struct ReadLog {
    slots: Box<[Slot]>,
    /// Reads of a (reader, part) the log has no slot for.
    stray: Cell<u64>,
    /// The first such read.
    first_stray: Cell<Option<(&'static str, ContentPart)>>,
}

impl ReadLog {
    /// A log with a slot for each declaration: the reader's name and what it reads (a registry's declarations).
    pub fn new<'a>(declarations: impl IntoIterator<Item = (&'static str, &'a ReadDeclaration)>) -> Self {
        let slots = declarations
            .into_iter()
            .map(|(reader, declaration)| Slot {
                reader,
                part: declaration.part,
                pinned: declaration.policy == ReloadPolicy::Pin,
                reads: Cell::new(0),
                oldest: Cell::new(u64::MAX),
                newest: Cell::new(0),
            })
            .collect();
        Self {
            slots,
            stray: Cell::new(0),
            first_stray: Cell::new(None),
        }
    }

    /// Notes a read.
    pub fn note(&self, reader: &'static str, part: ContentPart, pinned: bool, version: ContentVersion) {
        let slot = self
            .slots
            .iter()
            .find(|slot| slot.part == part && slot.pinned == pinned && slot.reader == reader);
        let Some(slot) = slot else {
            self.stray.set(self.stray.get().saturating_add(1));
            if self.first_stray.get().is_none() {
                self.first_stray.set(Some((reader, part)));
            }
            return;
        };
        let version = version.get();
        slot.reads.set(slot.reads.get().saturating_add(1));
        slot.oldest.set(slot.oldest.get().min(version));
        slot.newest.set(slot.newest.get().max(version));
    }

    /// Forgets every read.
    pub fn clear(&self) {
        for slot in &self.slots {
            slot.reads.set(0);
            slot.oldest.set(u64::MAX);
            slot.newest.set(0);
        }
        self.stray.set(0);
        self.first_stray.set(None);
    }

    /// What each declared (reader, part) read since the log was made or cleared, in declaration order.
    pub fn records(&self) -> impl Iterator<Item = ReadRecord> + '_ {
        self.slots.iter().map(|slot| {
            let read = slot.reads.get() > 0;
            ReadRecord {
                reader: slot.reader,
                part: slot.part,
                pinned: slot.pinned,
                reads: slot.reads.get(),
                oldest: read.then(|| ContentVersion::new(slot.oldest.get())),
                newest: read.then(|| ContentVersion::new(slot.newest.get())),
            }
        })
    }

    /// The reads of a (reader, part) no declaration names, and the first of them: views make these impossible, so any
    /// is a bug of the log's set-up.
    #[must_use]
    pub fn stray(&self) -> (u64, Option<(&'static str, ContentPart)>) {
        (self.stray.get(), self.first_stray.get())
    }
}
