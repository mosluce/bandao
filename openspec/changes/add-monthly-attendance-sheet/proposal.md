## Why

班到目前只記錄打卡事件，回答不了「這個人這個月正不正常出勤」。沒有 HR 系統的小公司每到月底，仍要人工把打卡紀錄對成算薪用的出勤表。這個 change 讓固定工時的公司能直接從班到拿到月出勤表。

這是讓班到能獨立當小公司出勤主系統的第 1 階段。已有 HR 系統的 Org（例如透過 `checkin-export-zhengdan` 匯出的客戶）不受影響：功能按 Org 開關，預設關閉。

## What Changes

- 新增 Org 層級的出勤功能開關，預設關閉。
- 新增固定工時設定：工作日、上下班時間、休息時段、遲到寬限分鐘數與起算方式、可提早打卡分鐘數。Org 一組預設，員工可個別覆寫；設定帶生效日，修改不會改寫過去月份的結果。
- 新增 Org 休假日曆：admin 手動標記放假日與補班日。
- 新增員工出勤起訖日，避免月中到職或離職的人被算成缺勤。
- 新增月出勤表：依打卡事件即時計算每人每日的實際工時、遲到、早退、班外時間、缺下班卡、無打卡紀錄，並提供月彙總。
- 新增月出勤表 xlsx 匯出。
- admin-web 新增「出勤表」與「出勤設定」頁，僅 admin 可見。

**不在本次範圍**：輪班與跨日班表、只看總時數的工時制、補打卡、請假、加班認定、特休、月結鎖定、薪資計算、App 端畫面（含未打下班卡時按鈕自動恢復為「上班」）、內建國定假日資料。

## Capabilities

### New Capabilities

- `work-schedule`: 出勤功能開關、固定工時設定（Org 預設、員工覆寫、生效日）、休假日曆、員工出勤起訖日。
- `attendance-sheet`: 打卡事件配對成班次、每日出勤判定、月出勤表查詢與 xlsx 匯出。

### Modified Capabilities

- `admin-web-nav`: 導覽新增僅 admin 可見的「出勤表」與「出勤設定」，共用 layout 涵蓋對應頁面。

## Impact

- **api/**：新增 `work_schedules`、`org_calendar_days` 兩個 collection 與索引；`Org.settings.attendance.enabled`；`AppUser` 新增兩個選填日期欄位；新增 `/attendance/*` endpoints；`PATCH /orgs/me/settings` 新增一個選填欄位；新增 `chrono-tz` 依賴。
- **admin-web/**：兩個新頁面、composable、API 型別、導覽。
- **app/**：無改動。
- **既有資料**：不需 migration，`checkin_events` 不會被改寫。
