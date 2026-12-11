# Linux 車載電腦部署說明（AGV Agent）

本目錄提供 Linux（x86_64 / ARM64）AGV 車載電腦的啟動腳本與 `systemd` 服務範本。

## 1. 在 Linux 車載電腦編譯

```bash
git clone https://github.com/wkltueserc20/agv-fleet-studio.git /opt/rust-rcs-lab
cd /opt/rust-rcs-lab
cargo build --release
chmod +x deploy/linux/start-agv.sh
```

## 2. 建立跨機部署設定檔（`/etc/agv/deployment.json`）

複製專案根目錄的 `deployment.cross-host.example.json` 並修改為實際區網 IP：
- `8211`（RCS 伺服器）：`connect` 填 RCS 電腦 IP（例如 `192.168.1.10:8211`）
- `8212`（CT-SIM-01）：`listen` 填 `0.0.0.0:8212`，`connect` 填本台 Linux AGV 的 IP（例如 `192.168.1.101:8212`）
- `8213`（CT-SIM-02）與 `8214`（CT-SIM-03）依此類推

## 3. 前景測試啟動

```bash
VEHICLE_ID=CT-SIM-01 \
RCS_DEPLOYMENT_FILE=/etc/agv/deployment.json \
/opt/rust-rcs-lab/deploy/linux/start-agv.sh
```

開另一個終端檢查健康狀態：

```bash
curl -s http://127.0.0.1:8212/health
```

## 4. 安裝為 `systemd` 開機自動啟動（選用）

```bash
sudo mkdir -p /etc/agv /var/lib/agv-agent
sudo cp /opt/rust-rcs-lab/deploy/linux/agv-agent.service /etc/systemd/system/agv-agent.service
# 編輯 User、VEHICLE_ID 與路徑後：
sudo systemctl daemon-reload
sudo systemctl enable --now agv-agent.service
sudo journalctl -u agv-agent.service -f
```

## 5. 正式區網安全設定（選用）

- **服務間認證 Token**：在 RCS、WCS、ECS、介接入口與各台 Linux AGV 上設定相同的環境變數 `RCS_INTERNAL_TOKEN`（至少 16 字元），啟用後所有跨服務 HTTP 呼叫自動附帶 `X-Internal-Token` 並拒絕偽造的 `X-Lab-Source` 標頭。
- **操作員登入與角色權限（RBAC）**：在 RCS／WCS／介接入口放置 `data/operators.json`（參考根目錄 `operators.example.json`），支援 `admin`、`operator`、`viewer` 三級角色與 `HttpOnly` Cookie Session（`/api/auth/login`、`/api/auth/logout`、`/api/auth/me`、`/api/auth/hash`）。未設定時維持本機免登入模式。
