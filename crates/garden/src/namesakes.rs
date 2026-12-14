//! The owner's namesakes: live people other than the owner's entity whose name or an alias is
//! alike one of its names, and their merge into it (`paseka-garden owner namesakes`).

use std::collections::BTreeSet;

use crate::decisions;
use crate::edge::names_alike;
use crate::model::{EntityId, EntityKind, UnixTime};
use crate::store::{self, MergeOrigin, Store, StoreError};

/// Current facts a namesake may have for [`merge`] to take it by default; one with more may be
/// another person.
pub const MAX_FACTS: usize = 1;

/// The reason the merge journal keeps for a merge of [`merge`].
const REASON: &str = "owner namesake";

/// What a run of [`merge`] did with one namesake.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fate {
    /// Within the bound, left by a dry run.
    Mergeable,
    /// Over the bound, left.
    OverBound,
    /// Merged into the owner's entity by this row of the merge journal.
    Merged(i64),
    /// The store refused the merge, for this reason; left.
    Refused(String),
}

/// One namesake of the owner and what a run did with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Namesake {
    /// The namesake's entity.
    pub id: EntityId,
    /// Its current facts before the run ([`Store::current_count`]).
    pub facts: usize,
    /// What the run did with it.
    pub fate: Fate,
}

/// The owner's namesakes by id: the live entities of kind person other than [`store::OWNER`]
/// with a name or an alias alike the name or an alias of [`store::OWNER`] on a level of the
/// edge's name resolution: equal, an equal transliteration, or one edit apart.
///
/// # Errors
///
/// [`StoreError::NotFound`] when the store has no entity [`store::OWNER`]; SQLite errors.
pub fn find(store: &Store) -> Result<Vec<EntityId>, StoreError> {
    let owner_id = EntityId(store::OWNER.to_owned());
    let owner = store
        .entity(&owner_id)?
        .ok_or_else(|| StoreError::NotFound(format!("entity {}", store::OWNER)))?;
    let ids: BTreeSet<EntityId> = store
        .entity_names()?
        .into_iter()
        .filter(|(id, kind, name)| {
            *kind == EntityKind::Person && *id != owner_id && names_alike(&owner, name)
        })
        .map(|(id, _, _)| id)
        .collect();
    Ok(ids.into_iter().collect())
}

/// Every namesake of [`find`] and, with `apply`, the merge at `at` of each with at most
/// `max_facts` current facts into [`store::OWNER`] by [`Store::merge_entities`], asked by the
/// owner. A refused merge is reported and the run goes on; without `apply` nothing changes.
///
/// # Errors
///
/// As [`find`]; a failure of the store other than a refused merge, which stops the run after
/// the merges before it.
pub fn merge(
    store: &mut Store,
    max_facts: usize,
    apply: bool,
    at: UnixTime,
) -> Result<Vec<Namesake>, StoreError> {
    let owner = EntityId(store::OWNER.to_owned());
    let origin = MergeOrigin {
        by: decisions::OWNER.to_owned(),
        judge: None,
        reason: Some(REASON.to_owned()),
    };
    let mut out = Vec::new();
    for id in find(store)? {
        let facts = store.current_count(&id)?;
        let fate = if facts > max_facts {
            Fate::OverBound
        } else if !apply {
            Fate::Mergeable
        } else {
            match store.merge_entities(&id, &owner, &origin, at) {
                Ok(merged) => Fate::Merged(merged.id),
                Err(StoreError::Invalid(why)) => Fate::Refused(why),
                Err(e) => return Err(e),
            }
        };
        out.push(Namesake { id, facts, fate });
    }
    Ok(out)
}

/// The report of a run: the line `namesakes <n> mergeable <n> merged <n> refused <n>
/// over_bound <n>`, then one line per namesake, `<id> facts <n>` and its fate.
pub fn lines(run: &[Namesake]) -> Vec<String> {
    let count = |want: fn(&Fate) -> bool| run.iter().filter(|n| want(&n.fate)).count();
    let mut out = vec![format!(
        "namesakes {} mergeable {} merged {} refused {} over_bound {}",
        run.len(),
        count(|f| *f == Fate::Mergeable),
        count(|f| matches!(f, Fate::Merged(_))),
        count(|f| matches!(f, Fate::Refused(_))),
        count(|f| *f == Fate::OverBound),
    )];
    out.extend(run.iter().map(|n| {
        let fate = match &n.fate {
            Fate::Mergeable => "mergeable".to_owned(),
            Fate::OverBound => "over_bound".to_owned(),
            Fate::Merged(id) => format!("merged {id}"),
            Fate::Refused(why) => format!("refused {why}"),
        };
        format!("{} facts {} {fate}", n.id.0, n.facts)
    }));
    out
}
