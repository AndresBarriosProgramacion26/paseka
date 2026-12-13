//! Helpers the garden's integration tests share: a clock the test sets, a scratch directory, a
//! lexical garden, the synthetic garden of the visibility rule with its space, source, viewer
//! and membership builders, the entity, fact and candidate builders and the seedbed record
//! writer.
//! A test file adds its own methods to [`Scratch`] in an `impl Scratch` block of its own.

// Each test crate compiles this module and uses only a subset of it.
#![allow(dead_code)]

use std::cell::Cell;
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use paseka_garden::api::{ApiConfig, Garden, Hybrid};
use paseka_garden::miss::ProducerKey;
use paseka_garden::model::{
    Attrs, Entity, EntityId, EntityKind, Fact, FactId, Posted, Provenance, Sensitivity, Source,
    SourceKind, Space, TtlKind, Viewer, VisitAttrs,
};
use paseka_garden::rerank::NoReranker;
use paseka_garden::store::Store;
use paseka_garden::wire::c7;
use paseka_garden::worker::Clock;

/// A clock the test sets, shared by every clone (the request path and the worker).
#[derive(Clone, Default)]
pub(crate) struct Fake(pub(crate) Rc<Cell<i64>>);

impl Fake {
    pub(crate) fn at(t: i64) -> Self {
        Self(Rc::new(Cell::new(t)))
    }
}

impl Clock for Fake {
    fn now(&self) -> i64 {
        self.0.get()
    }
}

/// A fresh 0700 directory short enough for a socket path, removed on drop.
pub(crate) struct Scratch(pub(crate) PathBuf);

