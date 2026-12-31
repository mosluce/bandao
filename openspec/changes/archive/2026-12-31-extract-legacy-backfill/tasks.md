## 1. Extraction

- [x] 1.1 Move the importer, its tests, scripts, spec, and instructions to a standalone project
- [x] 1.2 Standalone project: check required indexes instead of creating them; tests pass

## 2. Removal

- [x] 2.1 Delete the importer, `upsert_legacy`, and its scripts and tests from `api/`
- [x] 2.2 Remove the `DEPLOY.md` section and update comments that point to the importer

## 3. Verification

- [x] 3.1 Run `cargo fmt --check`, `cargo clippy --all-targets`, and `cargo test`
