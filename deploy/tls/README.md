# AGV Fleet Studio — 廠區正式上線 HTTPS／TLS 反向代理部署指南

本目錄提供兩種廠區內網反向代理範本，讓所有瀏覽器與外部 MES／ERP API 流量都透過 **HTTPS（TLS 1.2+）** 加密，後端 7 個 Rust 服務維持監聽本機 `127.0.0.1` 或隔離管理網段。

| 檔案 | 適用場景 |
|---|---|
| `Caddyfile` | **推薦（最省事）**：單一執行檔、內建內網自動 CA（`tls internal`），免手動續約 |
| `nginx-agv-fleet.conf` | 廠區已有標準 Nginx 或企業自發 CA 憑證（`server.crt` / `server.key`） |

## 1. 上線前安全必備設定

1. **服務間內部驗證**：啟動所有服務前設定相同環境變數（至少 16 字元隨機密鑰）：
   ```powershell
   $env:RCS_INTERNAL_TOKEN = "請替換為32字元以上隨機密鑰"
   ```
2. **操作員帳號與角色權限**：複製 `operators.example.json` 為 `data/operators.json`，使用 `admin`／`operator`／`viewer` 分級管理，並變更預設密碼。
3. **跨機部署**：若外部介接入口（`:8210`）或 AGV 車載電腦位於不同主機，設定 `RCS_DEPLOYMENT_FILE`（參考 `deployment.cross-host.example.json`），並限制防火牆僅允許反向代理與車載網段存取。

## 2. 產生廠區內網自簽憑證（Nginx 用）

若廠區無企業 CA，可用 OpenSSL 產生 3 年期 SAN 憑證：

```bash
mkdir -p /etc/agv-fleet/tls
openssl req -x509 -newkey rsa:2048 -sha256 -days 1095 -nodes \
  -keyout /etc/agv-fleet/tls/server.key \
  -out /etc/agv-fleet/tls/server.crt \
  -subj "/CN=agv-fleet.factory.local" \
  -addext "subjectAltName=DNS:agv-fleet.factory.local,IP:192.168.10.10"
```

將 `server.crt` 匯入操作員電腦的「受信任的根憑證授權單位」即可消除瀏覽器警示。

## 3. 啟動反向代理

- **Caddy**：
  ```bash
  caddy run --config deploy/tls/Caddyfile
  ```
- **Nginx**：
  ```bash
  sudo cp deploy/tls/nginx-agv-fleet.conf /etc/nginx/conf.d/agv-fleet.conf
  sudo nginx -t && sudo systemctl reload nginx
  ```

## 4. 預設加密埠對照

| 外部 HTTPS 入口 | 轉發至本機服務 | 用途 |
|---|---|---|
| `https://<host>:443` 或 `:8441` | `127.0.0.1:8211` | RCS 車隊調度與地圖管理 |
| `https://<host>:8440` | `127.0.0.1:8210` | 外部介接入口（MES／ERP API v1） |
| `https://<host>:8445` | `127.0.0.1:8215` | WCS 作業流程與人工確認頁 |
| `https://<host>:8446` | `127.0.0.1:8216` | ECS 設備握手控制台 |
