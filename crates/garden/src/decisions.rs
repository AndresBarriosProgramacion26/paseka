//! The owner's decision journal (ADR-0178 section 10): one append-only row of
//! `decision_journal` per merge, unmerge, place verdict and forget the owner made, written in the
//! unit of work of the decision. Its payload names entities, places and seedbed records by stable
//! keys that survive a rebuild of the garden from the archive, never by row or entity ids.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::model::{EntityId, EntityKind, UnixTime};
use crate::places::VerdictWrite;
use crate::store::{ForgetRef, MergeOrigin, Store, StoreError, load_entity, merge_keys, norm};
use crate::wire::c7;

/// The owner as a merge's `asked_by` or `judge` names them, and the `by` of the decisions that
/// carry no command of the owner's.
pub const OWNER: &str = "owner";

/// What a decision of the journal decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DecisionKind {
    /// Two entities are one.
    Merge,
    /// A merge is reversed.
    Unmerge,
    /// A verdict about a place of the bed.
    PlaceVerdict,
    /// Refs are forgotten, or brought back with `undo`.
    Forget,
    /// An answer to a question of the gardener.
    Answer,
}

impl DecisionKind {
    /// The stored name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Unmerge => "unmerge",
            Self::PlaceVerdict => "place_verdict",
            Self::Forget => "forget",
            Self::Answer => "answer",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        [
            Self::Merge,
            Self::Unmerge,
            Self::PlaceVerdict,
            Self::Forget,
            Self::Answer,
        ]
        .into_iter()
        .find(|k| k.as_str() == s)
    }
}

/// A row of the decision journal.
#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    /// Its key from 1, in the order written.
    pub id: i64,
    /// When it was decided.
    pub at: UnixTime,
    /// Who decided: `owner`, or the owner's command.
    pub by: String,
    /// What it decided.
    pub kind: DecisionKind,
    /// Its stable keys, a JSON object.
    pub payload: Value,
}

/// A decision of the store that no stable key can name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unkeyed {
    /// Its kind.
    pub kind: DecisionKind,
    /// The row of the store it is, such as `seed mark 3`.
    pub decision: String,
    /// Why no key can be built.
    pub why: String,
}

/// What [`Store::export_decisions`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Exported {
    /// Entries written, per kind.
    pub written: BTreeMap<DecisionKind, usize>,
    /// Decisions whose entry the journal already held, per kind.
    pub present: BTreeMap<DecisionKind, usize>,
    /// Decisions without a stable key, written nowhere.
    pub unkeyed: Vec<Unkeyed>,
}

impl Exported {
    /// The report as one JSON object: the counts per kind and each decision without a key.
    pub fn to_json(&self) -> Value {
        let counts = |m: &BTreeMap<DecisionKind, usize>| -> Value {
            m.iter().map(|(k, n)| (k.as_str(), *n)).collect()
        };
        let mut unkeyed: BTreeMap<DecisionKind, usize> = BTreeMap::new();
        for u in &self.unkeyed {
            *unkeyed.entry(u.kind).or_default() += 1;
        }
        let listed: Vec<Value> = self
            .unkeyed
            .iter()
            .map(|u| json!({"kind": u.kind.as_str(), "decision": u.decision, "why": u.why}))
            .collect();
        json!({
            "written": counts(&self.written),
            "present": counts(&self.present),
            "unkeyed": counts(&unkeyed),
            "unkeyed_decisions": listed,
        })
    }
}

/// Appends a decision to the journal over `c`, in the caller's unit of work.
pub(crate) fn record(
    c: &Connection,
    at: UnixTime,
    by: &str,
    kind: DecisionKind,
    payload: &Value,
) -> Result<(), StoreError> {
    c.execute(
        "INSERT INTO decision_journal (at, by, kind, payload) VALUES (?1, ?2, ?3, ?4)",
        params![at, by, kind.as_str(), payload.to_string()],
    )?;
    Ok(())
}

/// Whether the owner asked for the merge of `origin` or judged it; a rebuild derives every other
/// merge again.
pub(crate) fn owner_asked(origin: &MergeOrigin) -> bool {
    origin.by == OWNER || origin.judge.as_deref() == Some(OWNER)
}

/// The stable key of an entity: its kind, its name as stored and its aliases after `norm`,
/// sorted, each once.
fn entity_key(kind: EntityKind, name: &str, aliases: &[String]) -> Result<Value, StoreError> {
    if norm(name).is_empty() {
        return Err(StoreError::Invalid(format!(
            "a {kind} without a name has no stable key"
        )));
    }
    let mut aliases: Vec<String> = aliases.iter().map(|a| norm(a)).collect();
    aliases.sort();
    aliases.dedup();
    Ok(json!({"kind": kind.as_str(), "name": name, "aliases": aliases}))
}

