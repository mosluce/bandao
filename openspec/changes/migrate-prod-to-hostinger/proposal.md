## Why

Zeabur 已停止運作，正式環境（api、admin-web、MongoDB）目前無法連線。需要在 Hostinger VPS 上重建正式環境，並補上原本由 Zeabur 提供的 build、rollout、TLS 與 rollback。

## What Changes

- **BREAKING** 正式資料庫從空白開始，不匯入舊資料。Org、管理者、App 使用者、external-auth 設定與商店審查用的 demo 帳號都要重建；既有 session 全部失效。
- 正式環境改為單一 Hostinger VPS 上的 Docker Compose stack：`api`、`admin-web`、`mongo`、`cloudflared`。
- 對外入口改為班到專用的 Cloudflare Tunnel，主機不開放 80/443。
- MongoDB 改跑容器版 7.0，只綁主機 loopback；不再依賴 Tailscale。
- GitHub Actions 在 `main` 的檢查通過後 build image 並推到 GHCR；主機以 timer 主動拉取並部署，健康檢查失敗自動退回前一版。
- 備份腳本支援對容器內的 MongoDB 執行，排程時區固定為 Asia/Taipei。
- 備份目的地由 AWS S3 改為 Cloudflare R2。
- 舊系統 hourly backfill 支援經 SSH tunnel 連到正式 MongoDB。
- `DEPLOY.md`、`AGENTS.md`、`ROADMAP.md` 移除對 Zeabur 的現行指引。

## Capabilities

### New Capabilities

（無）

### Modified Capabilities

- `prod-deployment`: 平台、入口、MongoDB 網路邊界、自動部署、secrets 位置與 runbook 要求改為 Hostinger 架構；新增與同機服務隔離的要求。
- `ci-pipeline`: 在 `main` 的 push 上，`api` 與 `admin-web` workflow 於檢查通過後額外發佈 image。

## Impact

- `infra/hostinger/`（新增）、`infra/mongo-host/`
- `.github/workflows/api.yml`、`.github/workflows/admin-web.yml`
- `api/scripts/legacy_backfill_run.sh`；`api/` 程式碼與對外 API 不變
- `admin-web/Dockerfile`、`admin-web/nginx.conf`（只改註解）
- `app/` 不變：正式網域維持不變，不需要重新送審
- 外部系統：Cloudflare（Tunnel、DNS）、R2、GHCR、Resend
