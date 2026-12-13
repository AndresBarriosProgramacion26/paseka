//! The visibility of a fact to the owner and to people by its sources, their membership
//! intervals and the owner's grants, through the store API on the synthetic garden of
//! `support::visibility_garden`. All people and chats are fictional.

#![allow(missing_docs, clippy::unwrap_used)]

mod support;

use paseka_garden::model::{FactId, GrantTarget, Source, Viewer};
use paseka_garden::store::Store;
use support::{T0, entity_id, person, visibility_garden};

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
