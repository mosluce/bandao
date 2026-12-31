## ADDED Requirements

### Requirement: Externally imported rows are readable and deduplicated

The system SHALL accept `checkin_events` and `location_pings` rows written
directly to the database by an import tool maintained outside this
repository. Imported checkin events SHALL carry `source = legacy_backfill`.
Imported rows in both collections SHALL carry the source document's id as
`legacy_source_id`. The API SHALL maintain a partial unique index on
`legacy_source_id` in both collections, enforced only where the field is
present. The import tool SHALL NOT create, replace, or drop indexes.

#### Scenario: Imported event is returned like any other event

- **GIVEN** a `checkin_events` row with `source = legacy_backfill`
- **WHEN** a dashboard user lists that AppUser's events for a range that includes it
- **THEN** the event is returned with `source = "legacy_backfill"`

#### Scenario: The same source record cannot be stored twice

- **GIVEN** a row with `legacy_source_id = X`
- **WHEN** another row with `legacy_source_id = X` is inserted into the same collection
- **THEN** MongoDB rejects the insert

#### Scenario: Live rows are not constrained

- **WHEN** multiple live-submitted rows without `legacy_source_id` are inserted
- **THEN** all of them are stored
