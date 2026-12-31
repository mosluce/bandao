## Why

設定外部資料庫驗證時，管理員必須先知道客戶的資料表與欄位名稱，再手寫登入與同步兩段 SQL。拼錯欄位、漏掉佔位符或型別不符，都要到「試登入」才會發現。正式資料庫剛重建，所有客戶的設定都要重填，正是改善的時機。

## What Changes

- 填好主機與連線帳密後，可連線讀取資料庫清單、資料表／檢視表與欄位。
- 新增點選式查詢編輯器：選資料表，指定帳號、密碼、唯一識別、顯示名稱四個欄位，並以點選方式加入 where 條件。
- 登入查詢與同步查詢由後端依點選結果一次產生，介面即時顯示產生的 SQL。
- 儲存點選設定，下次開啟可繼續編輯。
- 保留手寫 SQL 模式，供 join、密碼雜湊等進階情境使用；既有設定以此模式開啟，不需遷移。
- 已存的連線密碼只會用於原本的主機、連接埠與帳號；改變任一項時必須重新輸入密碼。**既有的儲存與試登入端點也適用。**
- 外部資料庫連線加上逾時。

## Capabilities

### New Capabilities

（無）

### Modified Capabilities

- `external-db-auth`: 新增資料庫結構讀取、點選式查詢產生、已存密碼重用限制與連線逾時；設定文件新增選填的 `query_builder`。

## Impact

- `api/`：`handlers/external_auth.rs`、`auth/providers/mssql.rs`、`auth/providers/` 新增查詢產生模組、`domain.rs`；新增四個 admin-only 端點
- `admin-web/`：`pages/settings/auth.vue` 拆出查詢編輯器元件、`useExternalAuth`、`types/api.ts`
- MongoDB：`orgs.settings.external_auth.query_builder`（選填）；無 migration、無索引變更
- `app/`：不受影響
