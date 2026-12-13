//! The visibility of a fact to the owner and to people by its sources, their membership
//! intervals and the owner's grants, through the store API on the synthetic garden of
//! `support::visibility_garden`; the read leak test of C7 `search` and `pointers` made for a
//! person's view on `support::leak_garden`, and the refusal of a view by every other method.
//! All people and chats are fictional.

#![allow(missing_docs, clippy::unwrap_used, clippy::cast_precision_loss)]

mod support;

use std::collections::BTreeSet;
use std::sync::Arc;

use paseka_garden::api::Garden;
use paseka_garden::embed::Embedder;
use paseka_garden::matrix::Matrix;
use paseka_garden::model::{FactId, GrantTarget, Source, Viewer};
use paseka_garden::rerank::NoReranker;
use paseka_garden::search::{SearchParams, Searcher};
use paseka_garden::serve::{Server, TIMEOUT};
use paseka_garden::store::{Indexed, Store};
use paseka_garden::wire::c7;
use paseka_garden::worker::{SystemClock, Wake};
use serde_json::{Value, json};
use support::{
    ADMIN_FACT, LEAK_NOW, Scratch, T0, entity_id, leak_embedder, leak_garden, lexical, person,
    request, served, visibility_garden,
};

const PEOPLE: [&str; 3] = ["p-alice", "p-bob", "p-carol"];

/// The people of the garden who may see `fact`, the owner aside.
fn seen_by(store: &Store, fact: &str) -> Vec<&'static str> {
    let id = FactId(fact.into());
    assert!(store.visible(&id, &Viewer::Owner).unwrap(), "{fact}");
    PEOPLE
        .into_iter()
        .filter(|p| store.visible(&id, &person(p)).unwrap())
        .collect()
}

#[test]
fn a_group_fact_posted_while_bob_is_a_member_is_visible_to_him() {
    assert_eq!(seen_by(&visibility_garden(), "back"), ["p-alice", "p-bob"]);
}

#[test]
fn a_group_fact_posted_before_bob_joined_is_not_visible_to_him() {
    assert_eq!(seen_by(&visibility_garden(), "before"), ["p-alice"]);
}

#[test]
fn a_group_fact_posted_while_bob_was_a_member_stays_visible_after_he_left() {
    assert_eq!(
        seen_by(&visibility_garden(), "while-in"),
        ["p-alice", "p-bob"]
    );
}

#[test]
fn a_group_fact_posted_between_bob_leaving_and_rejoining_is_not_visible_to_him() {
    assert_eq!(seen_by(&visibility_garden(), "gap"), ["p-alice"]);
}

#[test]
fn a_fact_with_sources_in_two_spaces_is_visible_only_to_who_saw_both() {
    assert_eq!(seen_by(&visibility_garden(), "both"), ["p-alice"]);
}

#[test]
fn private_and_secret_facts_are_visible_only_to_the_owner() {
    let store = visibility_garden();
    for fact in ["private", "secret"] {
        assert_eq!(seen_by(&store, fact), [] as [&str; 0], "{fact}");
    }
}

#[test]
fn a_fact_grant_shows_an_owner_only_fact_to_exactly_its_person() {
    let mut store = visibility_garden();
    assert_eq!(seen_by(&store, "owner-said"), [] as [&str; 0]);
    let target = GrantTarget::Fact(FactId("owner-said".into()));
    store.grant(&target, &entity_id("p-bob"), T0).unwrap();
    assert_eq!(seen_by(&store, "owner-said"), ["p-bob"]);
    assert_eq!(seen_by(&store, "cake"), [] as [&str; 0]);
}

#[test]
fn an_entity_grant_shows_the_facts_of_its_entity_to_exactly_its_person() {
    let mut store = visibility_garden();
    assert_eq!(seen_by(&store, "cake"), [] as [&str; 0]);
    let target = GrantTarget::Entity(entity_id("i-cake"));
    store.grant(&target, &entity_id("p-carol"), T0).unwrap();
    assert_eq!(seen_by(&store, "cake"), ["p-carol"]);
    assert_eq!(seen_by(&store, "owner-said"), [] as [&str; 0]);
}