/// The payload of a merge, or of its unmerge, of the entity named `from` into the one named
/// `into`, both of `kind`, each a name and its aliases before the merge.
pub(crate) fn merge_payload(
    kind: EntityKind,
    from: (&str, &[String]),
    into: (&str, &[String]),
) -> Result<Value, StoreError> {
    Ok(json!({
        "from": entity_key(kind, from.0, from.1)?,
        "into": entity_key(kind, into.0, into.1)?,
    }))
}

/// The payload of a forget of `refs` for `reason`, or of its undo: each ref as given, a `seed:`
/// ref with the `source_ref` and text of its record, by which a rebuilt garden finds it again.
pub(crate) fn forget_payload(
    c: &Connection,
    refs: &[ForgetRef],
    reason: Option<&str>,
    undo: bool,
) -> Result<Value, StoreError> {
    let refs = refs
        .iter()
        .map(|r| ref_key(c, r))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({"refs": refs, "reason": reason, "undo": undo}))
}

fn ref_key(c: &Connection, r: &ForgetRef) -> Result<Value, StoreError> {
    let ForgetRef::Seed(seq) = r else {
        return Ok(json!({"ref": r.text()}));
    };
    let candidate: String = c
        .query_row(
            "SELECT candidate FROM seedbed WHERE seq = ?1",
            [*seq],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| StoreError::NotFound(r.text()))?;
    let said: c7::ProposeRequest = serde_json::from_str(&candidate)
        .map_err(|_| StoreError::Corrupt(format!("{}: candidate", r.text())))?;
    if said.source_ref.trim().is_empty() || said.fact.trim().is_empty() {
        return Err(StoreError::Invalid(format!(
            "{}: a record without a source_ref or text has no stable key",
            r.text()
        )));
    }
    Ok(json!({
        "ref": r.text(),
        "seed": {"source_ref": said.source_ref, "text": said.fact},
    }))
}

/// The stable key of the bed's place `id`: its entity key with its current `osm_id` and
/// `location`, what the dedup rule of ADR-0080 section 6 finds a place by.
fn place_key(c: &Connection, id: &EntityId) -> Result<Value, StoreError> {
    let e = load_entity(c, id)?.ok_or_else(|| StoreError::NotFound(format!("entity {}", id.0)))?;
    let mut key = entity_key(e.kind, &e.name, &e.aliases)?;
    for attr in ["osm_id", "location"] {
        let value: Option<String> = c
            .query_row(
                "SELECT value FROM bed_attr WHERE entity = ?1 AND key = ?2",
                params![id.0, attr],
                |r| r.get(0),
            )
            .optional()?;
        key[attr] = json!(value);
    }
    Ok(key)
}

/// The payload of the verdict `v` about the bed's `place`, as the bed stores it.
pub(crate) fn verdict_payload(
    c: &Connection,
    place: &EntityId,
    v: &VerdictWrite<'_>,
) -> Result<Value, StoreError> {
    let better_than = v.better_than.map(|b| place_key(c, b)).transpose()?;
    Ok(json!({
        "place": place_key(c, place)?,
        "verdict": v.verdict,
        "note": v.note,
        "said_at": v.said_at,
        "source_ref": v.source_ref,
        "better_than": better_than,
    }))
}

/// A decision the export found in the store, with its payload or why it has none.
struct Found {
    at: UnixTime,
    by: String,
    kind: DecisionKind,
    decision: String,
    payload: Result<Value, StoreError>,
}

impl Store {
    /// Every decision of the journal, in the order written.
    ///
    /// # Errors
    ///
    /// SQLite errors or an undecodable row.
    pub fn decisions(&self) -> Result<Vec<Decision>, StoreError> {
        let mut st = self
            .conn()
            .prepare("SELECT id, at, by, kind, payload FROM decision_journal ORDER BY id")?;
        let mut rows = st.query([])?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let (kind, payload): (String, String) = (r.get(3)?, r.get(4)?);
            let bad = |what: &str| StoreError::Corrupt(format!("decision {id}: {what}"));
            out.push(Decision {
                id,
                at: r.get(1)?,
                by: r.get(2)?,
                kind: DecisionKind::parse(&kind).ok_or_else(|| bad("kind"))?,
                payload: serde_json::from_str(&payload).map_err(|_| bad("payload"))?,
            });
        }
        Ok(out)
    }

    /// Writes a journal entry, in one unit of work and in the order decided, for each owner
    /// decision the store holds: the owner's merges not undone, the live marks of seedbed
    /// records, the other refs of the forget queue and the verdicts of the places bed. A decision
    /// whose kind and payload the journal already holds is counted as present, so a second
    /// export writes nothing; one without a stable key is listed and written nowhere.
    ///
    /// # Errors
    ///
    /// SQLite errors or an undecodable row; nothing is written then.
    pub fn export_decisions(&mut self) -> Result<Exported, StoreError> {
        self.atomically(|s| {
            let c = s.conn();
            let mut found = owner_merges(c)?;
            found.extend(live_marks(c)?);
            found.extend(queued_refs(c)?);
            found.extend(place_verdicts(c)?);
            found.sort_by_key(|f| f.at);
            let mut out = Exported::default();
            for f in found {
                match f.payload {
                    Ok(payload) => {
                        let tally = if present(c, f.kind, &payload)? {
                            &mut out.present
                        } else {
                            record(c, f.at, &f.by, f.kind, &payload)?;
                            &mut out.written
                        };
                        *tally.entry(f.kind).or_default() += 1;
                    }
                    Err(StoreError::Invalid(why)) => out.unkeyed.push(Unkeyed {
                        kind: f.kind,
                        decision: f.decision,
                        why,
                    }),
                    Err(e) => return Err(e),
                }
            }
            Ok(out)
        })
    }
}

