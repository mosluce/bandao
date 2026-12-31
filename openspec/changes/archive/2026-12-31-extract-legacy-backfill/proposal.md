## Why

`legacy_backfill` 依單一客戶的舊系統欄位寫成，並不通用；其他客戶若需要匯入，也要各自訂製。它不該留在產品的程式庫。

## What Changes

- 將匯入工具（程式、測試、排程腳本、規格、操作說明）移到獨立專案，不再隨本 repo 維護。
- 班到保留匯入資料的讀取與防重複契約：`source = legacy_backfill`、`legacy_source_id` 與其唯一索引。
- 對外 API、資料庫內容與索引都不變。

## Capabilities

### New Capabilities

（無）

### Modified Capabilities

- `legacy-checkin-backfill`: 整個 capability 移除，規格隨工具搬出。
- `checkin-events`: 補上外部匯入工具所依賴的資料契約。

## Impact

- **api/**：刪除工具與只有它使用的 `upsert_legacy`；`reconcile_app_user` 仍由啟動修復使用。
- **DEPLOY.md**：移除 hourly backfill 章節。
- **admin-web / app / 資料庫**：無變更。
- 已安裝在操作者 Mac 上的排程是獨立副本，不受本變更影響。
