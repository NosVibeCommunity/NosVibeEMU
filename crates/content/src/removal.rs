//! The removal check of item definitions (`docs/spec/content/reload.md` §2; plan §7.3, decisions D42 and D67).
//!
//! A removed item's saved instances stay where they are and become inert. The dry run counts them per removed vnum;
//! in development a removal is a warning, in production a removal with saved instances is refused unless the change
//! names a data migration, and Phase 4 has none (Phase 6 brings the first). A removal whose saved instances cannot be
//! counted is treated as one with saved instances: production refuses what it cannot show to be safe. Cards, skills
//! and monsters are not here: validation refuses their removal while a definition names them.

use ids::ItemVnum;

/// What the host does with the removed items of a candidate.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemRemoval {
    /// One line per removed item with saved instances, or not counted.
    pub warnings: Vec<String>,
    /// Why production refuses the change; none when it may go on.
    pub refused: Option<String>,
}

/// The removal check of `removed` (the diff's removed items) with the saved instances of each (`None`: they could not
/// be counted), in production or not.
#[must_use]
pub fn item_removal(removed: &[ItemVnum], saved: Option<&[(ItemVnum, u64)]>, production: bool) -> ItemRemoval {
    let mut check = ItemRemoval::default();
    if removed.is_empty() {
        return check;
    }
    let mut kept = 0u64;
    for &item in removed {
        let count = saved.map(|saved| {
            saved
                .iter()
                .filter(|(vnum, _)| *vnum == item)
                .map(|&(_, count)| count)
                .sum::<u64>()
        });
        match count {
            Some(0) => {}
            Some(count) => {
                kept = kept.saturating_add(count);
                check.warnings.push(format!(
                    "item {item} is removed: {count} saved instance(s) of it stay inert (they add nothing and cannot be \
                     worn or used)"
                ));
            }
            None => check.warnings.push(format!(
                "item {item} is removed: its saved instances could not be counted; they stay inert"
            )),
        }
    }
    if production && (saved.is_none() || kept > 0) {
        check.refused = Some(
            "production refuses removing item definitions with saved instances (or whose instances cannot be \
             counted) unless the change names a data migration, and there is none yet"
                .to_owned(),
        );
    }
    check
}
