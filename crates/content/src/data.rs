//! The tables of the game-data kinds of format 2 (`docs/plan/phase-4.md`, "Kinds, files and parts"): items, monsters,
//! the upgrade files and the class constants. Each is an `Arc` a version shares with the versions that did not change
//! it: a large kind's table is its files' chunks (D58), a one-document kind's table is what its file was read as.

use crate::chunk::{Chunk, ChunkedTable, HeapBytes as _, NumberedId};
use crate::digest::Fnv1a;
use crate::kinds::bazaar::BazaarRules;
use crate::kinds::card::CardDef;
use crate::kinds::class::Classes;
use crate::kinds::companion::Companions;
use crate::kinds::dialog::Dialogs;
use crate::kinds::drop::{MapDrops, MonsterDrops};
use crate::kinds::family::FamilyRules;
use crate::kinds::formula::Formula;
use crate::kinds::item::ItemDef;
use crate::kinds::monster::MonsterDef;
use crate::kinds::progression::Progression;
use crate::kinds::recipe::Recipes;
use crate::kinds::rules::UpgradeRules;
use crate::kinds::shop::{MapShops, Shops};
use crate::kinds::skill::SkillDef;
use crate::kinds::social::SocialRules;
use crate::kinds::spawn::{MapSpawns, Spawns};
use crate::kinds::specialist::Specialists;
use crate::kinds::text::{Templates, TextChunk, TextFile, Texts};
use crate::kinds::upgrade::{Cellons, Runes, Shells, TattooEffects, Tattoos};
use crate::table::{Definition, Same};
use core::fmt::Write as _;
use effects::Coverage;
use std::sync::Arc;

/// The game-data tables of a version.
#[derive(Clone, Debug)]
pub(crate) struct Data {
    pub items: Arc<ChunkedTable<ItemDef>>,
    pub cards: Arc<ChunkedTable<CardDef>>,
    pub skills: Arc<ChunkedTable<SkillDef>>,
    pub monsters: Arc<ChunkedTable<MonsterDef>>,
    pub shells: Arc<Shells>,
    pub runes: Arc<Runes>,
    pub cellons: Arc<Cellons>,
    pub tattoos: Arc<Tattoos>,
    pub classes: Arc<Classes>,
    pub formula: Arc<Formula>,
    pub texts: Arc<Texts>,
    /// Every map's placements (format 3, D80).
    pub spawns: Arc<Spawns>,
    /// The monsters' drop lists.
    pub drops: Arc<ChunkedTable<MonsterDrops>>,
    /// The map drops.
    pub map_drops: Arc<MapDrops>,
    /// The progression tables and constants.
    pub progression: Arc<Progression>,
    /// The specialist cards' rules and tables (format 4, D125).
    pub specialists: Arc<Specialists>,
    /// The companions' rules and tables.
    pub companions: Arc<Companions>,
    /// What each NPC dialog's buttons send (format 5, D131).
    pub dialogs: Arc<Dialogs>,
    /// The NPC shops (D135).
    pub shops: Arc<Shops>,
    /// The crafting recipes (D137).
    pub recipes: Arc<Recipes>,
    /// The equipment upgrade rules (D146).
    pub upgrade_rules: Arc<UpgradeRules>,
    /// Chat, groups, friends and notes (format 6, D168).
    pub social_rules: Arc<SocialRules>,
    /// Families.
    pub family_rules: Arc<FamilyRules>,
    /// NosBazaar.
    pub bazaar_rules: Arc<BazaarRules>,
    /// The coverage report: how often the content's slots use each server id (a derived index of the items, cards,
    /// skills, monsters and runes, rebuilt when one of them is new).
    pub coverage: Arc<Coverage>,
    /// The tattoo skills' slots decoded as tattoos (a derived index of the skills and the tattoo designs, rebuilt with
    /// the coverage report, which counts them).
    pub tattoo_effects: Arc<TattooEffects>,
    /// What the definitions name and the content lacks, reported rather than refused (`references::check`).
    pub gaps: Arc<Gaps>,
}