/// Whether the journal holds an entry of `kind` with `payload`.
fn present(c: &Connection, kind: DecisionKind, payload: &Value) -> Result<bool, StoreError> {
    Ok(c.query_row(
        "SELECT EXISTS (SELECT 1 FROM decision_journal WHERE kind = ?1 AND payload = ?2)",
        params![kind.as_str(), payload.to_string()],
        |r| r.get(0),
    )?)
}

/// The owner's merges of the merge journal not undone.
fn owner_merges(c: &Connection) -> Result<Vec<Found>, StoreError> {
    let rows: Vec<(i64, UnixTime, String)> = c
        .prepare(
            "SELECT id, at, asked_by FROM merge_journal
             WHERE undone_at IS NULL AND (asked_by = ?1 OR judge = ?1) ORDER BY id",
        )?
        .query_map([OWNER], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    Ok(rows
        .into_iter()
        .map(|(id, at, by)| Found {
            at,
            by,
            kind: DecisionKind::Merge,
            decision: format!("merge {id}"),
            payload: merge_keys(c, id),
        })
        .collect())
}

/// The live marks of seedbed records, each a forget of its record by the mark's command.
fn live_marks(c: &Connection) -> Result<Vec<Found>, StoreError> {
    let mut st = c.prepare(
        "SELECT id, seed, at, reason, provenance FROM seed_marks
         WHERE lifted_at IS NULL ORDER BY id",
    )?;
    let mut rows = st.query([])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let (id, seed, reason): (i64, i64, String) = (r.get(0)?, r.get(1)?, r.get(3)?);
        out.push(Found {
            at: r.get(2)?,
            by: r.get(4)?,
            kind: DecisionKind::Forget,
            decision: format!("seed mark {id}"),
            payload: forget_payload(c, &[ForgetRef::Seed(seed)], Some(&reason), false),
        });
    }
    Ok(out)
}

/// The refs of the forget queue other than `seed:`, one forget per ref, mark time and reason.
fn queued_refs(c: &Connection) -> Result<Vec<Found>, StoreError> {
    let rows: Vec<(String, UnixTime, String)> = c
        .prepare(
            "SELECT ref, marked_at, reason FROM forget_queue WHERE substr(ref, 1, 5) <> 'seed:'
             GROUP BY ref, marked_at, reason ORDER BY MIN(id)",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    Ok(rows
        .into_iter()
        .map(|(r, at, reason)| Found {
            at,
            by: OWNER.to_owned(),
            kind: DecisionKind::Forget,
            decision: format!("forget of {r}"),
            payload: forget_payload(c, &[ForgetRef::Journal(r)], Some(&reason), false),
        })
        .collect())
}

/// The verdicts of the places bed.
fn place_verdicts(c: &Connection) -> Result<Vec<Found>, StoreError> {
    let mut st = c.prepare(
        "SELECT seq, entity, verdict, note, said_at, source_ref, better_than, written_at
         FROM bed_verdict ORDER BY seq",
    )?;
    let mut rows = st.query([])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let (seq, place): (i64, String) = (r.get(0)?, r.get(1)?);
        let note: Option<String> = r.get(3)?;
        let source_ref: String = r.get(5)?;
        let better_than: Option<EntityId> = r.get::<_, Option<String>>(6)?.map(EntityId);
        let v = VerdictWrite {
            verdict: r.get(2)?,
            note: note.as_deref(),
            said_at: r.get(4)?,
            source_ref: &source_ref,
            better_than: better_than.as_ref(),
        };
        out.push(Found {
            at: r.get(7)?,
            by: OWNER.to_owned(),
            kind: DecisionKind::PlaceVerdict,
            decision: format!("place verdict {seq}"),
            payload: verdict_payload(c, &EntityId(place), &v),
        });
    }
    Ok(out)
}