#[test]
fn a_fact_written_without_a_space_has_its_one_source_and_is_owner_only() {
    let store = visibility_garden();
    let id = FactId("owner-said".into());
    assert_eq!(
        store.sources(&id).unwrap(),
        [Source {
            source_ref: "msg:owner-said".into(),
            observed_at: T0,
            posted: None,
        }]
    );
    assert_eq!(seen_by(&store, "owner-said"), [] as [&str; 0]);
}

/// Queries that between them match every fact and record of [`leak_garden`] by text.
const LEAK_QUERIES: [&str; 8] = [
    "Alice plans a trip to Lisbon",
    "Alice moves to Porto",
    "Alice likes jazz",
    "The lemon cake needs two lemons",
    "Bob adopts a beagle",
    "Bob sings in a choir",
    "admin.example.org",
    "Ada runs the admin panel",
];

/// The people of the read leak test, one the garden does not know among them.
const VIEWERS: [&str; 4] = ["p-alice", "p-bob", "p-carol", "p-nobody"];

/// The facts of [`leak_garden`] a person may see, by id.
const NAMED: [&str; 10] = [
    "before",
    "while-in",
    "gap",
    "back",
    "both",
    "private",
    "secret",
    "owner-said",
    "cake",
    "bob-said",
];

/// A past time of [`leak_garden`]: Bob is back in `group`, Carol is in it again, no record is
/// written yet.
const PAST: i64 = T0 + 32 * 3_600;

/// The C7 view of the person `p`, the owner's without one.
fn view(p: Option<&str>) -> Option<c7::View> {
    p.map(|p| c7::View { person: p.into() })
}

/// The fact ids C7 `search` answers `p` (the owner without one) for `q`, at most `k`.
fn searched(
    g: &mut Garden,
    p: Option<&str>,
    q: &str,
    as_of: Option<i64>,
    private: bool,
    k: u64,
) -> Vec<String> {
    let req = c7::SearchRequest {
        q: q.into(),
        k: Some(k),
        as_of: as_of.map(|t| t as f64),
        private: Some(private),
        no_miss: Some(true),
        view: view(p),
    };
    let facts = g.garden_search(&req, LEAK_NOW).unwrap().response.facts;
    facts.into_iter().map(|f| f.fact_id.unwrap()).collect()
}

/// The fact ids of the pointers C7 `pointers` answers `p` (the owner without one) for `q`.
fn pointed(g: &Garden, p: Option<&str>, q: &str, as_of: Option<i64>, private: bool) -> Vec<String> {
    let req = c7::PointersRequest {
        q: q.into(),
        k: Some(3),
        as_of: as_of.map(|t| t as f64),
        private: Some(private),
        view: view(p),
    };
    let pointers = g.garden_pointers(&req, LEAK_NOW).unwrap().pointers;
    pointers
        .into_iter()
        .map(|pointer| pointer.fact_id)
        .collect()
}

/// Every fact id `search` (at most 50) and `pointers` answer `p` for the [`LEAK_QUERIES`], now
/// and as of [`PAST`], with and without private facts.
fn read_by(g: &mut Garden, p: Option<&str>) -> BTreeSet<String> {
    let mut read = BTreeSet::new();
    for q in LEAK_QUERIES {
        for as_of in [None, Some(PAST)] {
            for private in [false, true] {
                read.extend(searched(g, p, q, as_of, private, 50));
                read.extend(pointed(g, p, q, as_of, private));
            }
        }
    }
    read
}

/// Every fact id `search` answers `p` now for the [`LEAK_QUERIES`], private ones with
/// `private`.
fn found_now(g: &mut Garden, p: Option<&str>, private: bool) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for q in LEAK_QUERIES {
        found.extend(searched(g, p, q, None, private, 50));
    }
    found
}

/// The ids of [`NAMED`] that `viewer` sees.
fn seen(store: &Store, viewer: &Viewer) -> BTreeSet<String> {
    NAMED
        .into_iter()
        .filter(|f| store.visible(&FactId((*f).into()), viewer).unwrap())
        .map(String::from)
        .collect()
}

