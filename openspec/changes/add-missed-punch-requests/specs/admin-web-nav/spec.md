## MODIFIED Requirements

### Requirement: Authenticated pages share a single navigation layout, except pre-auth and zero-Org landing pages

The system SHALL provide a shared layout, applied to every authenticated admin-web page except `/login`, `/register`, `/no-org`, `/privacy`, and `/download` — this covers both pages that require an active Org (`/`, `/members`, `/cooldowns`, `/app-users`, `/checkin` and its sub-routes, `/attendance` and its sub-routes, `/settings/attendance`, `/settings/auth`, `/settings/api-tokens`, `/admin/join-requests`) and the org-agnostic-but-authenticated pages `/orgs/new` and `/orgs/join` (reachable without an active Org, but still meaningful to show the Org switcher on, since the caller may already belong to other Orgs). The layout consists of a persistent side navigation panel (containing the Org switcher and navigation links) and the page's own content area. No page covered by this layout SHALL duplicate the Org switcher or a "back to home" link in its own template — those affordances live in the shared layout only.

#### Scenario: Covered page renders inside the shared layout

- **WHEN** an authenticated user with an active Org navigates to `/members`
- **THEN** the side navigation panel (Org switcher + nav links) is visible
- **AND** the page's own content renders inside the layout's content area, without its own duplicate header/Org-switcher markup

#### Scenario: Org-agnostic-but-authenticated pages still use the shared layout

- **WHEN** an authenticated user with no active Org (or with other existing Org memberships) navigates to `/orgs/new` or `/orgs/join`
- **THEN** the side navigation panel is visible, including the Org switcher

#### Scenario: Pre-auth and zero-Org landing pages do not use the shared layout

- **WHEN** an authenticated user with no active Org is on `/no-org`, or any user is on `/login` or `/register`
- **THEN** the shared side navigation panel is not rendered

### Requirement: Navigation links are grouped by relationship, determined by role, from a single source

The system SHALL compute the navigation panel's contents from the caller's role in `current_org`, in one place shared by all covered pages (not duplicated per-page). The panel SHALL be structured, top to bottom, as: `打卡看板` (top-level, no children); `出勤表` (top-level, links to `/attendance`) with `補打卡簽核` (links to `/attendance/corrections`) as its child, both visible only to `admin` and only while the Org's attendance feature is enabled; `成員管理` (top-level, links to `/members`) with `加入申請` (links to `/admin/join-requests`) as its child, visible only to `admin`; `App 使用者` (top-level, links to `/app-users`) with `驗證來源` (links to `/settings/auth`) as its child, visible only to `admin`; a `進階工具` group label — not itself a link, since its three children are equally-weighted siblings with no single "primary" destination — visible only to `admin`, containing `出勤設定` (links to `/settings/attendance`, visible regardless of whether attendance is enabled), `API Token` (links to `/settings/api-tokens`) and `冷卻管理` (links to `/cooldowns`) as its children; and `下載 App` (top-level, no children) last. Child items SHALL always render expanded directly beneath their parent — the panel SHALL NOT implement collapse/expand (accordion) interaction for any group. Both `admin` and `member` SHALL see `打卡看板`, `成員管理`, `App 使用者`, and `下載 App`. Only `admin` SHALL additionally see `出勤表` and `補打卡簽核` (when enabled), `加入申請`, `驗證來源`, and the `進階工具` group (with its three children).

#### Scenario: Admin sees the full nested navigation, in order

- **WHEN** a dashboard `admin` views the side navigation panel in an Org with attendance disabled
- **THEN** it lists, top to bottom: 打卡看板, 成員管理 (with child 加入申請), App 使用者 (with child 驗證來源), 進階工具 (with children 出勤設定, API Token and 冷卻管理), 下載 App

#### Scenario: Parent items with children remain independently navigable

- **WHEN** an admin clicks the `成員管理` label itself (not its `加入申請` child)
- **THEN** the browser navigates to `/members`
- **AND** `加入申請` remains visible as its child, unaffected

#### Scenario: The 進階工具 group label is not itself a link

- **WHEN** an admin views the `進階工具` entry in the navigation panel
- **THEN** it renders as non-interactive text, not a clickable link
- **AND** its three children (`出勤設定`, `API Token`, `冷卻管理`) are each independently clickable links

#### Scenario: Member sees a flat reduced navigation; parents with no visible children render as plain links

- **WHEN** a dashboard `member` views the side navigation panel
- **THEN** it includes `打卡看板`, `成員管理`, `App 使用者`, and `下載 App`, in that order
- **AND** `成員管理` and `App 使用者` render as plain links with no visible child items, since their only children are admin-only
- **AND** no `進階工具` label or its children appear anywhere in the panel

#### Scenario: Attendance link follows the feature toggle

- **WHEN** an admin views the panel in an Org with attendance enabled
- **THEN** `出勤表` appears directly after `打卡看板`, with `補打卡簽核` as its child

#### Scenario: Member never sees attendance links

- **WHEN** a dashboard `member` views the panel in an Org with attendance enabled
- **THEN** none of `出勤表`, `補打卡簽核`, or `出勤設定` appears

## ADDED Requirements

### Requirement: Pending correction count is visible from the navigation

For an `admin` in an Org with attendance enabled, the navigation panel SHALL show the number of pending correction requests beside `補打卡簽核`, and SHALL show no badge when the count is zero or unavailable. The count SHALL refresh after a decision is made.

#### Scenario: Requests are waiting
- **WHEN** an admin views the panel while three requests are pending
- **THEN** `補打卡簽核` shows a badge with `3`

#### Scenario: Last request is decided
- **WHEN** an admin approves the only pending request
- **THEN** the badge disappears
