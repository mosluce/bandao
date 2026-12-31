## 1. 部署設定

- [x] 1.1 新增 `infra/hostinger/compose.yaml`（四個容器、資源上限、健康檢查、MongoDB 只綁 loopback）
- [x] 1.2 新增 MongoDB 使用者初始化腳本（`bandao`、`backup_user` 最小權限）
- [x] 1.3 新增 `bandao-deploy`（拉取、健康檢查、自動退回、pin/unpin/status）與 systemd timer
- [x] 1.4 新增安裝腳本：產生主機端 secrets、不覆蓋既有值、不自動啟動
- [x] 1.5 為 `bandao-deploy` 寫測試

## 2. CI

- [x] 2.1 `api.yml`、`admin-web.yml` 於 `main` 檢查通過後發佈 image 到 GHCR

## 3. 備份與 backfill

- [x] 3.1 備份與 drill 腳本支援 `MONGO_CONTAINER`；timer 固定 Asia/Taipei
- [x] 3.2 `legacy_backfill_run.sh` 支援 SSH tunnel
- [x] 3.3 備份與 drill 腳本支援 S3 相容 endpoint（R2）

## 4. 文件

- [x] 4.1 改寫 `DEPLOY.md` 的部署相關章節，更新 `infra/mongo-host/README.md`
- [x] 4.2 更新 `AGENTS.md`、`ROADMAP.md` 與 admin-web 內的 Zeabur 註解

## 5. 本機驗證

- [x] 5.1 shell 語法、compose 設定、`openspec validate --strict`、`bandao-deploy` 測試通過
- [x] 5.2 本機起完整 stack（不含 tunnel），驗證健康檢查、MongoDB 權限、註冊與 cookie、備份還原（S3 與 age 以替身代替，6.6 再實測）

## 6. 上線（需操作者確認）

- [x] 6.1 PR 合併，確認兩個 image 已發佈，GHCR package 設為公開
- [x] 6.2 主機安裝並填入 tunnel token、Resend key，啟動 stack，確認 `agents-*` 不受影響
- [x] 6.3 Cloudflare 設定兩條 tunnel 路由與 HTTPS 導向，取代舊 DNS 紀錄
- [ ] 6.4 註冊 Org 與管理者，重建 external-auth 設定與商店審查用 demo 帳號
- [ ] 6.5 跑完 DEPLOY.md 的 smoke checklist，啟用部署 timer
- [x] 6.6 建立 R2 bucket（lifecycle、bucket lock、限定 token）並填入設定，完成首次備份與 restore drill，啟用備份 timer
- [x] 6.7 匯入工具已移出本 repo，Mac 上的排程已停用並移除；日後恢復匯入由該工具的專案處理
- [ ] 6.8 資料累積後調高 `ASSERT_COLLECTION` / `ASSERT_MIN_COUNT` / `MIN_ARCHIVE_BYTES`