#[test]
fn no_search_or_pointers_made_for_a_person_returns_a_fact_they_cannot_see_or_a_record() {
    let mut g = leak_garden();
    for p in VIEWERS {
        let viewer = person(p);
        for id in read_by(&mut g, Some(p)) {
            assert!(!id.starts_with("seed:"), "{p}: {id}");
            let visible = g.store().visible(&FactId(id.clone()), &viewer).unwrap();
            assert!(visible, "{p}: {id}");
        }
    }
}

#[test]
fn a_person_search_finds_every_fact_they_see_and_nothing_else() {
    let mut g = leak_garden();
    for p in VIEWERS {
        let seen = seen(g.store(), &person(p));
        for private in [false, true] {
            assert_eq!(
                found_now(&mut g, Some(p), private),
                seen,
                "{p}, private {private}"
            );
        }
    }
}

#[test]
fn the_owner_search_finds_every_fact_the_passage_and_the_record_private_ones_only_when_asked() {
    let mut g = leak_garden();
    let admin = g
        .garden_search(
            &c7::SearchRequest {
                q: ADMIN_FACT.into(),
                k: Some(50),
                as_of: None,
                private: None,
                no_miss: Some(true),
                view: None,
            },
            LEAK_NOW,
        )
        .unwrap()
        .response
        .facts
        .into_iter()
        .find(|f| f.fact == ADMIN_FACT)
        .unwrap()
        .fact_id
        .unwrap();
    let mut all = seen(g.store(), &Viewer::Owner);
    all.remove("secret");
    all.extend([admin, "seed:1".to_owned(), "seed:2".to_owned()]);
    assert_eq!(found_now(&mut g, None, true), all);
    all.remove("private");
    assert_eq!(found_now(&mut g, None, false), all);
}

#[test]
fn a_person_search_for_one_result_returns_their_best_visible_match_not_nothing() {
    let mut g = leak_garden();
    let q = "Alice moves to Porto";
    assert_eq!(searched(&mut g, None, q, None, false, 1), ["both"]);
    let bob = searched(&mut g, Some("p-bob"), q, None, false, 1);
    assert_eq!(bob.len(), 1, "{bob:?}");
    assert!(
        seen(g.store(), &person("p-bob")).contains(&bob[0]),
        "{bob:?}"
    );

    let lexical_side = Searcher::new(g.store(), None, &NoReranker);
    let top = |viewer: Viewer| {
        let p = SearchParams {
            k: 1,
            viewer,
            ..SearchParams::at(LEAK_NOW)
        };
        let hits = lexical_side.search(q, &p).unwrap();
        hits.into_iter().map(|h| h.id).collect::<Vec<_>>()
    };
    assert_eq!(top(Viewer::Owner), [Indexed::Fact(FactId("both".into()))]);
    let bob = top(person("p-bob"));
    assert_eq!(bob.len(), 1, "{bob:?}");
    let Indexed::Fact(id) = &bob[0] else {
        panic!("a record for Bob: {bob:?}");
    };
    assert!(g.store().visible(id, &person("p-bob")).unwrap(), "{id:?}");
}

#[test]
fn a_person_dense_search_over_the_resident_matrix_scores_only_the_facts_they_see() {
    let g = leak_garden();
    let e = leak_embedder();
    let matrix = Matrix::new();
    matrix.rebuild(g.store(), e.model_id(), LEAK_NOW).unwrap();
    let embedder: &dyn Embedder = &e;
    let resident = Searcher::new(g.store(), Some(embedder), &NoReranker).with_matrix(&matrix);
    let stored = Searcher::new(g.store(), Some(embedder), &NoReranker);
    let dense_top = |viewer: Viewer| {
        let p = SearchParams {
            k: 1,
            lexical_weight: 0.0,
            viewer,
            ..SearchParams::at(LEAK_NOW)
        };
        let hits = resident.search("Alice moves to Porto", &p).unwrap();
        hits.into_iter().map(|h| h.id).collect::<Vec<_>>()
    };
    assert_eq!(
        dense_top(Viewer::Owner),
        [Indexed::Fact(FactId("both".into()))]
    );
    let bob = dense_top(person("p-bob"));
    assert_eq!(bob.len(), 1, "{bob:?}");
    let Indexed::Fact(id) = &bob[0] else {
        panic!("a record for Bob: {bob:?}");
    };
    assert!(g.store().visible(id, &person("p-bob")).unwrap(), "{id:?}");

    for p in VIEWERS {
        let seen = seen(g.store(), &person(p));
        for private in [false, true] {
            let params = SearchParams {
                include_private: private,
                viewer: person(p),
                ..SearchParams::at(LEAK_NOW)
            };
            for q in LEAK_QUERIES {
                let dense = resident.candidates(q, &params).unwrap().dense;
                assert_eq!(
                    dense,
                    stored.candidates(q, &params).unwrap().dense,
                    "{p} {q}"
                );
                let ids: BTreeSet<String> = dense.into_iter().map(|(id, _)| id.0).collect();
                assert_eq!(ids, seen, "{p} {q}");
            }
        }
    }
}