/// What the definitions name and the content does not hold, reported rather than refused: the client's own data names
/// texts its language files lack and monsters and cards its data lacks (`docs/spec/content/format.md` §3, "Gaps").
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Gaps {
    /// The texts definitions and templates name that `uk` lacks, sorted, each once, with how many names use each.
    pub texts: Box<[(ids::TextKey, u32)]>,
    /// The definitions effect slots name that the content lacks (kind and ID), sorted, each once, with how many slots
    /// name each.
    pub definitions: Box<[(crate::reload::ContentKind, u32, u32)]>,
    /// The specialist skills whose `upgrade_type` is no card's morph (format 4: the client's own data has some), sorted.
    pub cardless_skills: Box<[ids::SkillVnum]>,
    /// The dialogs NPC placements name that `dialogs.toml` lacks, sorted, each once (format 5: the client may still
    /// show them; a request at such an NPC is refused). None when the content has no dialog at all.
    pub missing_dialogs: Box<[u32]>,
}

impl Gaps {
    /// How many effect slots name the definition `id` of `kind` that the content lacks (0 when it is no gap).
    #[must_use]
    pub fn definition_uses(&self, kind: crate::reload::ContentKind, id: u32) -> u32 {
        self.definitions
            .binary_search_by(|&(k, i, _)| (k, i).cmp(&(kind, id)))
            .ok()
            .and_then(|index| self.definitions.get(index))
            .map_or(0, |&(_, _, uses)| uses)
    }

    /// Whether nothing is missing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.texts.is_empty()
            && self.definitions.is_empty()
            && self.cardless_skills.is_empty()
            && self.missing_dialogs.is_empty()
    }
}

/// The digest of each game-data table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DataDigests {
    pub items: u64,
    pub cards: u64,
    pub skills: u64,
    pub monsters: u64,
    pub shells: u64,
    pub runes: u64,
    pub cellons: u64,
    pub tattoos: u64,
    pub classes: u64,
    pub formula: u64,
    pub texts: u64,
    pub spawns: u64,
    pub drops: u64,
    pub map_drops: u64,
    pub progression: u64,
    pub specialists: u64,
    pub companions: u64,
    pub dialogs: u64,
    pub shops: u64,
    pub recipes: u64,
    pub upgrade_rules: u64,
    pub social_rules: u64,
    pub family_rules: u64,
    pub bazaar_rules: u64,
}

/// What the files of a candidate were read as, before the whole-candidate checks: the chunks of each large kind and
/// each one-document kind (none when its file is absent).
#[derive(Debug, Default)]
pub(crate) struct DataSources {
    pub items: Vec<Arc<Chunk<ItemDef>>>,
    pub cards: Vec<Arc<Chunk<CardDef>>>,
    pub skills: Vec<Arc<Chunk<SkillDef>>>,
    pub monsters: Vec<Arc<Chunk<MonsterDef>>>,
    pub shells: Option<Arc<Shells>>,
    pub runes: Option<Arc<Runes>>,
    pub cellons: Option<Arc<Cellons>>,
    pub tattoos: Option<Arc<Tattoos>>,
    pub classes: Option<Arc<Classes>>,
    pub formula: Option<Arc<Formula>>,
    pub texts: Vec<TextFile>,
    pub templates: Option<Arc<Templates>>,
    pub spawns: Vec<Arc<MapSpawns>>,
    pub drops: Vec<Arc<Chunk<MonsterDrops>>>,
    pub map_drops: Option<Arc<MapDrops>>,
    pub progression: Option<Arc<Progression>>,
    pub specialists: Option<Arc<Specialists>>,
    pub companions: Option<Arc<Companions>>,
    pub dialogs: Option<Arc<Dialogs>>,
    pub shops: Vec<Arc<MapShops>>,
    pub recipes: Option<Arc<Recipes>>,
    pub upgrade_rules: Option<Arc<UpgradeRules>>,
    pub social_rules: Option<Arc<SocialRules>>,
    pub family_rules: Option<Arc<FamilyRules>>,
    pub bazaar_rules: Option<Arc<BazaarRules>>,
}

