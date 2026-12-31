## Context

目標主機是 2 vCPU / 8 GB 的 Ubuntu 26.04 VPS（kernel 7.0），上面已有另一套正式服務 `agents-*`：它佔用 loopback 8080/8081、有自己的 Cloudflare Tunnel，並在 Docker 網路 `agents-net` 執行沙箱容器。使用者決定共用這台，且資料從空白開始。

正式網域 `bandao-api.ccmos.tw`、`bandao-admin.ccmos.tw` 已寫死在上架的 App 內，必須維持不變。DNS 由 Cloudflare 代管。Repo 是公開的，不得出現主機識別值。

## Goals / Non-Goals

**Goals:**
- 用原網域恢復服務，不需要 App 改版。
- 合併到 `main` 後自動部署，壞版自動退回。
- 不影響同機的 `agents-*`。

**Non-Goals:**
- 匯入舊資料。
- 零停機部署、staging、HA MongoDB、集中式 log 或告警。
- 自動套用 `infra/hostinger/` 的變更；由操作者手動安裝。

## Decisions

### 1. Docker Compose，不用 K3s 或 Coolify 類平台

只有四個容器。Compose 沒有額外的控制平面，也不會搶走主機的 80/443 或接管 Docker。

### 2. 專用 Cloudflare Tunnel，不用 Caddy

主機不需新增公開 port，也不需處理憑證。不與 `agents` 共用 tunnel，兩邊的 token、設定與重啟互不影響。代價是 Cloudflare 成為必要路徑，但 DNS 本來就在那裡。

使用 `http2` 協定，與同機已驗證可用的 tunnel 相同。

### 3. MongoDB 7.0 容器

MongoDB 8.x 使用的 tcmalloc 在 Linux 6.19 以上有 rseq 不相容的崩潰問題（SERVER-121912、SERVER-122741），此主機為 7.0；另外 8.2 沒有 Ubuntu 26.04 的 apt repo。7.0 不使用該 tcmalloc，也與開發環境的 `mongo:7` 一致。

替代方案是 8.x 加 `GLIBC_TUNABLES`，但公開資料對該設定值說法不一，不適合拿正式資料驗證。從空白開始代表沒有降版問題。7.0 於 2027-08 EOL，升級另開 change。

### 4. 主機拉取，不由 Actions SSH 進來

Repo 公開，而主機的部署帳號等同 root 且與另一套服務共用。把 SSH key 放進 GitHub 等於讓 repo 被入侵時直接波及兩套服務。改為 Actions 只推 GHCR，主機每 2 分鐘檢查 `:main` 的 digest。GHCR package 設為公開，主機不需要任何 GitHub 憑證；image 內容本來就來自公開原始碼。

部署時記錄 digest 而非 tag，重開機不會意外換版。失敗的 digest 會被記住，避免反覆重試；unit 維持 failed，直到有新版。

### 5. Secrets 在主機上產生

MongoDB 三組密碼與 `BANDAO_SECRET_KEY` 由安裝腳本在主機上以 `openssl` 產生，檔案為 root 0600。只有外部服務的憑證（tunnel token、Resend、R2）需要操作者填入。

### 6. 備份沿用現有腳本，改存 Cloudflare R2

R2 相容 S3 API，只需指定 endpoint。使用班到專用 bucket 與僅限該 bucket 的 token。R2 token 的寫入權限包含刪除，因此以 bucket lock 保護 29 天，避免主機被入侵時備份一併遭刪。

加入 `MONGO_CONTAINER`：有設定時，MongoDB 工具透過 `docker exec` 執行。空白資料庫一開始無法通過原本的門檻，因此先檢查 `orgs >= 1` 並調低大小下限，資料累積後再調高。

### 7. Backfill 走 SSH tunnel

MongoDB 只綁主機 loopback。操作者的 Mac 用既有 SSH 存取建立 port forward，不需再維護 tailnet。

## Risks / Trade-offs

- [`agents` 的 Docker 權限等同 root，被入侵時會波及打卡與定位資料] → 使用者已接受；沙箱容器仍受其防火牆限制，無法連到班到的私有網段。後續可搬到獨立主機。
- [兩套服務互搶資源] → 每個容器設定 memory 與 CPU 上限，image 不在主機 build。
- [Docker 重啟會中斷兩套服務] → 容器設 `restart: unless-stopped`，會自動恢復。
- [部署有數秒中斷] → 接受；以健康檢查與自動退回限制影響。
- [自動部署失敗沒有主動告警] → unit 狀態與 `bandao-deploy status` 可查；告警列在 ROADMAP。
- [備份門檻調低後忘了調回] → 列為上線後的 task。
- [DNS、tunnel 與備份都在同一個 Cloudflare 帳號，失去帳號會同時失去服務與備份] → 定期另存一份封存檔到別處。
- [空白資料庫使商店審查用帳號失效] → 列為上線 task。

## Migration Plan

1. 合併後由 Actions 發佈 image，將兩個 GHCR package 設為公開。
2. 在主機執行安裝腳本並填入外部憑證，啟動 stack，於主機內驗證。
3. 在 Cloudflare 設定 tunnel 路由，取代兩個指向舊節點的 DNS 紀錄。
4. 建立 Org、管理者與 demo 帳號，跑 smoke checklist。
5. 啟用部署與備份 timer，完成一次 restore drill。

Rollback：舊環境已停擺，沒有可退回的平台。單一版本有問題時用 `bandao-deploy pin` 退版；整個 stack 有問題時 `docker compose down`（不加 `-v`）會保留資料，且不影響 `agents-*`。

## Open Questions

（無）