/// Every C7 method but `search` and `pointers`, each with an input it decodes.
fn owner_only_methods() -> [(&'static str, Value); 21] {
    [
        (
            "propose",
            json!({"fact": "Bob sails on weekends", "entity": "Bob", "source_ref": "msg:9"}),
        ),
        ("digest", json!({})),
        ("resolve", json!({"proposal_id": "p-1", "action": "reject"})),
        ("health", json!({})),
        ("seedbed_take", json!({})),
        ("seedbed_done", json!({"items": [{"ref": "seed:1"}]})),
        ("forget", json!({"refs": ["seed:1"], "provenance": "s1-t1"})),
        ("forget_take", json!({})),
        ("forget_done", json!({"ids": [1]})),
        ("places_search", json!({})),
        ("places_write", json!({"places": []})),
        (
            "places_verdict",
            json!({"place": "Sample Cafe", "verdict": 1, "said_at": 1.0, "source_ref": "chat:1"}),
        ),
        (
            "places_profile",
            json!({"key": "currency", "value": "EUR", "source_ref": "chat:1", "set_at": 1.0}),
        ),
        ("reconcile_take", json!({})),
        (
            "reconcile_done",
            json!({"judge": "judge-model", "items": []}),
        ),
        ("reconcile_review", json!({})),
        ("reconcile_undo", json!({"change_id": 1})),
        ("merge_take", json!({})),
        ("merge_done", json!({"judge": "judge-model", "items": []})),
        ("merge_review", json!({})),
        ("merge_undo", json!({"merge_id": 1})),
    ]
}

/// The message of the daemon's answer to a body its method does not decode.
const UNDECODED: &str = "body is not the method input";

#[test]
fn every_other_method_refuses_a_view_as_invalid_request_and_writes_nothing() {
    let scratch = Scratch::new();
    let garden = lexical(Store::open(&scratch.store()).unwrap());
    let uid = rustix::process::geteuid().as_raw();
    let wake = Arc::new(Wake::default());
    let mut server = Server::new(garden, uid, TIMEOUT, wake, SystemClock);
    let watcher = Store::open(&scratch.store()).unwrap();
    let before = watcher.revision().unwrap().0;
    let answer = |server: &mut Server, method: &str, body: &Value| {
        let sent = request(&format!("/v1/{method}"), body.to_string().as_bytes());
        let (status, out) = served(server, &sent);
        (status, serde_json::from_slice::<c7::Error>(&out).ok())
    };
    for (method, body) in owner_only_methods() {
        let mut viewed = body;
        viewed["view"] = json!({"person": "p-bob"});
        let (status, error) = answer(&mut server, method, &viewed);
        let error = error.unwrap_or_else(|| panic!("{method}: answered {status}"));
        assert_eq!(
            (status, error.code, error.message.as_str()),
            (400, c7::ErrorCode::InvalidRequest, UNDECODED),
            "{method}"
        );
    }
    assert_eq!(watcher.revision().unwrap().0, before, "nothing was written");
    for (method, body) in owner_only_methods() {
        let (status, error) = answer(&mut server, method, &body);
        let message = error.map(|e| e.message);
        assert_ne!(message.as_deref(), Some(UNDECODED), "{method}: {status}");
    }
}
