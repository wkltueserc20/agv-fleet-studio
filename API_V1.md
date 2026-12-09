# 標準上游 API v1

本版將文件的核心介接流程接進本機原型。不是任何廠商的相容 API；不複製廠商地址、認證或實車協定。

開啟 [標準 API 工作台](http://127.0.0.1:8210/v1)，機器可讀規格位於 [OpenAPI](http://127.0.0.1:8210/api/v1-openapi.json)，原始檔為 `docs/openapi-v1.json`。

## 系統分工

```mermaid
flowchart LR
  U[外部系統／人員] -->|Bearer + v1 JSON| I[介接入口 :8210]
  I -->|已識別的客戶與請求| W[WCS :8215：任務步驟／等待／取消]
  W -->|保留車輛／MOVE 子任務| R[RCS :8211：選車／路徑／交管]
  R --> A[三台獨立 AGV 模擬程序]
  W -->|LIFT／DROP 對應 PICK／DROP| E[ECS :8216：模擬設備交接]
  W --> O[磁碟事件佇列]
  O -->|HMAC 簽章回呼| U
```

新版外部任務保存在 `data/missions-v1.json`，由 WCS 持有；RCS 只持有帶內部 job_id 的移動子任務與資源預留。既有 `wcs.json`、`ecs.json`、`rcs.json` 保留，原操作畫面與歷史資料仍使用原本接口。新版任務不會混成舊版固定來源／目的地作業。

## 第一次使用

1. 以原本的啟動方式啟動七個程序，進入 `/v1`。
2. 開啟本機 `data/api-clients.json`，將 `local-demo` 的 `apiKey` 貼入工作台。第一次啟動自動產生隨機 Key 與回呼密鑰，頁面不會自動公開它們。
3. 選「點到點＋等待放行」或「取料 → 中繼等待 → 放料」，檢查內容後送出。
4. 右側可選任務，查看步驟與車號；等待上游時載入正常放行請求，再按送出。
5. 想重送同一請求時保留 Idempotency-Key；提出另一個操作時換新 UUID。頁面的常用操作會自動產生新 UUID。

設定檔格式（以下均為占位值，不能直接拿來當正式密鑰）：

```json
{
  "clients": [
    {
      "clientId": "customer-a",
      "apiKey": "REPLACE_WITH_A_RANDOM_SECRET_AT_LEAST_32_CHARACTERS",
      "callbackUrl": "https://upstream.example.com/agv/events",
      "callbackSecret": "REPLACE_WITH_ANOTHER_RANDOM_SECRET_AT_LEAST_32_CHARACTERS"
    }
  ]
}
```

API Key 與 callbackSecret 至少 32 字元，各客戶的 clientId 與 API Key 不可重複。未提供回呼時 callbackUrl 必須為 `null`，事件保留為 UNCONFIGURED，設定後補送。設定會在下次驗證或傳送時讀取；請以完整檔案原子替換，避免編輯到一半的內容造成暫時驗證失敗。不要將真實密鑰提交 Git；整個 `data/` 已被忽略。請妥善限制本機使用者對這個檔案的存取。

## API

Base URL：`http://127.0.0.1:8210/api/v1`。JSON UTF-8。所有路徑需要 `Authorization: Bearer {apiKey}`；所有 POST 還需要 UUID `Idempotency-Key`。

| 方法 | 路徑 | 功能 |
|---|---|---|
| GET | `/capabilities` | 實際能力與模擬限制 |
| POST | `/missions` | 建立多步驟任務 |
| GET | `/missions` | 依 status、robotId、from、to 篩選；offset／limit 分頁 |
| GET | `/missions/{missionCode}` | 查詢任務狀態 |
| POST | `/missions/{missionCode}/resume` | 正常上游放行，內容 `{"stepIndex": 1}` |
| POST | `/missions/{missionCode}/cancel` | 取消，內容 `{"mode":"SAFE","reason":"取消原因"}` |
| GET | `/robots` | 三台車況 |
| GET | `/robots/{robotId}` | 單車車況 |
| POST | `/events/{eventId}/replay` | 本機管理補充：死信重新排送，內容 `{}` |

所有回應為 `code / message / requestId / data`。200 可能只代表命令已受理；執行結果仍需查詢 status 或接收事件。錯誤對應 400 INVALID_PARAM、401 UNAUTHORIZED、404 NOT_FOUND、409 CONFLICT、422 NOT_SUPPORTED、500 INTERNAL。

同一客戶、同一 Idempotency-Key、相同命令會**重播第一次已保存的完整回應**，不重做動作；換了內容、方法或路徑回 409。不同 Key 但相同 missionCode／相同計畫回 DUPLICATE；計畫不同回 409。missionCode 只允許英數、點、底線、減號，最長 64 字元，依客戶隔離。查詢與取消不能操作另一客戶的任務。

步驟支援 NODE、AREA；動作 NONE、LIFT、DROP；waitFor 為 NONE 或 UPSTREAM。最多 32 步。LIFT／DROP 必須指定已配置的設備站 A、B、C、WIP、CUT、CNC、OVEN、PACK；LIFT 後必須有 DROP，不能帶貨結束並釋放車。AREA 支援 STANDBY（S1/S2）、IDLE（I1/I2）、PARKING（P1/P2/P3），解析成目前最近的一個區內點並保存，後續仍由 RCS 管交管；不包含充電、庫存或容器選位。

```json
{
  "missionCode": "M-001",
  "robotType": "LIFT",
  "robotIds": [],
  "priority": 60,
  "steps": [
    {"target":{"type":"NODE","code":"A"},"action":"LIFT","waitFor":"NONE"},
    {"target":{"type":"NODE","code":"P1"},"action":"NONE","waitFor":"UPSTREAM"},
    {"target":{"type":"NODE","code":"B"},"action":"DROP","waitFor":"NONE"}
  ],
  "extra": {}
}
```

priority 為 1–100，較高者對其候選車有優先分配權；候選車未重疊的任務可各自進行。不搶占已保留／執行中的車，也不改變舊接口任務排序。robotIds 可指定候選車清單，空清單代表三台都可選。

時間使用帶時區的 ISO8601（目前輸出 UTC `Z`，等同有明確時區），currentStep／stepIndex 從 0 起算。from／to 依建立時間篩選，支援 ISO8601 時區；建議外部每 5–15 秒查詢，內部 RCS 輪詢維持原頻率。

## 狀態、放行與取消

- CREATED → ASSIGNED → RUNNING → COMPLETED。
- WAITING／UPSTREAM：已完成該站動作，等待外部放行。resume 只接受目前 stepIndex，並重新確認車在線、未暫停、停在該站且回報已完成。即使最後一站也要放行後才結單。
- CANCELLING：取消已保存，尚未確認停止與資源釋放。SAFE 完成當前移動或設備動作後停止，不再開始下一步；FORCE 立刻提出軟體停止，並不是實體安全急停。
- CANCELLED：已確認可以解除預留。載貨、站間位置、設備結果不明或 60 秒無法驗證，轉 ATTENTION_REQUIRED，保留資源。
- ATTENTION_REQUIRED 是可人工處理的異常狀態，不是 FAILED，也不能用正常 resume 跳過。新版內部人工確認／復原已提供 WCS 專用入口；不應把新版 internalJobId 交給舊版 /api/jobs 復歸。
- WCS 重啟會將已派車且未結束的新版任務轉 ATTENTION_REQUIRED；模擬車重啟會遺失車端動作狀態，因此不自動假定已完成，也不釋放預留。尚未派車的 CREATED 任務可繼續排隊。

FAILED 保留給已確定的終態失敗；目前設備結果不明會進人工確認，不能為了發出 MISSION_FAILED 而將未知狀態結單。

## 事件回呼

WCS 產生 MISSION_STARTED、MISSION_STEP_ARRIVED、MISSION_WAITING、MISSION_COMPLETED、MISSION_CANCELLED；MISSION_FAILED 保留終態失敗用。額外的 MISSION_ATTENTION_REQUIRED 告知人工介入需求。到站事件先於設備動作完成；MISSION_WAITING 表示本步驟設備動作已完成而開始等上游。

每個事件與原始 JSON 本文同任務狀態一起寫入磁碟，傳送由另一個工作執行緒處理。HTTP 2xx 才記為 DELIVERED；首次傳送加 4 次重試，間隔 1、5、30、120 秒，耗盡成 DEAD_LETTER。重送使用相同 eventId／原始本文；重啟後保留未完成傳送和收據。無法確認對方是否收到時允許重送，因此接收端必須以 eventId 持久化去重；事件可能因重試而亂序，不能依抵達順序推斷最新狀態。

`X-Signature` 為 `HMAC-SHA256(raw UTF-8 body, callbackSecret)` 的**小寫十六進位**，先驗簽再解析。接收端應記錄 eventId，並依 occurredAt 實作符合重試時間的重放政策；已處理事件仍回 2xx。URL 只從管理設定取得，不能在任務請求內任意指定。支援 HTTPS；本機測試才允許 loopback HTTP。不追隨重新導向，不使用系統代理，連線上限 5 秒、整個請求上限 10 秒。回應本文不需保存；收據記錄嘗試次數、時間、HTTP 狀態及是否確認。

工作台可查看每次收據、暫停畫面更新，以及載入死信重送命令。API Key、回呼密鑰不進入 API 傳輸紀錄。

## 限制與下一階段

2026-11-18 已補齊新版任務人工異常處理，操作方式見下方。

目前 extensions 回傳空清單；device-handshake、advanced-mission、robot-control、container、map 未實作的操作回 422。未知請求欄位回 400，不默默忽略。現有設備模擬信號不能等同已完成文件的設備握手擴充。

車型 LIFT 為模擬能力；電量是固定模擬值，座標仍為 SCHEMATIC，不能標成 mm；theta 未量測回 null。車況可共用查看，但不公開其他客戶的 missionCode。

預設綁定 127.0.0.1。隔離測試網路可依 README 設定位址；正式上線需 TLS 入口、內部服務身分驗證、撤銷與輪替密鑰、流量限制、任務／事件封存、實車狀態上報與設備協定。既有舊接口與診斷頁仍是無認證的本機管理功能，**不能把這七個埠直接開給外部**。任務保存上限目前 10,000；尚未有自動封存。

驗證：`tests/v1.py` 使用獨立測試資料啟動七個程序，涵蓋認證、客戶隔離、重送與衝突、多步驟搬運、正常放行、取消、AREA、回呼驗簽／重試及重啟保存。`tests/v1_priority.py` 驗證優先分配、不搶占、跨客戶同編號、未設定回呼保留與內部錯誤請求。既有整張作業的回歸仍由 `tests/workflow.py`、`tests/job_cancel.py`、`tests/contracts.py` 涵蓋。

## 內部 WCS 人工確認（2026-11-18）

入口：[新版任務人工確認](http://127.0.0.1:8215/v1-review)。WCS 待人工確認清單已合併舊版與 v1 異常，使用相同黃／紅提醒政策，顯示查得的原車、道路及點位保留；v1 任務另標客戶與外部 missionCode，點選「開啟新版人工確認」處理。

這是獨立於外部標準 API 的**本機管理操作**，不是上游 /resume 的別名。僅 WCS :8215 提供 POST /api/v1-review/{internalJobId}；介接入口不代理，標記為 central 來源的轉送也會被拒絕。本機頁面尚未接入操作員登入，姓名只是人工聲明與稽核紀錄，不能當作完成正式權限驗證。

每次操作需 UUID requestId、處理人、現場說明、目前 stepIndex／phase／expectedUpdatedAt，以及停止、實際載貨、設備可用／復位及現場道路確認。後端拒絕未勾選的確認與過期畫面；同一編號改內容回 409，同內容重送不重做動作。先寫入磁碟才回 202，任務轉 REVIEWING；此時資源保留，不能用一般上游放行。

| 操作 | 核對與結果 |
|---|---|
| CONTINUE 確認後接續 | 只限未取消的任務。RCS 必須核對原車、原用車保留、站點、新車況、無執行中／中止子任務及無未確認道路。不中途換車、不設定位置。ACTION 取放料須有原 ECS 紀錄且明確確認已完成，另存對帳收據，不重做交接；已取消或沒有紀錄的交接不可假定完成。 |
| 正常上游等待 | 人工核對通過後回 WAITING／UPSTREAM，仍需外部 /resume 放行，不因人工確認而略過等待。 |
| CLOSE 取消並人工結案 | 確認貨物已處理、設備復位與道路安全，選 P1／P2／P3／I1／I2，明確同意設定模擬位置。WCS 阻止新增舊指令、停止原子任務及設備，待原車停止且回報完成，再記 ECS 對帳並交 RCS 核對目標點、資源所有權及定位結果；完成後才 CANCELLED、解除原任務保留。 |

核對超過 60 秒回 ATTENTION_REQUIRED，保留原因、原始異常時間及未解除資源；可用原確認內容重試。接續核對失敗時可改取消結案；結案一旦保存就只能使用原內容重試，避免變更已生效的跨服務證據。進行中的核對重啟後繼續查證，截止時間不歸零；已過期的確認不得開始新的接續或定位動作，只可查證早已完成的復歸收據。

若上游取消與人工接續同時發生，取消優先，該次人工紀錄標為 SUPERSEDED_BY_CANCEL，不發出誤導的接續成功事件；任務繼續停止與取消核對，保留原等待時間與清單項目。

每次確認保存在 missions-v1.json 的 reviews，包含原異常、確認、截止時間、核對證據及結果；ECS 對帳與 RCS 復歸收據分別保存。RCS 復歸完成而 WCS 沒收到回覆時，重啟先查收據，不再停止或設定已被下一張任務使用的車。若磁碟保存失敗，不接受本次人工操作。

人工接續完成會發 MISSION_REVIEW_COMPLETED；若仍等上游另發 MISSION_WAITING，人工結案發 MISSION_CANCELLED。外部查詢只提供 reviewState；處理人與完整核對內容只在本機管理快照／頁面顯示。REVIEWING 是本機狀態擴充，能力查詢與 OpenAPI 已列出。

內部接口的機器可讀規格：docs/openapi-wcs-operator.json。tests/v1_review.py 驗證外部隔離、畫面過期、接續後仍需上游放行、逾時交接不重做、跨重啟對帳、離線與核對逾時、人工結案、遺失回覆後不干擾下一張任務，以及無法保存時不執行。tests/v1_review_cancel.py 驗證取消優先於尚在核對中的人工接續。

後續仍待真車停止／載貨／定位感測、正式操作員登入與權限、硬體設備復歸協定。模擬定位不等於實車行駛，不應把本機人工聲明直接當成真車安全條件。