impl Data {
    /// The tables of the sources (checked by the caller): an absent file is an empty table. The texts are `base`'s
    /// when they are its very files and templates: their report compares every language with `uk`, which a reload
    /// that changed no text file need not do again.
    pub(crate) fn new(sources: DataSources, base: Option<&Self>) -> Self {
        let templates = sources.templates.unwrap_or_default();
        let texts = match base {
            Some(base) if base.texts.same_sources(&sources.texts, &templates) => Arc::clone(&base.texts),
            _ => Arc::new(Texts::new(sources.texts, templates)),
        };
        let mut data = Self {
            items: reuse_or_build(sources.items, base.map(|b| &b.items)),
            cards: reuse_or_build(sources.cards, base.map(|b| &b.cards)),
            skills: reuse_or_build(sources.skills, base.map(|b| &b.skills)),
            monsters: reuse_or_build(sources.monsters, base.map(|b| &b.monsters)),
            shells: sources.shells.unwrap_or_default(),
            runes: sources.runes.unwrap_or_default(),
            cellons: sources.cellons.unwrap_or_default(),
            tattoos: sources.tattoos.unwrap_or_default(),
            classes: sources.classes.unwrap_or_default(),
            formula: sources.formula.unwrap_or_default(),
            texts,
            spawns: match base {
                // The placements index of 15,000 rows is the base's while every file is.
                Some(base) if base.spawns.files_are(&sources.spawns) => Arc::clone(&base.spawns),
                _ => Arc::new(Spawns::new(sources.spawns)),
            },
            drops: reuse_or_build(sources.drops, base.map(|b| &b.drops)),
            map_drops: sources.map_drops.unwrap_or_default(),
            progression: sources.progression.unwrap_or_default(),
            specialists: sources.specialists.unwrap_or_default(),
            companions: sources.companions.unwrap_or_default(),
            dialogs: sources.dialogs.unwrap_or_default(),
            shops: Arc::new(Shops::new(sources.shops)),
            recipes: sources.recipes.unwrap_or_default(),
            upgrade_rules: sources.upgrade_rules.unwrap_or_default(),
            social_rules: sources.social_rules.unwrap_or_default(),
            family_rules: sources.family_rules.unwrap_or_default(),
            bazaar_rules: sources.bazaar_rules.unwrap_or_default(),
            coverage: Arc::default(),
            tattoo_effects: Arc::default(),
            gaps: Arc::default(),
        };
        let same_tattoos = base
            .is_some_and(|base| Arc::ptr_eq(&data.skills, &base.skills) && Arc::ptr_eq(&data.tattoos, &base.tattoos));
        let same_coverage = same_tattoos
            && base.is_some_and(|base| {
                Arc::ptr_eq(&data.items, &base.items)
                    && Arc::ptr_eq(&data.cards, &base.cards)
                    && Arc::ptr_eq(&data.monsters, &base.monsters)
                    && Arc::ptr_eq(&data.runes, &base.runes)
            });
        if same_coverage && let Some(base) = base {
            data.coverage = Arc::clone(&base.coverage);
            data.tattoo_effects = Arc::clone(&base.tattoo_effects);
        } else {
            let (coverage, tattoo_effects) = data.coverage(if same_tattoos {
                base.map(|b| &b.tattoo_effects)
            } else {
                None
            });
            data.coverage = Arc::new(coverage);
            data.tattoo_effects = tattoo_effects;
        }
        data
    }

    /// The coverage report of its tables (every chunk's counts, the runes' and the tattoo skills' as tattoos, merged)
    /// and the tattoo skills' slots it counted.
    fn coverage(&self, reuse_tattoos: Option<&Arc<TattooEffects>>) -> (Coverage, Arc<TattooEffects>) {
        let mut coverage = Coverage::new();
        for chunk in self.items.chunks() {
            coverage.merge(chunk.coverage());
        }
        for chunk in self.cards.chunks() {
            coverage.merge(chunk.coverage());
        }
        for chunk in self.skills.chunks() {
            coverage.merge(chunk.coverage());
        }
        for chunk in self.monsters.chunks() {
            coverage.merge(chunk.coverage());
        }
        coverage.merge(self.runes.coverage());
        let tattoos = match reuse_tattoos {
            Some(existing) => {
                existing.count_into(&mut coverage);
                Arc::clone(existing)
            }
            None => {
                let skills = &self.skills;
                Arc::new(TattooEffects::build(
                    &self.tattoos,
                    |skill| skills.get(skill).map(|def| &*def.effects),
                    &mut coverage,
                ))
            }
        };
        (coverage, tattoos)
    }