impl Scratch {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let temp = std::env::temp_dir();
        let base = if temp.as_os_str().len() <= 48 {
            temp
        } else {
            PathBuf::from("/tmp")
        };
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = base.join(format!("paseka-garden-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        Self(dir)
    }

    pub(crate) fn store(&self) -> PathBuf {
        self.0.join("garden.sqlite3")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The C7 garden of the people `(id, name)` and `facts`, without an embedder or reranker, so
/// retrieval and hints are lexical.
pub(crate) fn lexical_garden(people: &[(&str, &str)], facts: &[Fact]) -> Garden {
    let mut store = people_store(people);
    store.insert_facts(facts).unwrap();
    Garden::new(
        store,
        Hybrid::new(None, Box::new(NoReranker)),
        ApiConfig::default(),
        ProducerKey::from_bytes(&[0x5a; 32]).unwrap(),
    )
}

/// An in-memory store holding the people `(id, name)`.
pub(crate) fn people_store(people: &[(&str, &str)]) -> Store {
    let mut store = Store::open_in_memory().unwrap();
    for (id, name) in people {
        store
            .upsert_entity(&entity(id, EntityKind::Person, name, &[]))
            .unwrap();
    }
    store
}

/// The space `chat` of the channel `telegram`.
pub(crate) fn space(chat: &str) -> Space {
    Space {
        channel: "telegram".into(),
        chat: chat.into(),
    }
}

/// The source `source_ref`, observed and posted in `space` at `at`.
pub(crate) fn posted(source_ref: &str, space: &Space, at: i64) -> Source {
    Source {
        source_ref: source_ref.into(),
        observed_at: at,
        posted: Some(Posted {
            space: space.clone(),
            at,
        }),
    }
}

/// The person `id` as a viewer.
pub(crate) fn person(id: &str) -> Viewer {
    Viewer::Person(entity_id(id))
}

/// Opens the interval of `person` in `space` at `joined` and closes it at `left`, if any.
pub(crate) fn member(
    store: &mut Store,
    person: &str,
    space: &Space,
    joined: i64,
    left: Option<i64>,
) {
    store.join_space(&entity_id(person), space, joined).unwrap();
    if let Some(left) = left {
        store.leave_space(&entity_id(person), space, left).unwrap();
    }
}

/// When [`visibility_garden`] starts.
pub(crate) const T0: i64 = 1_800_000_000;

/// When Bob joins `group` of [`visibility_garden`].
pub(crate) const BOB_JOINS: i64 = T0 + 10 * 3_600;
/// When Bob leaves `group` of [`visibility_garden`].
pub(crate) const BOB_LEAVES: i64 = T0 + 20 * 3_600;
/// When Bob joins `group` of [`visibility_garden`] again.
pub(crate) const BOB_REJOINS: i64 = T0 + 30 * 3_600;

/// A group fact `id` posted in `group` at `at`, of sensitivity `sensitivity`.
fn group_fact(store: &mut Store, id: &str, at: i64, sensitivity: Sensitivity) {
    let f = Fact {
        sensitivity,
        ..fact(id, "p-alice", "Alice plans a trip to Lisbon", at, T0)
    };
    let source = posted(&format!("msg:{id}"), &space("group"), at);
    store.insert_sourced_fact(&f, &[source]).unwrap();
}

/// The synthetic garden of the visibility rule: Alice (`p-alice`), Bob (`p-bob`) and Carol
/// (`p-carol`); the spaces `group` and `alice`, Alice's private chat with the bot. Alice is in
/// both from [`T0`] on; Bob is in `group` over [`BOB_JOINS`] to [`BOB_LEAVES`] and again from
/// [`BOB_REJOINS`]; Carol is in neither. Its facts, all about Alice but `cake`:
/// - `before`, `while-in`, `gap` and `back`: public, posted in `group` an hour before Bob joins,
///   an hour after he joins, an hour after he leaves, and an hour after he rejoins;
/// - `both`: public, one source in `alice` and one in `group`, both while Bob was in `group`;
/// - `private` and `secret`: posted in `group` an hour after Bob rejoins;
/// - `owner-said` and `cake` (about the item `i-cake`): written by `Store::insert_fact`, with
///   no space.
pub(crate) fn visibility_garden() -> Store {
    let mut store = people_store(&[("p-alice", "Alice"), ("p-bob", "Bob"), ("p-carol", "Carol")]);
    store
        .upsert_entity(&entity("i-cake", EntityKind::Item, "Lemon cake", &[]))
        .unwrap();
    let (group, alice) = (space("group"), space("alice"));
    member(&mut store, "p-alice", &group, T0, None);
    member(&mut store, "p-alice", &alice, T0, None);
    member(&mut store, "p-bob", &group, BOB_JOINS, Some(BOB_LEAVES));
    member(&mut store, "p-bob", &group, BOB_REJOINS, None);
    let hour = 3_600;
    for (id, at) in [
        ("before", BOB_JOINS - hour),
        ("while-in", BOB_JOINS + hour),
        ("gap", BOB_LEAVES + hour),
        ("back", BOB_REJOINS + hour),
    ] {
        group_fact(&mut store, id, at, Sensitivity::Public);
    }
    group_fact(
        &mut store,
        "private",
        BOB_REJOINS + hour,
        Sensitivity::Private,
    );
    let vault_ref = "vault:alice-passport".to_owned();
    group_fact(
        &mut store,
        "secret",
        BOB_REJOINS + hour,
        Sensitivity::Secret { vault_ref },
    );
    let at = BOB_JOINS + hour;
    store
        .insert_sourced_fact(
            &fact("both", "p-alice", "Alice moves to Porto", at, T0),
            &[
                posted("msg:both", &alice, at),
                posted("msg:both-group", &group, at),
            ],
        )
        .unwrap();
    store
        .insert_fact(&fact("owner-said", "p-alice", "Alice likes jazz", T0, T0))
        .unwrap();
    store
        .insert_fact(&fact(
            "cake",
            "i-cake",
            "The lemon cake needs two lemons",
            T0,
            T0,
        ))
        .unwrap();
    store
}

/// A public entity without a domain or attributes.
pub(crate) fn entity(id: &str, kind: EntityKind, name: &str, aliases: &[&str]) -> Entity {
    Entity {
        id: EntityId(id.into()),
        kind,
        name: name.into(),
        aliases: aliases.iter().map(|a| (*a).to_owned()).collect(),
        domain: None,
        attrs: Attrs::None,
    }
}

/// A current, open-ended, public personal fact about `e` the owner said at `recorded_at`.
pub(crate) fn fact(id: &str, e: &str, text: &str, valid_from: i64, recorded_at: i64) -> Fact {
    Fact {
        id: FactId(id.into()),
        entity: EntityId(e.into()),
        text: text.into(),
        domain: None,
        attribute: None,
        ttl: TtlKind::Personal,
        valid_from,
        valid_to: None,
        recorded_at,
        superseded_at: None,
        superseded_by: None,
        provenance: Provenance {
            kind: SourceKind::Owner,
            source_ref: format!("msg:{id}"),
            observed_at: recorded_at,
            quote: None,
            proof_count: 1,
        },
        expires_at: None,
        sensitivity: Sensitivity::Public,
        confidence: 1.0,
    }
}

/// `fact` setting the single-valued `attribute`.
pub(crate) fn attributed(attribute: &str, fact: Fact) -> Fact {
    Fact {
        attribute: Some(attribute.into()),
        ..fact
    }
}

/// The visit `v-1` of `place` at `1_800_000_000` with `with`, rated 4.
pub(crate) fn visit_with(place: &str, with: &[&str]) -> Entity {
    Entity {
        attrs: Attrs::Visit(VisitAttrs {
            place: EntityId(place.into()),
            at: 1_800_000_000,
            rating: Some(4),
            with: with.iter().map(|w| EntityId((*w).into())).collect(),
        }),
        ..entity("v-1", EntityKind::Visit, "Lunch at Lumen", &[])
    }
}

/// A candidate about the entity named `Mira` from `msg:7`, as `source` said it.
pub(crate) fn candidate(text: &str, source: c7::SourceKind) -> c7::ProposeRequest {
    c7::ProposeRequest {
        fact: text.into(),
        entity: Some("Mira".into()),
        source_ref: "msg:7".into(),
        valid_from: None,
        kind: None,
        domain: None,
        attribute: None,
        valid_to: None,
        source_kind: Some(source),
        observed_at: None,
        confidence: None,
        ttl_kind: None,
        secret_ref: None,
        private: None,
        pin: None,
    }
}

/// An owner's candidate about the person `entity` from `msg:1`.
pub(crate) fn cand(entity: &str, fact: &str) -> c7::ProposeRequest {
    c7::ProposeRequest {
        fact: fact.into(),
        entity: Some(entity.into()),
        source_ref: "msg:1".into(),
        valid_from: None,
        kind: Some(c7::EntityKind::Person),
        domain: None,
        attribute: None,
        valid_to: None,
        source_kind: Some(c7::SourceKind::Owner),
        observed_at: None,
        confidence: None,
        ttl_kind: None,
        secret_ref: None,
        private: None,
        pin: None,
    }
}

/// [`cand`] setting the address of Ada Example from `from`, as `source` said it.
pub(crate) fn address(fact: &str, source: c7::SourceKind, from: f64) -> c7::ProposeRequest {
    c7::ProposeRequest {
        attribute: Some("address".into()),
        source_kind: Some(source),
        valid_from: Some(from),
        ..cand("Ada Example", fact)
    }
}

/// `c` without a `valid_from` of its own, observed at `at`.
#[allow(clippy::cast_precision_loss)]
pub(crate) fn observed(c: c7::ProposeRequest, at: i64) -> c7::ProposeRequest {
    c7::ProposeRequest {
        valid_from: None,
        observed_at: Some(at as f64),
        ..c
    }
}

/// The `seq` of the seedbed record of `c` that `store` writes at `written_at`.
pub(crate) fn seed_record(store: &mut Store, c: &c7::ProposeRequest, written_at: i64) -> i64 {
    store.write_seed(c, None, None, written_at).unwrap()
}

/// One entity of a merge as `merge_review` and `merge_undo` name it.
pub(crate) fn merge_party(entity: &str, name: &str) -> c7::MergeParty {
    c7::MergeParty {
        entity: entity.into(),
        name: name.into(),
    }
}

/// The entity id `id`.
pub(crate) fn entity_id(id: &str) -> EntityId {
    EntityId(id.into())
}
