## ADDED Requirements

### Requirement: Images are published from main only after checks pass

On `push` to `main`, the `api` and `admin-web` workflows SHALL publish a container image to GHCR, tagged with the commit SHA and `main`, only after that workflow's check job succeeds. Publishing SHALL NOT run for pull requests. Runs on `main` SHALL be serialized per workflow so an older commit cannot overwrite the `main` tag of a newer one. Only the publishing job SHALL hold package write permission.

#### Scenario: Failing check publishes nothing

- **WHEN** the check job fails on a push to `main`
- **THEN** no image is published

#### Scenario: Pull request publishes nothing

- **WHEN** a workflow runs for a pull request
- **THEN** the publishing job is skipped

## MODIFIED Requirements

### Requirement: Per-component required checks report on every PR but build only changed components

The CI system SHALL define one GitHub Actions workflow per component (`api`, `admin-web`, `app`), each exposing exactly one required status check with a stable name (`fmt + clippy + test`, `typecheck + test + build`, `analyze + test` respectively). On `pull_request`, each workflow SHALL trigger unconditionally (no `paths:` filter) so its check always reports and never blocks branch protection with a permanently-pending status. Within the job, the workflow SHALL detect whether its component's paths changed and SHALL execute the heavy verification steps (toolchain setup, caching, build, lint, test) only when they did; when they did not, the job SHALL still conclude `success` so the required check reports green without building the component. On `push` to `main`, each workflow SHALL retain a `paths:` filter so it runs only when its component changed.

#### Scenario: PR touching only one component builds only that component

- **WHEN** a pull request changes files only under `app/`
- **THEN** the `analyze + test` check runs its full verification steps
- **AND** the `fmt + clippy + test` and `typecheck + test + build` checks report `success` without running their build/lint/test steps
- **AND** all three required checks are green so the PR is mergeable

#### Scenario: PR touching multiple components builds each of them

- **WHEN** a pull request changes files under both `api/` and `admin-web/`
- **THEN** the `fmt + clippy + test` and `typecheck + test + build` checks run their full steps
- **AND** the `app` check (`analyze + test`) reports `success` without running its steps

#### Scenario: A skipped component never leaves a required check pending

- **WHEN** a pull request does not touch a given component
- **THEN** that component's required status check still reports a terminal `success` conclusion
- **AND** the pull request is not blocked waiting on a check that never runs

#### Scenario: A skipped component is announced for reviewers

- **WHEN** a component's heavy steps are skipped because it was not changed
- **THEN** the job emits a `::notice::` naming the skipped component
- **AND** a reviewer can tell which components were actually verified without reading the full logs
