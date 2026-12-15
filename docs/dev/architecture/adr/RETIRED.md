# Retired ADRs

The records whose file is gone: their rule moved into another ADR, a contract, the code or an
`AGENTS.md`, or never came into force. A number listed here is taken and is never given to a new ADR;
`cargo xtask adr` checks it, and `INDEX.md` lists these rows below the records that have a file.
The last text of each is `git show <commit>:docs/dev/architecture/adr/<file>`, the commit and the
file as the last column names them. A retired ADR another one took over has a section "From
ADR-NNNN" there, which keeps the numbers of its old sections.

| ADR | Title | Its rule now | Last text |
|---|---|---|---|
| 0003 | qb stays a separate repository, pinned in ecosystem.lock | ADR-0038, "From ADR-0003" | `71cfaa33:0003-qb-separate-repository.md` |
| 0004 | Split of the A2A gate into a product and glue (step G) | ADR-0181, "From ADR-0004" | `71cfaa33:0004-gate-split.md` |
| 0006 | Strangler order and "Hermes patches only shrink" | ADR-0009 section 1; `AGENTS.md` hard rule 8 | `71cfaa33:0006-strangler-order.md` |
| 0010 | `ulei-engine` crate, its dependencies and budgets | ADR-0001, "From ADR-0010" | `71cfaa33:0010-engine-crate-dependencies-budgets.md` |
| 0011 | C4G, the contract of the qb model gateway | ADR-0038, "From ADR-0011" | `71cfaa33:0011-c4g-qb-gateway-draft-contract.md` |
| 0013 | `regex-lite` for the engine's `grep` tool | ADR-0016, "From ADR-0013" | `71cfaa33:0013-engine-search-tools-regex-lite.md` |
| 0021 | `ureq` and `ring` in `crates/engine` behind the `web` feature for the `ulei-web` helper | ADR-0015, "From ADR-0021" | `71cfaa33:0021-engine-web-helper-dependencies.md` |
| 0024 | `sha2` for the engine's tool-call guardrails | ADR-0016, "From ADR-0024" | `71cfaa33:0024-engine-tool-guardrails-sha2.md` |
| 0029 | signals of `ulei-engine run` through `signal-hook` | ADR-0170, "From ADR-0029" | `71cfaa33:0029-engine-run-signals-signal-hook.md` |
| 0030 | `signal-hook` declared in the workspace dependencies | the root `Cargo.toml`, `[workspace.dependencies]` | `71cfaa33:0030-signal-hook-workspace-dependency.md` |
| 0039 | request ids of the engine tagged per run of a turn (C8 0.6.0) | ADR-0038, "From ADR-0039" | `71cfaa33:0039-engine-tagged-request-ids.md` |
| 0058 | The archive contract C10 0.1.0 and the `[memory]` keys of C9 | C10 (`contracts/c10-archive.schema.json`) and ADR-0051 | `71cfaa33:0058-memory-archive-contract-c10.md` |
| 0066 | `signal-hook` in `core` for `ulei-connectors serve` | ADR-0056 section 4 | `71cfaa33:0066-connector-serve-signal-hook.md` |
| 0089 | never used | no such record was ever merged | none |
| 0105 | never used | never merged (pull request #269); ADR-0117 has the decision taken instead | none |
| 0106 | Hive transitions (reserved) | never written: the number was reserved | `71cfaa33:0106-hive-transitions.md` |
| 0174 | never used | no such record was ever merged | none |