    /// Every table empty: content with no game data.
    pub(crate) fn empty() -> Self {
        Self::new(DataSources::default(), None)
    }

    /// The digest of each table.
    pub(crate) fn digests(&self) -> DataDigests {
        DataDigests {
            items: self.items.digest(),
            cards: self.cards.digest(),
            skills: self.skills.digest(),
            monsters: self.monsters.digest(),
            shells: debug_digest(&*self.shells),
            runes: debug_digest(&*self.runes),
            cellons: debug_digest(&*self.cellons),
            tattoos: debug_digest(&*self.tattoos),
            classes: debug_digest(&*self.classes),
            formula: debug_digest(&*self.formula),
            texts: self.texts.digest(),
            spawns: self.spawns.digest(),
            drops: self.drops.digest(),
            map_drops: self.map_drops.digest(),
            progression: debug_digest(&*self.progression),
            specialists: debug_digest(&*self.specialists),
            companions: debug_digest(&*self.companions),
            dialogs: debug_digest(&*self.dialogs),
            shops: debug_digest(&*self.shops),
            recipes: debug_digest(&*self.recipes),
            upgrade_rules: debug_digest(&*self.upgrade_rules),
            social_rules: debug_digest(&*self.social_rules),
            family_rules: debug_digest(&*self.family_rules),
            bazaar_rules: debug_digest(&*self.bazaar_rules),
        }
    }

    /// Each table that is equal to `base`'s replaced by `base`'s own `Arc` (with its digest): a large kind whose
    /// chunks are all `base`'s, or a one-document kind whose definitions are equal.
    pub(crate) fn share(self, base: &Self, base_digests: DataDigests) -> (Self, DataDigests) {
        let mut data = Self {
            items: equal_chunks(self.items, &base.items),
            cards: equal_chunks(self.cards, &base.cards),
            skills: equal_chunks(self.skills, &base.skills),
            monsters: equal_chunks(self.monsters, &base.monsters),
            shells: whole(self.shells, &base.shells),
            runes: whole(self.runes, &base.runes),
            cellons: whole(self.cellons, &base.cellons),
            tattoos: whole(self.tattoos, &base.tattoos),
            classes: whole(self.classes, &base.classes),
            formula: whole(self.formula, &base.formula),
            texts: if self.texts.same_chunks(&base.texts) {
                Arc::clone(&base.texts)
            } else {
                self.texts
            },
            spawns: if self.spawns.same_files(&base.spawns) {
                Arc::clone(&base.spawns)
            } else {
                // Every file equal to the base's (a file rewritten in other words) is the base's table itself.
                let shared = self.spawns.sharing(&base.spawns);
                if shared.same_files(&base.spawns) {
                    Arc::clone(&base.spawns)
                } else {
                    Arc::new(shared)
                }
            },
            drops: equal_chunks(self.drops, &base.drops),
            map_drops: whole(self.map_drops, &base.map_drops),
            progression: whole(self.progression, &base.progression),
            specialists: whole(self.specialists, &base.specialists),
            companions: whole(self.companions, &base.companions),
            dialogs: whole(self.dialogs, &base.dialogs),
            shops: whole(self.shops, &base.shops),
            recipes: whole(self.recipes, &base.recipes),
            upgrade_rules: whole(self.upgrade_rules, &base.upgrade_rules),
            social_rules: whole(self.social_rules, &base.social_rules),
            family_rules: whole(self.family_rules, &base.family_rules),
            bazaar_rules: whole(self.bazaar_rules, &base.bazaar_rules),
            coverage: self.coverage,
            tattoo_effects: self.tattoo_effects,
            gaps: if self.gaps == base.gaps {
                Arc::clone(&base.gaps)
            } else {
                self.gaps
            },
        };
        data.keep_coverage(base);
        let digests = DataDigests {
            items: if Arc::ptr_eq(&data.items, &base.items) {
                base_digests.items
            } else {
                data.items.digest()
            },
            cards: if Arc::ptr_eq(&data.cards, &base.cards) {
                base_digests.cards
            } else {
                data.cards.digest()
            },
            skills: if Arc::ptr_eq(&data.skills, &base.skills) {
                base_digests.skills
            } else {
                data.skills.digest()
            },
            monsters: if Arc::ptr_eq(&data.monsters, &base.monsters) {
                base_digests.monsters
            } else {
                data.monsters.digest()
            },
            shells: shared_digest(&data.shells, &base.shells, base_digests.shells),
            runes: shared_digest(&data.runes, &base.runes, base_digests.runes),
            cellons: shared_digest(&data.cellons, &base.cellons, base_digests.cellons),
            tattoos: shared_digest(&data.tattoos, &base.tattoos, base_digests.tattoos),
            classes: shared_digest(&data.classes, &base.classes, base_digests.classes),
            formula: shared_digest(&data.formula, &base.formula, base_digests.formula),
            texts: if Arc::ptr_eq(&data.texts, &base.texts) {
                base_digests.texts
            } else {
                data.texts.digest()
            },
            spawns: if Arc::ptr_eq(&data.spawns, &base.spawns) {
                base_digests.spawns
            } else {
                data.spawns.digest()
            },
            drops: if Arc::ptr_eq(&data.drops, &base.drops) {
                base_digests.drops
            } else {
                data.drops.digest()
            },
            map_drops: if Arc::ptr_eq(&data.map_drops, &base.map_drops) {
                base_digests.map_drops
            } else {
                data.map_drops.digest()
            },
            progression: shared_digest(&data.progression, &base.progression, base_digests.progression),
            specialists: shared_digest(&data.specialists, &base.specialists, base_digests.specialists),
            companions: shared_digest(&data.companions, &base.companions, base_digests.companions),
            dialogs: shared_digest(&data.dialogs, &base.dialogs, base_digests.dialogs),
            shops: shared_digest(&data.shops, &base.shops, base_digests.shops),
            recipes: shared_digest(&data.recipes, &base.recipes, base_digests.recipes),
            upgrade_rules: shared_digest(&data.upgrade_rules, &base.upgrade_rules, base_digests.upgrade_rules),
            social_rules: shared_digest(&data.social_rules, &base.social_rules, base_digests.social_rules),
            family_rules: shared_digest(&data.family_rules, &base.family_rules, base_digests.family_rules),
            bazaar_rules: shared_digest(&data.bazaar_rules, &base.bazaar_rules, base_digests.bazaar_rules),
        };
        (data, digests)
    }

