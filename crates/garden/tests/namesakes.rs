//! `paseka-garden owner namesakes` on a synthetic store that keeps the owner: the dry run lists
//! the people named like the owner and changes nothing; `--apply` merges those within the bound
//! of current facts into `owner`, one merge journal row each that `merge_undo` reverses, leaves
//! a larger namesake and reports a merge the store refuses. Every name is invented.

#![allow(missing_docs, clippy::unwrap_used)]

mod support;

use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use paseka_garden::merge;
use paseka_garden::model::{EntityId, EntityKind};
use paseka_garden::store::{MergeOrigin, MergeRecord, OWNER, Store};
use support::{OWNER_ALIASES, OWNER_NAME, Scratch, attributed, entity, fact};

const GARDEN: &str = env!("CARGO_BIN_EXE_paseka-garden");

/// When the synthetic facts were recorded, before any run of the command.
const RECORDED: i64 = 1_700_000_000;

/// The store at `path`: the owner with a home city, the people `ada-example-2`, `ada-example-3`
/// and `ada-x` (an alias in another spelling) with one fact each, `ada-example-4` with three,
/// `ada-example-5` with one that sets the owner's home city again, and two that are no
/// namesakes: the item `ada-example-6` and the person `ada-quill`.
fn namesake_store(path: &Path) {
    let mut s = Store::open(path).unwrap();
    s.keep_owner(OWNER_NAME, &OWNER_ALIASES.map(String::from))
        .unwrap();
    let people: [(&str, EntityKind, &str, &[&str]); 7] = [
        ("ada-example-2", EntityKind::Person, "Ada Example", &[]),
        ("ada-example-3", EntityKind::Person, "ADA EXAMPLE", &[]),
        ("ada-x", EntityKind::Person, "Lin", &["\u{c0}da Example"]),
        ("ada-example-4", EntityKind::Person, "Ada Example", &[]),
        ("ada-example-5", EntityKind::Person, "Ada Exampl", &[]),
        ("ada-example-6", EntityKind::Item, "Ada Example", &[]),
        ("ada-quill", EntityKind::Person, "Ada Quill", &[]),
    ];
    for (id, kind, name, aliases) in people {
        s.upsert_entity_unresolved(&entity(id, kind, name, aliases))
            .unwrap();
    }
    let city =
        |id: &str, e: &str, text: &str| attributed("home_city", fact(id, e, text, 0, RECORDED));
    s.insert_fact(&city("f-owner", OWNER, "The owner lives in Sample Town."))
        .unwrap();
    s.insert_fact(&city(
        "f-5",
        "ada-example-5",
        "The owner lives in Linden Town.",
    ))
    .unwrap();
    let one = [
        ("f-2", "ada-example-2"),
        ("f-3", "ada-example-3"),
        ("f-x", "ada-x"),
        ("f-4a", "ada-example-4"),
        ("f-4b", "ada-example-4"),
        ("f-4c", "ada-example-4"),
        ("f-6", "ada-example-6"),
        ("f-l", "ada-quill"),
    ];
    for (id, e) in one {
        s.insert_fact(&fact(id, e, &format!("Detail {id}."), 0, RECORDED))
            .unwrap();
    }
}

/// The command's stdout lines for `args` after `owner namesakes STORE`; it must exit 0.
fn namesakes(store: &Path, args: &[&str]) -> Vec<String> {
    let out = Command::new(GARDEN)
        .args(["owner", "namesakes"])
        .arg(store)
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Each live entity with its current facts, by id.
fn census(s: &Store) -> Vec<(EntityId, usize)> {
    let mut ids: Vec<EntityId> = s.entity_names().unwrap().into_iter().map(|e| e.0).collect();
    ids.dedup();
    ids.into_iter()
        .map(|id| {
            let n = s.current_count(&id).unwrap();
            (id, n)
        })
        .collect()
}

#[test]
fn a_dry_run_lists_the_namesakes_with_their_facts_and_changes_nothing() {
    let dir = Scratch::new();
    let path = dir.store();
    namesake_store(&path);
    let before = census(&Store::open(&path).unwrap());
    assert_eq!(
        namesakes(&path, &[]),
        [
            "namesakes 5 mergeable 4 merged 0 refused 0 over_bound 1",
            "ada-example-2 facts 1 mergeable",
            "ada-example-3 facts 1 mergeable",
            "ada-example-4 facts 3 over_bound",
            "ada-example-5 facts 1 mergeable",
            "ada-x facts 1 mergeable",
        ]
    );
    assert_eq!(
        namesakes(&path, &["--max-facts", "3"])[0],
        "namesakes 5 mergeable 5 merged 0 refused 0 over_bound 0"
    );
    let s = Store::open(&path).unwrap();
    assert_eq!(census(&s), before);
    assert_eq!(s.merges(None, 10).unwrap(), Vec::<MergeRecord>::new());
}

#[test]
fn apply_merges_the_one_fact_namesakes_into_the_owner_and_one_merge_undoes() {
    let dir = Scratch::new();
    let path = dir.store();
    namesake_store(&path);
    let lines = namesakes(&path, &["--apply"]);
    assert_eq!(
        lines[..4],
        [
            "namesakes 5 mergeable 0 merged 3 refused 1 over_bound 1",
            "ada-example-2 facts 1 merged 1",
            "ada-example-3 facts 1 merged 2",
            "ada-example-4 facts 3 over_bound",
        ]
    );
    assert!(
        lines[4].starts_with("ada-example-5 facts 1 refused ") && lines[4].contains("home_city"),
        "{lines:?}"
    );
    assert_eq!(lines[5..], ["ada-x facts 1 merged 3"]);

    let mut s = Store::open(&path).unwrap();
    let owner = EntityId(OWNER.into());
    let origin = MergeOrigin {
        by: "owner".into(),
        judge: None,
        reason: Some("owner namesake".into()),
    };
    let journal: Vec<(i64, EntityId, EntityId, MergeOrigin)> = s
        .merges(None, 10)
        .unwrap()
        .into_iter()
        .map(|r: MergeRecord| (r.id, r.from, r.into, r.origin))
        .collect();
    let merged = |id: i64, from: &str| (id, EntityId(from.into()), owner.clone(), origin.clone());
    assert_eq!(
        journal,
        [
            merged(3, "ada-x"),
            merged(2, "ada-example-3"),
            merged(1, "ada-example-2")
        ]
    );
    assert_eq!(s.current_count(&owner).unwrap(), 4);
    let live: Vec<EntityId> = census(&s).into_iter().map(|(id, _)| id).collect();
    for kept in [
        "ada-example-4",
        "ada-example-5",
        "ada-example-6",
        "ada-quill",
    ] {
        assert!(live.contains(&EntityId(kept.into())), "{kept}");
    }

    let since_epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    merge::undo(&mut s, 1, i64::try_from(since_epoch).unwrap() + 1).unwrap();
    let back = EntityId("ada-example-2".into());
    assert_eq!(s.survivor(&back).unwrap().unwrap().id, back);
    assert_eq!(s.current_count(&back).unwrap(), 1);
    assert_eq!(s.current_count(&owner).unwrap(), 3);
}
