#!/usr/bin/env bash
set -euo pipefail

# AGV Linux 車載電腦啟動腳本
# 用法範例：
#   VEHICLE_ID=CT-SIM-01 RCS_DEPLOYMENT_FILE=/etc/agv/deployment.json ./deploy/linux/start-agv.sh

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"

VEHICLE_ID="${VEHICLE_ID:-CT-SIM-01}"
RCS_DATA_DIR="${RCS_DATA_DIR:-${REPO_ROOT}/data}"
BIN="${AGV_BIN:-${REPO_ROOT}/target/release/rust-rcs-lab}"

if [[ ! -x "${BIN}" ]]; then
  echo "[start-agv] 找不到執行檔 ${BIN}，開始以 cargo build --release 編譯..."
  (cd "${REPO_ROOT}" && cargo build --release)
fi

mkdir -p "${RCS_DATA_DIR}"
export RCS_DATA_DIR

if [[ -n "${RCS_DEPLOYMENT_FILE:-}" ]]; then
  echo "[start-agv] 使用部署設定檔: ${RCS_DEPLOYMENT_FILE}"
  export RCS_DEPLOYMENT_FILE
else
  echo "[start-agv] 未設定 RCS_DEPLOYMENT_FILE，使用預設本機位址 (127.0.0.1)"
fi

echo "[start-agv] 啟動 AGV 車端服務: vehicle_id=${VEHICLE_ID}, data=${RCS_DATA_DIR}"
exec "${BIN}" --role agv --vehicle-id "${VEHICLE_ID}"
