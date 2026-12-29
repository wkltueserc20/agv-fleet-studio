// 共用模型主庫 R7.3（單一來源）：3D 模型庫、地圖管理設備選單與即時調度 3D 地圖共用此清單。
// 新增 EQP-xxx 設備模型後，地圖管理下拉選單與 3D 地圖會自動同步顯示。
const Shared3DCatalog = Object.freeze([
  {
    "key": "forklift-old",
    "id": "AGV-001",
    "category": "AGV 車輛",
    "name": "牙叉式 AGV（舊款）",
    "fleet": "EQ-001",
    "uph": "EQ-001"
  },
  {
    "key": "latent",
    "id": "AGV-002",
    "category": "AGV 車輛",
    "name": "潛伏式 AGV",
    "fleet": "EQ-011",
    "uph": "EQ-002"
  },
  {
    "key": "roller",
    "id": "AGV-003",
    "category": "AGV 車輛",
    "name": "滾筒式 AGV",
    "fleet": "EQ-002",
    "uph": "EQ-008"
  },
  {
    "key": "forklift-115ct1125",
    "id": "AGV-004",
    "category": "AGV 車輛",
    "name": "牙叉式 AGV 115CT1125",
    "fleet": "EQ-003",
    "uph": "EQ-009"
  },
  {
    "key": "compact-lifting-hd",
    "id": "AGV-005",
    "category": "AGV 車輛",
    "name": "緊湊型升降 AGV（HD）",
    "fleet": "AGV-005",
    "uph": "AGV-005"
  },
  {
    "key": "enclosure",
    "id": "EQP-001",
    "category": "製程設備",
    "name": "護罩式機台",
    "fleet": "EQ-005",
    "uph": "EQ-011"
  },
  {
    "key": "cabinet-oven",
    "id": "EQP-002",
    "category": "製程設備",
    "name": "櫃式烤箱",
    "fleet": "EQ-012",
    "uph": "EQ-003"
  },
  {
    "key": "port-oven",
    "id": "EQP-003",
    "category": "製程設備",
    "name": "上下層 PORT 烤箱",
    "fleet": "EQ-013",
    "uph": "EQ-004"
  },
  {
    "key": "transfer",
    "id": "EQP-004",
    "category": "搬運與對接",
    "name": "護罩式轉框機",
    "fleet": "EQ-014",
    "uph": "EQ-005"
  },
  {
    "key": "elevator",
    "id": "EQP-005",
    "category": "搬運與對接",
    "name": "電梯對接設備",
    "fleet": "EQ-015",
    "uph": "EQ-007"
  },
  {
    "key": "ct0804-collision",
    "id": "EQP-009",
    "category": "搬運與對接",
    "name": "CT0804 雙層輸送設備（碰撞模型）",
    "fleet": "EQP-009",
    "uph": "EQP-009"
  },
  {
    "key": "charger-fleet",
    "id": "EQP-006",
    "category": "支援設備",
    "name": "充電站（AGV 開發版）",
    "fleet": "EQ-006",
    "uph": "EQ-012"
  },
  {
    "key": "charger-uph",
    "id": "EQP-007",
    "category": "支援設備",
    "name": "充電站（欣興 UPH 版）",
    "fleet": "EQ-017",
    "uph": "EQ-006"
  },
  {
    "key": "electrical",
    "id": "EQP-008",
    "category": "支援設備",
    "name": "機電設備",
    "fleet": "EQ-008",
    "uph": "EQ-013"
  },
  {
    "key": "frame-36",
    "id": "LOAD-001",
    "category": "載具",
    "name": "36 槽深灰鋁框",
    "fleet": "EQ-010",
    "uph": "EQ-010"
  }
].map(Object.freeze));