    /// Takes `base`'s coverage report and tattoo effects when every table they are computed from is `base`'s (D55: an
    /// index whose inputs did not change is kept).
    fn keep_coverage(&mut self, base: &Self) {
        let unchanged = Arc::ptr_eq(&self.items, &base.items)
            && Arc::ptr_eq(&self.cards, &base.cards)
            && Arc::ptr_eq(&self.skills, &base.skills)
            && Arc::ptr_eq(&self.monsters, &base.monsters)
            && Arc::ptr_eq(&self.runes, &base.runes)
            && Arc::ptr_eq(&self.tattoos, &base.tattoos);
        if unchanged {
            self.coverage = Arc::clone(&base.coverage);
        }
        if Arc::ptr_eq(&self.skills, &base.skills) && Arc::ptr_eq(&self.tattoos, &base.tattoos) {
            self.tattoo_effects = Arc::clone(&base.tattoo_effects);
        }
    }

    /// For a rollback: every chunk and table equal to `other`'s becomes `other`'s.
    pub(crate) fn share_with(&mut self, other: &Self, digests: &mut DataDigests, theirs: DataDigests) {
        let items = Arc::new(self.items.sharing(&other.items));
        self.items = chunked(items, &other.items);
        let cards = Arc::new(self.cards.sharing(&other.cards));
        self.cards = chunked(cards, &other.cards);
        let skills = Arc::new(self.skills.sharing(&other.skills));
        self.skills = chunked(skills, &other.skills);
        let monsters = Arc::new(self.monsters.sharing(&other.monsters));
        self.monsters = chunked(monsters, &other.monsters);
        macro_rules! take {
            ($($field:ident),*) => {$(
                if self.$field.same(&other.$field) {
                    self.$field = Arc::clone(&other.$field);
                    digests.$field = theirs.$field;
                }
            )*};
        }
        take!(
            shells,
            runes,
            cellons,
            tattoos,
            classes,
            formula,
            progression,
            specialists,
            companions,
            dialogs,
            shops,
            recipes,
            upgrade_rules,
            social_rules,
            family_rules,
            bazaar_rules
        );
        if self.map_drops.same(&other.map_drops) {
            self.map_drops = Arc::clone(&other.map_drops);
            digests.map_drops = theirs.map_drops;
        }
        let drops = Arc::new(self.drops.sharing(&other.drops));
        self.drops = chunked(drops, &other.drops);
        digests.drops = self.drops.digest();
        let spawns = self.spawns.sharing(&other.spawns);
        if spawns.same_files(&other.spawns) {
            self.spawns = Arc::clone(&other.spawns);
            digests.spawns = theirs.spawns;
        } else {
            self.spawns = Arc::new(spawns);
            digests.spawns = self.spawns.digest();
        }
        if self.texts.same_chunks(&other.texts) {
            self.texts = Arc::clone(&other.texts);
            digests.texts = theirs.texts;
        }
        digests.items = self.items.digest();
        digests.cards = self.cards.digest();
        digests.skills = self.skills.digest();
        digests.monsters = self.monsters.digest();
        self.keep_coverage(other);
    }

