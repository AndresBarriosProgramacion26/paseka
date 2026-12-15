# ADR-0185: aws-lc-rs is the TLS provider of every agent, with the hybrid X25519MLKEM768 first

Status: accepted
Date: 2026-12-16
Affects: crates/channels, crates/engine, crates/feedback, crates/plugin-garmin, dep:rustls, dep:aws-lc-rs, Cargo.lock, ci/budgets.sh, deny.toml
Takes over: ADR-0183 (the ring provider set per agent; the section "From ADR-0183" of ADR-0015).
Relates to: ADR-0015 (the TLS stack), ADR-0017 (`paseka-tg`), ADR-0137 (`paseka-feedback-upload`), ADR-0151 (plugin-garmin's TLS), ADR-0164 (size budgets), ADR-0128 (the stash's `ring`)

## Context

- rustls 0.23.48 deprecates `rustls::crypto::ring::default_provider`: ring has no post-quantum key
  exchange. ADR-0183 kept ring for the time being, with an `#[allow(deprecated)]` at each agent
  and pasekahq/paseka#826 for the move.
- ureq 3.6 defaults to aws-lc-rs so that clients get the hybrid X25519MLKEM768 (ML-KEM-768 per
  FIPS 203 with X25519, draft-ietf-tls-ecdhe-mlkem). A session's keys then hold while either
  half holds, so traffic recorded today stays closed if X25519 alone is broken later.
- The owner decided the move on 2026-12-15 (#826): every agent goes to aws-lc-rs, the budgets of
  the binaries that link TLS rise to the measured sizes.

## Decision

1. `crates/channels`, `crates/engine` (feature `web`), `crates/feedback` and
   `crates/plugin-garmin` depend on `rustls` 0.23 with `default-features = false,
   features = ["aws_lc_rs", "std", "tls12"]`. `ureq` keeps `default-features = false,
   features = ["rustls-no-provider", "rustls-webpki-roots"]`.
2. Every ureq agent sets
   `TlsConfig::builder().unversioned_rustls_crypto_provider(aws_lc_rs::default_provider())`, and
   plugin-garmin builds its `ClientConfig` with the same provider. The provider stays named in
   the code, so no agent depends on the provider ureq or rustls would pick by itself.
3. The provider's default groups are kept: X25519MLKEM768, secp384r1, X25519, secp256r1. The
   client sends the hybrid share and its X25519 component share in one `ClientHello`, so a server
   without the hybrid group answers on X25519 with no extra round trip. A unit test at each agent
   checks that X25519MLKEM768 comes first.
4. No `#[allow(deprecated)]` around a TLS provider remains.
5. `ring` stays where it is not TLS: the stash's AES-256-GCM, ECDH P-256 and HKDF (ADR-0128) and
   the SHA-256 of a stored page's name in `paseka-web` (ADR-0021). The binaries that link both
   the stash and TLS (`paseka-tg`, `paseka-web`) carry both libraries.

## Consequences

- New crates in `Cargo.lock`: `aws-lc-rs`, `aws-lc-sys` and their build helpers (`cmake`, `dunce`,
  `jobserver`, `getrandom` 0.4). `aws-lc-sys` compiles aws-lc's C and assembly with the `cc`
  toolchain the musl build already needs for bundled SQLite and `ring`; its bindings for
  x86_64 and aarch64 musl are pregenerated, so no bindgen or libclang is needed.
- Licences: `aws-lc-rs` is `ISC AND (Apache-2.0 OR ISC)`, `aws-lc-sys` 0.48 is
  `ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND ...`; each is already
  in `[licenses].allow`, so `deny.toml` keeps its list. The OpenSSL licence of older `aws-lc-sys`
  releases is not needed.
- Sizes, static musl x86_64 release builds measured by the `budgets` jobs of CI:

SIZES_TBD

- The budgets of these binaries in `ci/budgets.sh` rise to the measured size with the margin
  named in the table, by the owner's decision of 2026-12-15; ADR-0015, ADR-0017 and ADR-0137 keep
  their reasoning, the limits are this record's.
- Build time: CI_TBD
