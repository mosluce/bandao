## Context

工具以 `api/` 的 example 形式存在，直接使用 `bandao-api` crate 的型別與 repository，並在每次執行時呼叫 `ensure_indexes`。

## Decisions

### D1：獨立專案以固定 commit 依賴 `bandao-api`

沿用同一份文件型別與 `reconcile_app_user`，不重寫一份。固定 commit 讓班到的改動不會直接影響工具，升級由工具端決定。

### D2：保留資料契約

已上架的 App 會解析 `legacy_backfill`，匯入過的資料也需要繼續讀取；移除 enum 值會讓這些資料無法反序列化。

### D3：索引只由 API 管理

工具不再呼叫 `ensure_indexes`，只檢查必要索引存在，缺少時停止。否則固定在舊版的工具可能覆蓋新版 API 建立的索引，例如軌跡的自動清除索引。

## Risks / Trade-offs

- [文件結構改變後，工具可能寫入舊格式] → 工具更新固定的 commit 並重跑自己的測試。
- [已安裝的舊版工具仍會呼叫 `ensure_indexes`] → 連到新的正式資料庫前，必須先以獨立專案的版本重新安裝。
