//! The owner's decision journal: the entry each decision writes and what the export of a store
//! without a journal writes, read back through `Store::decisions` and the `paseka-garden
//! decisions export` command. Every name, place and ref is invented.

#![allow(missing_docs, clippy::unwrap_used)]

mod support;

use std::collections::BTreeMap;
use std::process::Command;

use paseka_garden::decisions::{Decision, DecisionKind, Exported, Unkeyed};
use paseka_garden::store::{ForgetRef, Store};
use paseka_garden::wire::c7;
use serde_json::{Value, json};
use support::{DECIDED, Scratch, before_the_journal, cand, decide, journal_garden, seed_record};

const GARDEN: &str = env!("CARGO_BIN_EXE_paseka-garden");

/// The keys of the owner's merge of Ada into Ada Example, and of its unmerge.
fn ada_merge() -> Value {
    json!({
        "from": {"kind": "person", "name": "Ada", "aliases": []},
        "into": {"kind": "person", "name": "Ada Example", "aliases": ["ada e."]},
    })
}

/// The ref `seed:1` of `support::journal_garden` with the key a rebuilt garden finds it by.
fn seed_one() -> Value {
    json!({
        "ref": "seed:1",
        "seed": {"source_ref": "msg:1", "text": "Ada Example moved to Porto"},
    })
}

/// The entries `support::decide` writes: kind, `by`, `at` and payload.
fn decided() -> Vec<(DecisionKind, String, i64, Value)> {
    let place = |name: &str, osm_id: Value| {
        json!({
            "kind": "place",
            "name": name,
            "aliases": [],
            "osm_id": osm_id,
            "location": null,
        })
    };
    vec![
        (
            DecisionKind::Merge,
            "owner".into(),
            DECIDED + 1,
            ada_merge(),
        ),
        (
            DecisionKind::PlaceVerdict,
            "owner".into(),
            DECIDED + 2,
            json!({
                "place": place("Sample Cafe", json!("node/9000001")),
                "verdict": 1,
                "note": "good soup",
                "said_at": DECIDED - 60,
                "source_ref": "chat:msg-1",
                "better_than": place("Sample Bakery", Value::Null),
            }),
        ),
        (
            DecisionKind::Forget,
            "s1-t2".into(),
            DECIDED + 3,
            json!({"refs": [{"ref": "archive:7"}], "reason": "not about Ada", "undo": false}),
        ),
        (
            DecisionKind::Forget,
            "s1-t3".into(),
            DECIDED + 4,
            json!({"refs": [seed_one()], "reason": "a wrong move", "undo": false}),
        ),
    ]
}

fn entries(decisions: Vec<Decision>) -> Vec<(DecisionKind, String, i64, Value)> {
    decisions
        .into_iter()
        .map(|d| (d.kind, d.by, d.at, d.payload))
        .collect()
}

fn keyed(decisions: &[Decision]) -> Vec<(DecisionKind, Value)> {
    decisions
        .iter()
        .map(|d| (d.kind, d.payload.clone()))
        .collect()
}

#[test]
fn each_owner_decision_writes_one_entry_of_stable_keys_and_a_night_merge_none() {
    let mut s = Store::open_in_memory().unwrap();
    journal_garden(&mut s);
    assert_eq!(s.decisions().unwrap(), []);
    let merged = decide(&mut s);
    s.unmerge(merged.id, "owner", DECIDED + 5).unwrap();
    s.unforget(&[ForgetRef::Seed(1)], "s1-t4", DECIDED + 6)
        .unwrap();

    let mut want = decided();
    want.push((
        DecisionKind::Unmerge,
        "owner".into(),
        DECIDED + 5,
        ada_merge(),
    ));
    want.push((
        DecisionKind::Forget,
        "s1-t4".into(),
        DECIDED + 6,
        json!({"refs": [seed_one()], "reason": null, "undo": true}),
    ));
    let journal = s.decisions().unwrap();
    let ids: Vec<i64> = journal.iter().map(|d| d.id).collect();
    assert_eq!(ids, [1, 2, 3, 4, 5, 6]);
    assert_eq!(entries(journal), want);
}

#[test]
fn the_export_writes_one_entry_per_decision_once_and_lists_one_without_a_stable_key() {
    let dir = Scratch::new();
    let path = dir.store();
    let mut s = Store::open(&path).unwrap();
    journal_garden(&mut s);
    decide(&mut s);
    let blank = c7::ProposeRequest {
        source_ref: String::new(),
        ..cand("Bob", "Bob plays chess")
    };
    let unsourced = seed_record(&mut s, &blank, DECIDED);
    let live = s.decisions().unwrap();
    drop(s);
    before_the_journal(
        &path,
        &format!(
            "INSERT INTO seed_marks (seed, at, reason, provenance)
             VALUES ({unsourced}, {}, 'a typo', 's1-t9');",
            DECIDED + 5
        ),
    );

    let mut s = Store::open(&path).unwrap();
    assert_eq!(s.decisions().unwrap(), []);
    let counts = BTreeMap::from([
        (DecisionKind::Merge, 1),
        (DecisionKind::PlaceVerdict, 1),
        (DecisionKind::Forget, 2),
    ]);
    let unkeyed = vec![Unkeyed {
        kind: DecisionKind::Forget,
        decision: "seed mark 2".into(),
        why: format!("seed:{unsourced}: a record without a source_ref or text has no stable key"),
    }];
    assert_eq!(
        s.export_decisions().unwrap(),
        Exported {
            written: counts.clone(),
            present: BTreeMap::new(),
            unkeyed: unkeyed.clone(),
        }
    );
    let exported = s.decisions().unwrap();
    assert_eq!(keyed(&exported), keyed(&live));

    assert_eq!(
        s.export_decisions().unwrap(),
        Exported {
            written: BTreeMap::new(),
            present: counts,
            unkeyed,
        }
    );
    assert_eq!(s.decisions().unwrap(), exported);
}

#[test]
fn the_export_command_prints_its_counts_writes_once_and_refuses_a_missing_store() {
    let dir = Scratch::new();
    let path = dir.store();
    let mut s = Store::open(&path).unwrap();
    journal_garden(&mut s);
    decide(&mut s);
    drop(s);
    before_the_journal(&path, "");
    let export = |store: &std::path::Path| {
        Command::new(GARDEN)
            .args(["decisions", "export"])
            .arg(store)
            .output()
            .unwrap()
    };
    let report = |out: &std::process::Output| -> Value {
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let counts = json!({"merge": 1, "place_verdict": 1, "forget": 2});
    assert_eq!(
        report(&export(path.as_path())),
        json!({"written": counts, "present": {}, "unkeyed": {}, "unkeyed_decisions": []})
    );
    assert_eq!(
        report(&export(path.as_path())),
        json!({"written": {}, "present": counts, "unkeyed": {}, "unkeyed_decisions": []})
    );

    let missing = dir.0.join("missing.sqlite3");
    let out = export(missing.as_path());
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let refused: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(refused["error"], "not_found");
    assert!(!missing.exists());
}
