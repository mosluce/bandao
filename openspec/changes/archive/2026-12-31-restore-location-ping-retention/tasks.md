## 1. Retention (api)

- [x] 1.1 In `ensure_indexes`, replace the unconditional drop of `location_pings_ttl` with: drop only when the existing definition differs, then create the 90-day TTL index on `occurred_at_client`
- [x] 1.2 Rewrite `tests/location_tracking_ttl.rs`: index key and expiry, replacement of the old `occurred_at_server` definition, repeated startup, and actual deletion of expired live, imported, and late-synced pings while recent ones remain
- [x] 1.3 Update comments that describe unbounded retention (`domain.rs`, `db/mod.rs`, `handlers/range.rs`)

## 2. Verification

- [x] 2.1 Run `cargo fmt --check`, `cargo clippy --all-targets`, and `cargo test`
- [x] 2.2 Confirm a date older than 90 days renders in admin-web and the app with checkin events and no pings (covered by the existing "zero pings" tests; no UI code changed)

## 3. Production rollout

- [x] 3.1 Confirm with a read-only count that the target database has no expired pings
- [x] 3.2 Deploy and verify the index exists
