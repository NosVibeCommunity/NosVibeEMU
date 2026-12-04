//! [`View`] and [`PinnedView`]: a reader's way into a version, with only the parts it declared
//! (`docs/spec/content/reload.md` §3, decision D38); [`ReadLog`]: which reader read which part at which version, for
//! the probe (decision D47).

use crate::grid::Grid;
use crate::index::PortalsOn;
use crate::kinds::map::{MapAttributesRef, MapDef};
use crate::kinds::portal::PortalDef;
use crate::kinds::world::WorldSettingsRef;
use crate::parts::{self, Declared, ReadsNow, ReadsPinned};
use crate::reload::{ContentPart, ReadDeclaration, ReloadPolicy, declares};
use crate::version::{Content, ContentVersion};
use core::cell::Cell;
use core::fmt;
use core::marker::PhantomData;
use ids::{Class, MapId, PortalId};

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