    /// Every shared allocation it holds: its address and its bytes.
    pub(crate) fn pieces(&self, add: &mut dyn FnMut(usize, usize)) {
        chunk_pieces(&self.items, add);
        chunk_pieces(&self.cards, add);
        chunk_pieces(&self.skills, add);
        chunk_pieces(&self.monsters, add);
        add(
            address(&self.texts),
            size_of::<Texts>() + size_of_val(self.texts.files()),
        );
        for (_, chunk) in self.texts.files() {
            add(address(chunk), size_of::<TextChunk>() + chunk.heap_bytes());
        }
        add(
            address(self.texts.templates_arc()),
            size_of_val(self.texts.templates().all()),
        );
        add(
            address(&self.coverage),
            size_of::<Coverage>() + effects::ServerId::COUNT * size_of::<u32>(),
        );
        add(
            address(&self.tattoo_effects),
            size_of::<TattooEffects>() + self.tattoo_effects.heap_bytes(),
        );
        add(address(&self.shells), size_of::<Shells>() + self.shells.heap_bytes());
        add(address(&self.runes), size_of::<Runes>() + self.runes.heap_bytes());
        add(address(&self.cellons), size_of::<Cellons>() + self.cellons.heap_bytes());
        add(address(&self.tattoos), size_of::<Tattoos>() + self.tattoos.heap_bytes());
        add(address(&self.classes), size_of::<Classes>() + self.classes.heap_bytes());
        add(address(&self.formula), size_of::<Formula>() + self.formula.heap_bytes());
        add(address(&self.spawns), size_of::<Spawns>() + self.spawns.index_bytes());
        for file in self.spawns.files() {
            add(address(file), size_of::<MapSpawns>() + file.heap_bytes());
        }
        chunk_pieces(&self.drops, add);
        add(
            address(&self.map_drops),
            size_of::<MapDrops>() + self.map_drops.heap_bytes(),
        );
        add(
            address(&self.progression),
            size_of::<Progression>() + self.progression.heap_bytes(),
        );
        add(
            address(&self.specialists),
            size_of::<Specialists>() + self.specialists.heap_bytes(),
        );
        add(
            address(&self.companions),
            size_of::<Companions>() + self.companions.heap_bytes(),
        );
        add(address(&self.dialogs), size_of::<Dialogs>() + self.dialogs.heap_bytes());
        add(address(&self.shops), size_of::<Shops>() + self.shops.heap_bytes());
        add(address(&self.recipes), size_of::<Recipes>() + self.recipes.heap_bytes());
        add(
            address(&self.upgrade_rules),
            size_of::<UpgradeRules>() + self.upgrade_rules.heap_bytes(),
        );
        add(
            address(&self.social_rules),
            size_of::<SocialRules>() + self.social_rules.heap_bytes(),
        );
        add(
            address(&self.family_rules),
            size_of::<FamilyRules>() + self.family_rules.heap_bytes(),
        );
        add(
            address(&self.bazaar_rules),
            size_of::<BazaarRules>() + self.bazaar_rules.heap_bytes(),
        );
    }

