## Why

`/privacy` 對外承諾位置軌跡「90 天，到期後由系統自動清除」，但 90 天 TTL 索引已在 `add-legacy-backfill-windows-and-pings` 拿掉，目前無限期保留。實際行為必須回到與承諾一致。

## What Changes

- **BREAKING（資料）**：`location_pings` 恢復 90 天自動清除，從 `occurred_at_client`（軌跡實際發生的時間）起算。新的正式資料庫從空白開始，沒有既有軌跡會因此被刪除。
- 匯入的舊軌跡同樣適用，不設例外；舊系統的 `at` 即為 `occurred_at_client`。
- 打卡事件不受影響，仍依原有保留期。

**不在本次範圍**：備份檔的保留期、打卡事件 5 年保留期的自動化、依 Org 設定保留天數。

## Capabilities

### New Capabilities

（無）

### Modified Capabilities

- `location-tracking`: 軌跡由無限期保留改為 90 天自動清除。

## Impact

- **api/**：`location_pings` 索引、相關註解與測試。
- **資料庫**：部署啟動時建立 TTL 索引，MongoDB 隨即在背景開始刪除。
- **admin-web / app**：無程式改動；超過 90 天的日期將查無軌跡，打卡點仍在。
- **`/privacy`**：文字不需修改。