    /// The digest over the tables' digests, in a fixed order.
    pub(crate) fn version_digest(digests: &DataDigests, into: &mut Fnv1a) {
        let DataDigests {
            items,
            cards,
            skills,
            monsters,
            shells,
            runes,
            cellons,
            tattoos,
            classes,
            formula,
            texts,
            spawns,
            drops,
            map_drops,
            progression,
            specialists,
            companions,
            dialogs,
            shops,
            recipes,
            upgrade_rules,
            social_rules,
            family_rules,
            bazaar_rules,
        } = digests;
        let _ = write!(
            into,
            " items {items:016x} cards {cards:016x} skills {skills:016x} monsters {monsters:016x} shells {shells:016x} \
             runes {runes:016x} cellons {cellons:016x} tattoos {tattoos:016x} classes {classes:016x} formula {formula:016x} \
             texts {texts:016x} \
             spawns {spawns:016x} drops {drops:016x} map drops {map_drops:016x} progression {progression:016x} \
             specialists {specialists:016x} companions {companions:016x} dialogs {dialogs:016x} shops {shops:016x} \
             recipes {recipes:016x} upgrade rules {upgrade_rules:016x} social rules {social_rules:016x} \
             family rules {family_rules:016x} bazaar rules {bazaar_rules:016x}"
        );
    }
}

/// Reuses `base` when `chunks` holds the exact same chunk allocations (avoiding sorting and re-digesting).
fn reuse_or_build<D: Definition>(
    chunks: Vec<Arc<Chunk<D>>>,
    base: Option<&Arc<ChunkedTable<D>>>,
) -> Arc<ChunkedTable<D>>
where
    D::Id: NumberedId,
{
    if let Some(base) = base
        && base.chunks().len() == chunks.len()
        && base.chunks().iter().zip(&chunks).all(|(a, b)| Arc::ptr_eq(a, b))
    {
        return Arc::clone(base);
    }
    Arc::new(ChunkedTable::new(chunks))
}

/// The table of `new`'s chunks, each equal to `base`'s of the same thousands taken from `base` (D35: equality decides;
/// only the chunks of changed files are compared), or `base`'s table when every chunk is then its own.
fn equal_chunks<D: Definition + Same>(new: Arc<ChunkedTable<D>>, base: &Arc<ChunkedTable<D>>) -> Arc<ChunkedTable<D>>
where
    D::Id: NumberedId,
{
    if new.same_chunks(base) {
        return Arc::clone(base);
    }
    chunked(Arc::new(new.sharing(base)), base)
}

/// The table of `new`'s chunks, or `base`'s when it holds the very same chunks.
fn chunked<D: Definition>(new: Arc<ChunkedTable<D>>, base: &Arc<ChunkedTable<D>>) -> Arc<ChunkedTable<D>>
where
    D::Id: NumberedId,
{
    if new.same_chunks(base) { Arc::clone(base) } else { new }
}

/// `base` when `new` is equal to it, else `new`.
fn whole<T: Same>(new: Arc<T>, base: &Arc<T>) -> Arc<T> {
    if Arc::ptr_eq(&new, base) || new.same(base) {
        Arc::clone(base)
    } else {
        new
    }
}

/// The digest `new` will have: `base`'s when it is shared, else its own.
fn shared_digest<T: Same + core::fmt::Debug>(new: &Arc<T>, base: &Arc<T>, theirs: u64) -> u64 {
    if Arc::ptr_eq(new, base) || new.same(base) {
        theirs
    } else {
        debug_digest(&**new)
    }
}

/// FNV-1a over a table's debug text.
fn debug_digest(table: &dyn core::fmt::Debug) -> u64 {
    let mut digest = Fnv1a::new();
    let _ = write!(digest, "{table:?}");
    digest.finish()
}

/// The pieces of a large kind: each chunk once, and the table's chunk list.
fn chunk_pieces<D: Definition + crate::chunk::HeapBytes>(
    table: &Arc<ChunkedTable<D>>,
    add: &mut dyn FnMut(usize, usize),
) where
    D::Id: NumberedId,
{
    add(address(table), size_of_val(table.chunks()));
    for chunk in table.chunks() {
        add(address(chunk), chunk.heap_bytes());
    }
}

/// The address of an `Arc`'s allocation.
fn address<T: ?Sized>(arc: &Arc<T>) -> usize {
    Arc::as_ptr(arc).cast::<u8>().addr()
}
