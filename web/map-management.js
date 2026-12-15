(() => {
  "use strict";
  const get = id => document.getElementById(id);
  const canvas = get("map-preview-canvas");
  const ctx = canvas.getContext("2d");
  const from = get("route-from");
  const to = get("route-to");
  const badge = get("import-status");
  const result = get("route-result");
  const maxBytes = 5 * 1024 * 1024;
  const suffixes = {routing: ".json", map: ".agvmap", layout: ".agvlayout"};
  let files = {};
  let draft;
  let importedDraft;
  let route = [];
  let revision = 0;
  let zoom = 1;
  let pan = [0, 0];
  let projection;
  let drag;

  function readTags(raw) {
    if (!Array.isArray(raw) || !raw.length || raw.length > 2000) {
      throw Error("點位清單須包含 1 至 2,000 筆。");
    }
    const nodes = new Map();
    const incomingByNode = new Map();
    for (const row of raw) {
      const {TagNo: id, Tag_X: x, Tag_Y: y, Station: station, CanToMoveSet: links} = row;
      if (!Number.isSafeInteger(id) || id <= 0 || ![x, y].every(Number.isFinite) ||
          nodes.has(id) || !Array.isArray(links)) {
        throw Error("點位編號、座標或道路欄位無效，請檢查 Tag " + id + "。");
      }
      // 場域 .json CanToMoveSet lists incoming predecessor tags (CanToMoveTag -> TagNo) and SHIFT[2] (0.1 deg heading).
      const validLinks = links.filter(link => link && link.CanToMoveTag !== 0);
      const sources = [...new Set(validLinks.map(link => link.CanToMoveTag))];
      const firstShift = validLinks.find(link => Array.isArray(link.SHIFT) && Number.isFinite(link.SHIFT[2]));
      const headingDeg = firstShift ? firstShift.SHIFT[2] / 10 : null;
      nodes.set(id, {id, x, y, station, edges: [], headingDeg, edgeHeadings: {}});
      incomingByNode.set(id, validLinks);
    }
    for (const [targetId, links] of incomingByNode) {
      const seen = new Set();
      for (const link of links) {
        const sourceId = link.CanToMoveTag;
        if (!nodes.has(sourceId) || sourceId === targetId) {
          throw Error("Tag " + targetId + " 的道路指向無效點位 " + sourceId + "。");
        }
        if (!seen.has(sourceId)) {
          seen.add(sourceId);
          nodes.get(sourceId).edges.push(targetId);
        }
        if (Array.isArray(link.SHIFT) && Number.isFinite(link.SHIFT[2])) {
          nodes.get(sourceId).edgeHeadings[sourceId + "->" + targetId] = link.SHIFT[2] / 10;
        }
      }
    }
    return nodes;
  }

  function verifyTags(nodes, tags, name) {
    const comparison = readTags(tags);
    if (comparison.size === nodes.size && [...nodes].every(([id, node]) => {
      const other = comparison.get(id);
      return other && node.x === other.x && node.y === other.y && node.station === other.station &&
        node.edges.length === other.edges.length && node.edges.every(edge => other.edges.includes(edge));
    })) return;
    throw Error(name + " 的點位、座標或道路與 .json 不一致。請選擇同一版本的檔案。");
  }

  async function decodePoints(encoded) {
    if (!encoded) return [];
    if (typeof encoded !== "string") throw Error("掃描圖層格式無效。");
    const gzip = Uint8Array.from(atob(encoded), char => char.charCodeAt(0));
    const reader = new Blob([gzip]).stream().pipeThrough(new DecompressionStream("gzip")).getReader();
    const chunks = [];
    let length = 0;
    for (;;) {
      const {done, value} = await reader.read();
      if (done) break;
      length += value.length;
      if (length > maxBytes) {
        await reader.cancel();
        throw Error("掃描圖層解壓後超過 5 MB。");
      }
      chunks.push(value);
    }
    if (length % 8) throw Error("掃描圖層座標資料不完整。");
    const buffer = await new Blob(chunks).arrayBuffer();
    const view = new DataView(buffer);
    const points = [];
    let x = 0;
    let y = 0;
    for (let i = 0; i < length; i += 8) {
      x += view.getInt32(i, true);
      y += view.getInt32(i + 4, true);
      points.push([x, y]);
    }
    return points;
  }

  function buildGraph(nodes) {
    const undirected = new Map([...nodes.keys()].map(id => [id, []]));
    const roads = [];
    let directed = 0;
    let twoWay = 0;
    for (const node of nodes.values()) {
      for (const id of node.edges) {
        directed++;
        const other = nodes.get(id);
        undirected.get(node.id).push(id);
        undirected.get(id).push(node.id);
        const reverse = other.edges.includes(node.id);
        if (reverse && node.id > id) continue;
        roads.push({start: node, end: other, reverse});
        if (reverse) twoWay++;
      }
    }
    const groups = [];
    const seen = new Set();
    for (const id of nodes.keys()) {
      if (seen.has(id)) continue;
      const group = [id];
      seen.add(id);
      for (const member of group) {
        for (const neighbor of undirected.get(member)) {
          if (!seen.has(neighbor)) {
            group.push(neighbor);
            seen.add(neighbor);
          }
        }
      }
      groups.push(group.sort((a, b) => a - b));
    }
    groups.sort((a, b) => b.length - a.length);
    return {roads, directed, twoWay, groups, isolated: new Set(groups.slice(1).flat())};
  }

  async function prepare(next) {
    const {routing, map, layout} = next;
    if (map.version !== 1 || layout.version !== 1) throw Error("目前支援版本 1 的圖層檔案。");
    const nodes = readTags(routing);
    verifyTags(nodes, map.tags, ".agvmap");
    verifyTags(nodes, layout.background?.tags, ".agvlayout");
    if (!Array.isArray(layout.equipment) || !Array.isArray(layout.texts) || !map.vmap) {
      throw Error("設備、文字或掃描圖層缺少必要欄位。");
    }
    const equipment = layout.equipment;
    if (equipment.some(item => ![item.x, item.y, item.w, item.h].every(Number.isFinite) || item.w <= 0 || item.h <= 0) ||
        layout.texts.some(item => ![item.x, item.y].every(Number.isFinite))) {
      throw Error("設備或文字圖層的座標無效。");
    }
    const [scan, reflectors] = await Promise.all([
      decodePoints(map.vmap.scan), decodePoints(map.vmap.reflectors)
    ]);
    const extent = map.vmap.extent;
    const view = [extent?.min_x, extent?.min_y, extent?.max_x, extent?.max_y];
    const bounds = [...nodes.values()].map(({x, y}) => [x, y]);
    for (const item of equipment) bounds.push([item.x, item.y], [item.x + item.w, item.y + item.h]);
    if (view.every(Number.isFinite) && view[0] < view[2] && view[1] < view[3]) {
      bounds.push([view[0], view[1]], [view[2], view[3]]);
    } else {
      bounds.push(...scan.slice(0, 25000));
    }
    const xs = bounds.map(point => point[0]);
    const ys = bounds.map(point => point[1]);
    return {
      nodes, equipment, texts: layout.texts, scan, reflectors, ...buildGraph(nodes),
      bounds: [Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)]
    };
  }

  function status(message, error = false) {
    badge.textContent = message;
    badge.dataset.error = error;
  }

  function displayDraft(ready, isRoutingOnly = false) {
    draft = ready;
    syncMapping();
    renderMappingList();
    versionControls();
    route = [];
    result.replaceChildren();
    result.dataset.error = false;
    const sorted = [...ready.nodes.keys()].sort((a, b) => a - b);
    for (const [select, placeholder] of [[from, "選擇起點"], [to, "選擇終點"]]) {
      select.replaceChildren(new Option(placeholder, ""), ...sorted.map(id => new Option("Tag " + id, id)));
      select.disabled = false;
    }
    get("route-submit").disabled = false;
    get("map-counts").textContent = ready.nodes.size + " 個點位 · " + ready.directed + " 個通行方向 · " + (isRoutingOnly ? "儲存的路網" : ready.equipment.length + " 個設備");
    const checks = [
      isRoutingOnly ? "顯示此版本儲存的點位與道路。可匯入相符的原始檔查看設備與掃描圖層。" : "三檔的點位、座標與道路一致。",
      ready.twoWay + " 段雙向道路、" + (ready.directed - 2 * ready.twoWay) + " 段單行道路。",
      ready.groups.length + " 組分離路網，點位數 " + ready.groups.map(group => group.length).join("／") + "。",
      ...ready.groups.slice(1).map(group => "獨立路網點位 " + group.join("、") + "。"),
      ...(!isRoutingOnly ? ["背景含 " + ready.scan.length.toLocaleString() + " 個預覽掃描點與 " + ready.reflectors.length + " 個反光板。"] : [])
    ];
    get("validation-list").replaceChildren(...checks.map(message => {
      const li = document.createElement("li");
      li.textContent = message;
      return li;
    }));
    reset();
  }

  async function accept(next, ticket, name) {
    try {
      const ready = await prepare(next);
      if (ticket !== revision) return;
      importedDraft = ready;
      displayDraft(ready);
      status(name + "已載入。");
    } catch (error) {
      if (ticket === revision) status(error.message + (draft ? " 目前仍顯示上次成功匯入的草稿。" : ""), true);
    }
  }

  get("map-files").addEventListener("change", async event => {
    const ticket = ++revision;
    const selected = [...event.target.files];
    event.target.value = "";
    try {
      const next = {...files};
      const seen = new Set();
      for (const file of selected) {
        const key = Object.keys(suffixes).find(key => file.name.toLowerCase().endsWith(suffixes[key]));
        if (!key || seen.has(key) || file.size > maxBytes) {
          throw Error("每種副檔名請選擇一份，單檔上限 5 MB。");
        }
        seen.add(key);
        try {
          next[key] = JSON.parse(await file.text());
        } catch {
          throw Error(file.name + " 不是有效的 JSON 格式。");
        }
      }
      if (ticket !== revision) return;
      files = next;
      const missing = Object.keys(suffixes).filter(key => !Object.hasOwn(next, key)).map(key => suffixes[key]);
      if (missing.length) status("已讀取 " + Object.keys(next).length + " 份，請再選擇 " + missing.join("、") + "。");
      else await accept(next, ticket, "手動匯入的地圖");
    } catch (error) {
      if (ticket === revision) status(error.message, true);
    }
  });

  async function loadExample(auto = false) {
    const ticket = ++revision;
    if (!auto) status("正在載入範例圖資…");
    try {
      const response = await fetch("/api/maps/sample-preview");
      const next = await response.json();
      if (!response.ok) throw Error(next.error ?? "無法載入範例圖資。");
      if (ticket === revision) {
        files = {};
        await accept(next, ticket, next.sample_name || "本機範例圖資");
      }
    } catch (error) {
      if (ticket === revision) {
        if (!draft) get("map-import").open = true;
        status(error.message, !auto || Boolean(draft));
      }
    }
  }
  get("load-sample")?.addEventListener("click", () => loadExample());

  function calculate(start, end) {
    const distances = new Map([[start, 0]]);
    const previous = new Map();
    const remaining = new Set(draft.nodes.keys());
    while (remaining.size) {
      let nearest;
      let distance = Infinity;
      for (const id of remaining) {
        if (distances.get(id) < distance) {
          nearest = id;
          distance = distances.get(id);
        }
      }
      if (nearest === undefined) break;
      if (nearest === end) {
        const path = [end];
        while (path.at(-1) !== start) path.push(previous.get(path.at(-1)));
        return {path: path.reverse(), distance};
      }
      remaining.delete(nearest);
      const node = draft.nodes.get(nearest);
      for (const id of node.edges) {
        if (!remaining.has(id)) continue;
        const next = draft.nodes.get(id);
        const total = distance + Math.hypot(next.x - node.x, next.y - node.y);
        if (total < (distances.get(id) ?? Infinity)) {
          distances.set(id, total);
          previous.set(id, nearest);
        }
      }
    }
  }

  function tryRoute() {
    route = [];
    result.replaceChildren();
    result.dataset.error = false;
    if (draft && from.value && to.value) {
      const trial = calculate(Number(from.value), Number(to.value));
      if (!trial) {
        result.textContent = "依現有道路方向無法從 Tag " + from.value + " 抵達 Tag " + to.value + "。";
        result.dataset.error = true;
      } else {
        route = trial.path;
        result.textContent = (trial.distance / 1000).toFixed(2) + " m · " + (route.length - 1) + " 段道路";
        const steps = document.createElement("ol");
        steps.setAttribute("aria-label", "經過點位");
        for (const id of route) {
          const step = document.createElement("li");
          step.textContent = id;
          steps.append(step);
        }
        result.append(steps);
      }
    }
    draw();
  }
  get("route-form").addEventListener("submit", event => {
    event.preventDefault();
    tryRoute();
  });
  for (const select of [from, to]) select.addEventListener("change", tryRoute);

  function draw() {
    const width = canvas.clientWidth;
    const height = canvas.clientHeight;
    const ratio = window.devicePixelRatio || 1;
    if (!ctx || !width || !height) return;
    if (canvas.width !== Math.round(width * ratio)) canvas.width = Math.round(width * ratio);
    if (canvas.height !== Math.round(height * ratio)) canvas.height = Math.round(height * ratio);
    ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
    ctx.clearRect(0, 0, width, height);
    if (!draft) return;
    const [minX, minY, maxX, maxY] = draft.bounds;
    const scale = Math.min((width - 36) / Math.max(1, maxX - minX), (height - 36) / Math.max(1, maxY - minY)) * zoom;
    projection = (x, y) => [
      width / 2 + pan[0] + (x - (minX + maxX) / 2) * scale,
      height / 2 + pan[1] - (y - (minY + maxY) / 2) * scale
    ];
    const position = node => projection(node.x, node.y);
    if (get("layer-scan").checked) {
      for (const [points, color, size] of [[draft.scan, "#718397", 1], [draft.reflectors, "#316575", 3]]) {
        ctx.fillStyle = color;
        for (const [x, y] of points) {
          const [px, py] = projection(x, y);
          if (px >= 0 && py >= 0 && px < width && py < height) ctx.fillRect(px, py, size, size);
        }
      }
    }
    if (get("layer-equipment").checked) {
      ctx.font = "600 11px system-ui";
      for (const item of draft.equipment) {
        const [x, y] = projection(item.x, item.y + item.h);
        ctx.fillStyle = "#d7e5dc";
        ctx.strokeStyle = "#789589";
        ctx.lineWidth = 1;
        ctx.fillRect(x, y, item.w * scale, item.h * scale);
        ctx.strokeRect(x, y, item.w * scale, item.h * scale);
        ctx.fillStyle = "#263f38";
        const label = String(item.name || item.code || "");
        if (item.w * scale >= 22) ctx.fillText(label, x + 3, y + 12, item.w * scale - 6);
      }
      ctx.fillStyle = "#374151";
      for (const item of draft.texts) ctx.fillText(String(item.text ?? ""), ...position(item));
    }
    if (get("layer-roads").checked) {
      for (const {start, end, reverse} of draft.roads) {
        const [x1, y1] = position(start);
        const [x2, y2] = position(end);
        ctx.strokeStyle = "#53677c";
        ctx.lineWidth = 1.5;
        ctx.beginPath();
        ctx.moveTo(x1, y1);
        ctx.lineTo(x2, y2);
        ctx.stroke();
        if (!reverse && Math.hypot(x2 - x1, y2 - y1) > 10) {
          const x = x1 + (x2 - x1) * .55;
          const y = y1 + (y2 - y1) * .55;
          const angle = Math.atan2(y2 - y1, x2 - x1);
          ctx.fillStyle = "#34465a";
          ctx.beginPath();
          ctx.moveTo(x + 4 * Math.cos(angle), y + 4 * Math.sin(angle));
          ctx.lineTo(x - 5 * Math.cos(angle - .58), y - 5 * Math.sin(angle - .58));
          ctx.lineTo(x - 5 * Math.cos(angle + .58), y - 5 * Math.sin(angle + .58));
          ctx.fill();
        }
      }
    }
    if (route.length) {
      ctx.strokeStyle = "#245bc4";
      ctx.lineJoin = "round";
      ctx.lineWidth = 4;
      ctx.beginPath();
      ctx.moveTo(...position(draft.nodes.get(route[0])));
      for (const id of route.slice(1)) ctx.lineTo(...position(draft.nodes.get(id)));
      ctx.stroke();
    }
    ctx.font = "600 11px system-ui";
    const labels = [];
    const mappingTag = mappingMatches && get("station-mapping").open ? Number(get("mapping-tag").value) : 0;
    for (const node of draft.nodes.values()) {
      const [x, y] = position(node);
      const selected = String(node.id) === from.value || String(node.id) === to.value;
      ctx.fillStyle = selected ? "#245bc4" : draft.isolated.has(node.id) ? "#a54c16" : "#263848";
      ctx.strokeStyle = "#ffffff";
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      ctx.arc(x, y, selected ? 6 : 4, 0, 2 * Math.PI);
      ctx.fill();
      ctx.stroke();
      if (mappingTag === node.id || (mappingMatches && Object.hasOwn(mappingVersion.stations.by_tag, node.id))) {
        ctx.strokeStyle = "#7b3fa0";
        ctx.lineWidth = mappingTag === node.id ? 3 : 1.5;
        ctx.beginPath();
        ctx.arc(x, y, mappingTag === node.id ? 9 : 7, 0, 2 * Math.PI);
        ctx.stroke();
      }
      if (get("layer-tags").checked || selected || mappingTag === node.id) labels.push({id: String(node.id), x, y, selected});
    }
    // Live AGV heading arrow + equipment side preview for the selected Tag in Station Mapping.
    if (mappingTag && draft.nodes.has(mappingTag)) {
      const node = draft.nodes.get(mappingTag);
      const [nx, ny] = position(node);
      const savedHeading = mappingVersion?.graph?.headings?.[String(mappingTag)];
      const hDeg = Number.isFinite(node.headingDeg) ? node.headingDeg : Number.isFinite(savedHeading) ? savedHeading : null;
      let ux = 0, uy = 1;
      if (Number.isFinite(hDeg)) {
        const rad = hDeg * Math.PI / 180;
        ux = Math.cos(rad); uy = Math.sin(rad);
      }
      // Draw AGV heading arrow (mm -> canvas: +Y is up, canvas Y is down)
      const [hx, hy] = projection(node.x + ux * 1100, node.y + uy * 1100);
      const ang = Math.atan2(hy - ny, hx - nx);
      ctx.save();
      ctx.strokeStyle = "#197a54";
      ctx.fillStyle = "#197a54";
      ctx.lineWidth = 2.5;
      ctx.beginPath();
      ctx.moveTo(nx, ny);
      ctx.lineTo(hx, hy);
      ctx.stroke();
      ctx.beginPath();
      ctx.moveTo(hx, hy);
      ctx.lineTo(hx - 10 * Math.cos(ang - 0.45), hy - 10 * Math.sin(ang - 0.45));
      ctx.lineTo(hx - 10 * Math.cos(ang + 0.45), hy - 10 * Math.sin(ang + 0.45));
      ctx.closePath();
      ctx.fill();
      ctx.font = "700 10px system-ui";
      ctx.fillText("車頭" + (Number.isFinite(hDeg) ? " " + Math.round(hDeg) + "°" : ""), hx + 5, hy - 4);
      // Draw equipment placement preview box only for equipment purposes (transfer / charging).
      if (purposeSelect.value === "transfer" || purposeSelect.value === "charging") {
        const side = sideSelect.value || (purposeSelect.value === "charging" ? "right" : "front");
        const isCharger = modelSelect.value === "EQP-006" || modelSelect.value === "EQP-007" || (!modelSelect.value && purposeSelect.value === "charging");
        let px = node.x, py = node.y, w = isCharger ? 600 : 1400, h = isCharger ? 600 : 1600;
        if (side === "front") { px += ux * (isCharger ? 1100 : 1550); py += uy * (isCharger ? 1100 : 1550); }
        else if (side === "rear") { px -= ux * (isCharger ? 1100 : 1550); py -= uy * (isCharger ? 1100 : 1550); }
        else if (side === "right") { px += uy * (isCharger ? 950 : 1400); py -= ux * (isCharger ? 950 : 1400); }
        else if (side === "left") { px -= uy * (isCharger ? 950 : 1400); py += ux * (isCharger ? 950 : 1400); }
        const [bx1, by1] = projection(px - w / 2, py + h / 2);
        const [bx2, by2] = projection(px + w / 2, py - h / 2);
        ctx.fillStyle = "rgba(123, 63, 160, 0.16)";
        ctx.strokeStyle = "#7b3fa0";
        ctx.lineWidth = 2;
        ctx.setLineDash([5, 3]);
        ctx.fillRect(bx1, by1, bx2 - bx1, by2 - by1);
        ctx.strokeRect(bx1, by1, bx2 - bx1, by2 - by1);
        ctx.setLineDash([]);
        ctx.fillStyle = "#5a2b78";
        ctx.font = "700 10px system-ui";
        const sideText = ({front:"車頭設備", rear:"車尾設備", left:"左側設備", right:"右側設備", center:"正上方設備"})[side] || "設備預覽";
        ctx.fillText((modelSelect.value || sideText), bx1 + 4, by1 + 12);
      }
      ctx.restore();
    }
    const occupied = [];
    labels.sort((a, b) => Number(b.selected) - Number(a.selected));
    for (const {id, x, y, selected} of labels) {
      const labelWidth = ctx.measureText(id).width + 3;
      const offsets = [[6, -6], [6, 16], [-labelWidth - 6, -6], [-labelWidth - 6, 16]];
      for (const [dx, dy] of offsets) {
        const left = x + dx;
        const bottom = y + dy;
        const right = left + labelWidth;
        const top = bottom - 13;
        if (left < 1 || top < 1 || right > width || bottom > height ||
            occupied.some(box => left < box.right && right > box.left && top < box.bottom && bottom > box.top)) continue;
        occupied.push({left, right, top, bottom});
        ctx.fillStyle = selected ? "#245bc4" : draft.isolated.has(Number(id)) ? "#a54c16" : "#263848";
        ctx.strokeStyle = "#ffffff";
        ctx.lineWidth = 3;
        ctx.strokeText(id, left, bottom);
        ctx.fillText(id, left, bottom);
        break;
      }
    }
    renderStartingVehicles(width, height);

  }

  function reset() {
    zoom = 1;
    pan = [0, 0];
    draw();
  }
  for (const [id, factor] of [["zoom-in", 1.35], ["zoom-out", 1 / 1.35]]) {
    get(id).addEventListener("click", () => {
      zoom = Math.max(.45, Math.min(12, zoom * factor));
      draw();
    });
  }
  get("zoom-reset").addEventListener("click", reset);
  get("zoom-reset").addEventListener("keydown", event => {
    const offsets = {ArrowLeft: [24, 0], ArrowRight: [-24, 0], ArrowUp: [0, 24], ArrowDown: [0, -24]};
    const offset = offsets[event.key];
    if (!offset) return;
    event.preventDefault();
    pan = [pan[0] + offset[0], pan[1] + offset[1]];
    draw();
  });
  document.querySelector(".map-layers").addEventListener("change", draw);
  canvas.addEventListener("pointerdown", event => {
    if (!draft || drag || event.button !== 0) return;
    canvas.setPointerCapture(event.pointerId);
    drag = {id: event.pointerId, x: event.clientX, y: event.clientY, pan: [...pan], moved: false};
  });
  canvas.addEventListener("pointermove", event => {
    if (!drag || drag.id !== event.pointerId) return;
    const dx = event.clientX - drag.x;
    const dy = event.clientY - drag.y;
    if (!drag.moved && Math.hypot(dx, dy) < 5) return;
    drag.moved = true;
    pan = [drag.pan[0] + dx, drag.pan[1] + dy];
    draw();
  });
  canvas.addEventListener("pointerup", event => {
    if (!drag || drag.id !== event.pointerId) return;
    const {moved} = drag;
    drag = undefined;
    if (moved || !projection || !draft) return;
    const rect = canvas.getBoundingClientRect();
    let nearest;
    let distance = 15;
    for (const node of draft.nodes.values()) {
      const [x, y] = projection(node.x, node.y);
      const delta = Math.hypot(x - (event.clientX - rect.left - canvas.clientLeft), y - (event.clientY - rect.top - canvas.clientTop));
      if (delta < distance) {
        nearest = node.id;
        distance = delta;
      }
    }
    if (nearest === undefined) return;
    if (mappingPick && mappingMatches) {
      setMappingTag(String(nearest));
      return;
    }
    if (!from.value || to.value) {
      from.value = nearest;
      to.value = "";
    } else {
      to.value = nearest;
    }
    tryRoute();
  });
  canvas.addEventListener("lostpointercapture", () => { drag = undefined; });
  const versionSource = get("version-source");
  const versionChoice = get("version-choice");
  const versionClose = get("version-close");
  let versions;
  let comparison;
  let readingVersions = 0;
  let changingVersion = false;

  async function versionApi(path, data) {
    const options = data === undefined ? {} : {
      method: "POST",
      headers: {"Content-Type": "application/json"},
      body: JSON.stringify(data)
    };
    const response = await fetch(path, options);
    const body = await response.json();
    if (!response.ok) {
      const error = Error(body.error || "地圖版本操作失敗。");
      error.status = response.status;
      throw error;
    }
    return body;
  }

  function versionMessage(message, error = false) {
    const node = get("version-message");
    node.textContent = message;
    node.dataset.error = error;
  }

  function versionControls() {
    const dispatch = versionSource.value === "dispatch";
    get("version-closure").hidden = !dispatch;
    get("version-save").disabled = changingVersion || (dispatch ? !versions : !draft);
    get("version-activate").disabled = changingVersion || !comparison || comparison.active === comparison.id
      || Boolean(comparison.eligibility || comparison.operation_blocker);
    get("version-rename").disabled = changingVersion || !comparison || comparison.id === 0;
    get("version-delete").disabled = changingVersion || !comparison || comparison.id === 0
      || comparison.active === comparison.id;
  }

  function showComparison() {
    const diffTarget = get("version-diff");
    diffTarget.replaceChildren();
    const eligibility = get("version-eligibility");
    const blocker = get("version-blocker");
    if (!comparison) {
      eligibility.textContent = "";
      blocker.textContent = "";
      versionControls();
      return;
    }
    const {diff, graph} = comparison;
    const summary = document.createElement("p");
    summary.textContent = Object.keys(graph.nodes).length + " 個點位 · " + graph.directions.length + " 個通行方向";
    diffTarget.append(summary);
    const fields = [
      ["新增點位", diff.added_nodes],
      ["移除點位", diff.removed_nodes],
      ["座標變更", diff.moved_nodes.map(point => point.id + "（" + point.before.join("／") + " → " + point.after.join("／") + "）")],
      ["新增方向", diff.added_directions.map(direction => direction.join(" → "))],
      ["移除方向", diff.removed_directions.map(direction => direction.join(" → "))]
    ];
    const counts = document.createElement("p");
    counts.textContent = fields.map(([label, entries]) => label + " " + entries.length).join(" · ");
    diffTarget.append(counts);
    for (const [label, entries] of fields) {
      if (!entries.length) continue;
      const details = document.createElement("details");
      const title = document.createElement("summary");
      title.textContent = label + "（" + entries.length + "）";
      const list = document.createElement("ul");
      for (const entry of entries) {
        const item = document.createElement("li");
        item.textContent = entry;
        list.append(item);
      }
      details.append(title, list);
      diffTarget.append(details);
    }
    eligibility.textContent = comparison.id === comparison.active ? "目前派車使用此版本。"
      : comparison.eligibility || "此版本相容於現有模擬車。";
    blocker.textContent = comparison.id !== comparison.active && !comparison.eligibility
      ? comparison.operation_blocker || "已符合切換條件。啟用後，可回 RCS 恢復派車。"
      : "";
    versionControls();
  }

  async function refreshVersions(preferred) {
    const ticket = ++readingVersions;
    const previous = versionChoice.value;
    comparison = undefined;
    showComparison();
    try {
      const list = await versionApi("/api/maps/versions");
      const selected = preferred ?? (previous === "" ? list.active : Number(previous));
      const id = list.versions.some(item => item.id === selected) ? selected : list.active;
      const active = await versionApi("/api/maps/version?id=" + list.active);
      const detail = id === list.active ? active : await versionApi("/api/maps/version?id=" + id);
      if (ticket !== readingVersions) return;
      if (detail.active !== list.active || active.active !== list.active) {
        throw Error("派車版本剛剛變更，請重新整理。");
      }
      versions = list;
      syncVersionDispatch();
      updateMappingChoices(list.versions, preferred);
      comparison = detail;
      get("active-map").textContent = "派車中 · " + active.name + "（版本 " + list.active + "）";
      versionChoice.replaceChildren(...list.versions.map(item =>
        new Option("版本 " + item.id + " · " + item.name + (item.id === list.active ? "（使用中）" : ""), item.id)
      ));
      versionChoice.value = String(id);
      versionChoice.disabled = false;
      const oldDirection = versionClose.value;
      versionClose.replaceChildren(new Option("保留全部通行方向", ""), ...active.graph.directions.map(edge =>
        new Option(edge.join(" → "), JSON.stringify(edge))
      ));
      if ([...versionClose.options].some(option => option.value === oldDirection)) versionClose.value = oldDirection;
      showComparison();
    } catch (error) {
      if (ticket === readingVersions) versionMessage(error.message, true);
    }
  }

  versionSource.addEventListener("change", versionControls);
  versionChoice.addEventListener("change", () => { versionMessage(""); refreshVersions(); });
  get("version-refresh").addEventListener("click", () => { versionMessage(""); refreshVersions(); });
  get("map-versions").addEventListener("toggle", event => {
    if (event.target.open) refreshVersions();
  });
  get("version-form").addEventListener("submit", async event => {
    event.preventDefault();
    if (changingVersion) return;
    const name = get("version-name").value;
    const dispatch = versionSource.value === "dispatch";
    if (dispatch ? !versions : !draft) return;
    const payload = dispatch
      ? {name, source:"dispatch", base:versions.active, close:versionClose.value ? JSON.parse(versionClose.value) : null}
      : {name, source:"ebd", graph:{
          nodes:Object.fromEntries([...draft.nodes.values()].map(node => [node.id, [node.x, node.y]])),
          directions:[...draft.nodes.values()].flatMap(node => node.edges.map(target => [String(node.id), String(target)])),
          headings:Object.fromEntries([...draft.nodes.values()].filter(n => Number.isFinite(n.headingDeg)).map(n => [String(n.id), n.headingDeg])),
          edge_headings:Object.assign({}, ...[...draft.nodes.values()].map(n => n.edgeHeadings || {}))
        }, equipment:(draft.equipment || []).slice(0, 200).map(item => ({
          code:String(item.code || ""), name:String(item.name || ""),
          x:item.x, y:item.y, w:item.w, h:item.h
        }))};
    if (new TextEncoder().encode(JSON.stringify(payload)).length > 1048576) {
      versionMessage("路網超過 1 MiB 版本儲存上限。仍可使用圖層預覽與試算。", true);
      return;
    }
    changingVersion = true;
    versionControls();
    try {
      const saved = await versionApi("/api/maps/versions", payload);
      await refreshVersions(saved.id);
      versionMessage(saved.duplicate ? "已選取相同的版本 " + saved.id + "。" : "已儲存版本 " + saved.id + "。");
    } catch (error) {
      await refreshVersions();
      versionMessage(error.message, true);
    } finally {
      changingVersion = false;
      versionControls();
    }
  });
  get("version-activate").addEventListener("click", async () => {
    if (changingVersion || !comparison || comparison.eligibility || comparison.operation_blocker) return;
    const {id, active, name} = comparison;
    if (!confirm("將派車地圖切換為版本 " + id + "「" + name + "」？")) return;
    changingVersion = true;
    versionControls();
    try {
      await versionApi("/api/maps/activate", {version:id, expected_active:active});
      await refreshVersions(id);
      versionMessage("已啟用版本 " + id + "。請到即時調度確認地圖，再恢復派車。");
    } catch (error) {
      await refreshVersions();
      versionMessage(error.message, true);
    } finally {
      changingVersion = false;
      versionControls();
    }
  });
  get("version-rename").addEventListener("click", async () => {
    if (changingVersion || !comparison || comparison.id === 0) return;
    const {id, name} = comparison;
    const nextName = prompt("輸入版本 " + id + " 的新名稱（1 至 60 字元）：", name);
    if (nextName === null) return;
    const trimmed = nextName.trim();
    if (!trimmed || trimmed === name) return;
    changingVersion = true;
    versionControls();
    try {
      await versionApi("/api/maps/versions/rename", {id, name: trimmed});
      await refreshVersions(id);
      versionMessage("已將版本 " + id + " 更名為「" + trimmed + "」。");
    } catch (error) {
      await refreshVersions(id);
      versionMessage(error.message, true);
    } finally {
      changingVersion = false;
      versionControls();
    }
  });
  get("version-delete").addEventListener("click", async () => {
    if (changingVersion || !comparison || comparison.id === 0 || comparison.active === comparison.id) return;
    const {id, name} = comparison;
    if (!confirm("確定刪除地圖版本 " + id + "「" + name + "」？此操作無法復原。")) return;
    changingVersion = true;
    versionControls();
    try {
      await versionApi("/api/maps/versions/delete", {id});
      await refreshVersions();
      versionMessage("已刪除版本 " + id + "。");
    } catch (error) {
      await refreshVersions();
      versionMessage(error.message, true);
    } finally {
      changingVersion = false;
      versionControls();
    }
  });
  const stationPanel = get("station-mapping");
  const versionSelect = get("mapping-version");
  const tagSelect = get("mapping-tag");
  const purposeSelect = get("mapping-purpose");
  const codeInput = get("mapping-code");
  const nameInput = get("mapping-label");
  const modelSelect = get("mapping-model");
  const sideSelect = get("mapping-side");
  function populateEquipmentModels() {
    const items = (typeof Shared3DCatalog !== "undefined" ? Shared3DCatalog : [])
      .filter(row => row.id && row.id.startsWith("EQP-"))
      .slice()
      .sort((a, b) => a.id.localeCompare(b.id, undefined, {numeric: true}));
    modelSelect.replaceChildren(new Option("自動判斷", ""));
    for (const row of items) {
      modelSelect.add(new Option(row.id + " · " + row.name, row.id));
    }
  }
  populateEquipmentModels();
  const simSpawnSelects = [
    ["CT-SIM-01", get("sim-spawn-01"), get("sim-model-01"), "AGV-001"],
    ["CT-SIM-02", get("sim-spawn-02"), get("sim-model-02"), "AGV-003"],
    ["CT-SIM-03", get("sim-spawn-03"), get("sim-model-03"), "AGV-001"],
  ];
  const mappingFilterInput = get("mapping-filter");
  function populateAgvModels() {
    const items = (typeof Shared3DCatalog !== "undefined" ? Shared3DCatalog : [])
      .filter(row => row.id && row.id.startsWith("AGV-"))
      .slice()
      .sort((a, b) => a.id.localeCompare(b.id, undefined, {numeric: true}));
    for (const [, , modelSel, defId] of simSpawnSelects) {
      if (!modelSel) continue;
      modelSel.replaceChildren(new Option("預設（" + defId + "）", ""));
      for (const row of items) {
        modelSel.add(new Option(row.id + " · " + row.name, row.id));
      }
    }
  }
  populateAgvModels();
  const pickButton = get("mapping-pick");
  let mappingVersion;
  let mappingTicket = 0;
  let mappingPick = false;
  let mappingMatches = false;
  let savingMapping = false;
  let savingSpawns = false;

  const versionDispatchToggle = get("version-dispatch-toggle");
  let changingDispatch = false;
  function syncVersionDispatch() {
    versionDispatchToggle.disabled = !versions || changingDispatch;
    versionDispatchToggle.textContent = !versions ? "讀取派車狀態" : versions.auto_dispatch ? "暫停新任務派發" : "恢復派車";
  }
  versionDispatchToggle.addEventListener("click", async () => {
    if (!versions || changingDispatch) return;
    changingDispatch = true;
    syncVersionDispatch();
    try {
      const output = await versionApi("/api/dispatch", {enabled:!versions.auto_dispatch});
      await refreshVersions();
      versionMessage(output.auto_dispatch ? "已恢復派車。" : "已暫停新任務派發。");
    } catch (error) {
      versionMessage(error.message,true);
    } finally {
      changingDispatch = false;
      syncVersionDispatch();
    }
  });

  const initialMappingVersion = Number(new URLSearchParams(location.search).get("version"));

  function renderStartingVehicles(width, height) {
    const markers = get("map-vehicle-markers");
    const summary = get("map-starting-vehicles");
    const spawns = mappingMatches ? Object.entries(mappingVersion.sim_spawns ?? {}) : [];
    const descriptions = [];
    const elements = [];
    for (const [vehicleId, tag] of spawns) {
      const point = draft.nodes.get(Number(tag));
      if (!point) continue;
      const entry = mappingVersion.stations.by_tag[tag];
      const name = vehicleId.replace(/^CT-SIM-/, "AGV");
      descriptions.push(name + " · " + (entry?.code ? entry.code + "／" : "") + "Tag " + tag);
      const [x,y] = projection(point.x, point.y);
      if (x < 0 || x > width || y < 0 || y > height) continue;
      const marker = document.createElement("div");
      marker.className = "map-start-marker" + (y < 38 ? " is-top" : "");
      marker.style.left = (x + canvas.clientLeft) + "px";
      marker.style.top = (y + canvas.clientTop) + "px";
      const label = document.createElement("span");
      label.textContent = name;
      label.style.marginLeft = (Math.max(27, Math.min(width - 27, x)) - x) + "px";
      marker.append(label);
      elements.push(marker);
    }
    markers.replaceChildren(...elements);
    summary.hidden = !descriptions.length;
    summary.textContent = descriptions.length ? "模擬起始位置 · " + descriptions.join("；") : "";
  }

  function matchingRouting(candidate, graph) {
    if (!candidate || candidate.nodes.size !== Object.keys(graph.nodes).length ||
        candidate.directed !== graph.directions.length) return false;
    return Object.entries(graph.nodes).every(([id, [x,y]]) => {
      const point = candidate.nodes.get(Number(id));
      return point?.x === x && point.y === y;
    }) && graph.directions.every(([from, to]) =>
      candidate.nodes.get(Number(from))?.edges.includes(Number(to))
    );
  }

  function mappingMessage(message, error = false) {
    const node = get("mapping-message");
    node.textContent = message;
    node.dataset.error = error;
  }

  function syncMapping() {
    mappingMatches = Boolean(mappingVersion && matchingRouting(draft, mappingVersion.graph));
    if (!mappingMatches || !stationPanel.open) mappingPick = false;
    pickButton.setAttribute("aria-pressed", String(mappingPick));
    pickButton.disabled = !mappingMatches || savingMapping;
    get("mapping-mode").hidden = !mappingPick;
    get("mapping-show").hidden = !mappingVersion || mappingMatches;
    get("mapping-show").disabled = savingMapping;
    get("mapping-controls").disabled = !mappingMatches || savingMapping;
    get("sim-spawn-controls").disabled = !mappingVersion || savingSpawns;
    versionSelect.disabled = versionSelect.options.length <= 1 || savingMapping || savingSpawns;
    if (mappingVersion) {
      get("mapping-context").textContent = mappingMatches
        ? "可從選單選 Tag，或按「圖上選 Tag」直接點選。紫色圈標示已設定的點位。"
        : "目前預覽與選取版本不同。請顯示該版路網，或匯入相符的原始檔。";
    } else {
      get("mapping-context").textContent = versionSelect.options.length > 1
        ? "選擇已儲存的 場域地圖版本。"
        : "先在「地圖版本」儲存 場域路網。";
    }
  }

  function updateMappingChoices(items, preferred) {
    const ebd = items.filter(item => item.ebd);
    const current = versionSelect.value;
    const id = ebd.some(item => item.id === preferred) ? String(preferred) :
      ebd.some(item => String(item.id) === current) ? current :
      ebd.some(item => item.id === initialMappingVersion) ? String(initialMappingVersion) : String(ebd[0]?.id ?? "");
    versionSelect.replaceChildren(new Option("選擇已儲存的版本", ""), ...ebd.map(item =>
      new Option("版本 " + item.id + " · " + item.name, item.id)));
    versionSelect.value = id;
    syncMapping();
    if (id && String(mappingVersion?.id) !== id) loadStations(id);
  }

  const purposeHelpText = {
    waypoint: "路徑點僅供車輛行駛經過，不需填代號，也不會顯示設備。",
    transfer: "取放料站可執行搬運取料／放料，並可指定機台 3D 模型與相對方位。",
    charging: "充電站供低電量車輛自動前往充電，並可指定充電樁模型與方位。",
    standby: "待命點位於產線附近準備接單（自動讓位第 2 優先），僅顯示地面停靠點、無設備。",
    yield: "避讓點供主車道有車通過時讓空閒車暫時避讓（自動讓位第 1 優先），僅顯示地面停靠點、無設備。",
    idle: "空閒停車點供長時無任務車輛停放（自動讓位第 3 優先），僅顯示地面停靠點、無設備。",
  };

  function selectPurpose() {
    const purpose = purposeSelect.value;
    const isWaypoint = purpose === "waypoint";
    const hasEquipment = purpose === "transfer" || purpose === "charging";
    codeInput.required = !isWaypoint;
    codeInput.placeholder = isWaypoint ? "路徑可免填代號" : "例如 A 或 CHG1";
    const help = get("mapping-purpose-help");
    if (help) help.textContent = purposeHelpText[purpose] || "";
    const eqFields = get("mapping-equipment-fields");
    if (eqFields) eqFields.hidden = !hasEquipment;
    if (!hasEquipment) {
      modelSelect.value = "";
      sideSelect.value = "";
    }
  }

  function renderMappingList() {
    const list = get("mapping-list");
    const allEntries = Object.entries(mappingVersion?.stations.by_tag ?? {}).sort(([a], [b]) => Number(a) - Number(b));
    const query = (mappingFilterInput?.value || "").trim().toLowerCase();
    const labels = Object.fromEntries([...purposeSelect.options].map(item => [item.value, item.textContent]));
    const sideNames = {front:"車頭", rear:"車尾", left:"左側", right:"右側", center:"正上方"};
    const entries = query ? allEntries.filter(([tag, entry]) => {
      const hay = [tag, entry.code, entry.label, entry.model_id, labels[entry.purpose], sideNames[entry.equipment_side]].filter(Boolean).join(" ").toLowerCase();
      return hay.includes(query);
    }) : allEntries;
    get("mapping-count").textContent = mappingVersion ? (query ? entries.length + "/" + allEntries.length + " 筆" : allEntries.length + " 筆") : "";
    list.replaceChildren(...entries.map(([tag, entry]) => {
      const row = document.createElement("li");
      const button = document.createElement("button");
      button.type = "button";
      button.disabled = !mappingMatches || savingMapping;
      button.textContent = [entry.code, "Tag " + tag, labels[entry.purpose], entry.label, entry.model_id, sideNames[entry.equipment_side] || entry.equipment_side].filter(Boolean).join(" · ");
      button.setAttribute("aria-pressed", String(tagSelect.value === tag));
      button.addEventListener("click", () => {
        setMappingTag(tag);
        purposeSelect.focus();
      });
      row.append(button);
      return row;
    }));
  }

  function syncSimSpawnPanel() {
    const spawns = mappingVersion?.sim_spawns ?? {};
    const models = mappingVersion?.sim_models ?? {};
    const activeCount = Object.keys(spawns).length;
    get("sim-spawn-count").textContent = mappingVersion ? activeCount + " 台" : "";
    const tags = mappingVersion ? Object.keys(mappingVersion.graph.nodes).sort((a, b) => Number(a) - Number(b)) : [];
    for (const [vid, select, modelSel] of simSpawnSelects) {
      select.replaceChildren(new Option("未啟用", ""));
      for (const tag of tags) {
        const st = mappingVersion.stations.by_tag[tag];
        const desc = st && st.purpose !== "waypoint"
          ? "Tag " + tag + (st.code ? " · " + st.code : "") + (st.label ? "（" + st.label + "）" : "")
          : "Tag " + tag + "（路徑點）";
        select.add(new Option(desc, tag));
      }
      select.value = spawns[vid] ?? "";
      if (modelSel) modelSel.value = models[vid] ?? "";
    }
  }

  function simSpawnMessage(message, error = false) {
    const node = get("sim-spawn-message");
    node.textContent = message;
    node.dataset.error = error;
  }

  function setMappingTag(tag) {
    tagSelect.value = tag;
    const mapping = mappingVersion?.stations.by_tag[tag];
    const point = mappingVersion?.graph.nodes[tag];
    get("mapping-coordinate").textContent = point ? "X " + point[0] + " mm ／ Y " + point[1] + " mm" : "";
    purposeSelect.value = mapping?.purpose ?? "waypoint";
    codeInput.value = mapping?.code ?? "";
    nameInput.value = mapping?.label ?? "";
    const modelId = mapping?.model_id ?? "";
    if (modelId && ![...modelSelect.options].some(opt => opt.value === modelId)) {
      modelSelect.add(new Option(modelId + "（自訂模型）", modelId));
    }
    modelSelect.value = modelId;
    sideSelect.value = mapping?.equipment_side ?? "";
    get("mapping-remove").disabled = !mapping;
    selectPurpose();
    renderMappingList();
    draw();
  }

  async function loadStations(id, restoreTag = "", clearMessage = true) {
    const ticket = ++mappingTicket;
    mappingVersion = undefined;
    if (clearMessage) mappingMessage(id ? "正在讀取版本的站點對照…" : "");
    tagSelect.replaceChildren(new Option("選擇 Tag", ""));
    syncMapping();
    setMappingTag("");
    if (!id) return;
    try {
      const saved = await versionApi("/api/maps/stations?id=" + id);
      if (ticket !== mappingTicket) return;
      mappingVersion = saved;
      for (const tag of Object.keys(saved.graph.nodes).sort((a, b) => Number(a) - Number(b))) {
        tagSelect.add(new Option("Tag " + tag, tag));
      }
      syncMapping();
      syncSimSpawnPanel();
      setMappingTag(restoreTag);
      if (clearMessage) mappingMessage("");
    } catch (error) {
      if (ticket === mappingTicket && clearMessage) mappingMessage(error.message, true);
    }
  }

  function showSavedRouting() {
    if (!mappingVersion) return;
    const {graph, name} = mappingVersion;
    ++revision;
    if (matchingRouting(importedDraft, graph)) {
      displayDraft(importedDraft);
      status(name + " · 已套用相符的匯入圖層。");
      return;
    }
    const tags = Object.entries(graph.nodes).map(([id, [x,y]]) => ({
      TagNo:Number(id), Tag_X:x, Tag_Y:y, CanToMoveSet:[]
    }));
    const byId = new Map(tags.map(tag => [String(tag.TagNo), tag]));
    for (const [start, end] of graph.directions) {
      byId.get(end)?.CanToMoveSet.push({CanToMoveTag:Number(start)});
    }
    try {
      const nodes = readTags(tags);
      // Restore persisted SHIFT[2] headings & edge headings from the saved graph.
      if (graph.headings && typeof graph.headings === "object") {
        for (const [id, deg] of Object.entries(graph.headings)) {
          const n = nodes.get(Number(id));
          if (n && Number.isFinite(deg)) n.headingDeg = deg;
        }
      }
      if (graph.edge_headings && typeof graph.edge_headings === "object") {
        for (const [key, deg] of Object.entries(graph.edge_headings)) {
          const fromId = Number(key.split("->")[0]);
          const n = nodes.get(fromId);
          if (n && Number.isFinite(deg)) n.edgeHeadings[key] = deg;
        }
      }
      const savedEquipment = Array.isArray(mappingVersion.equipment) ? mappingVersion.equipment : [];
      const xs = [...tags.map(tag => tag.Tag_X), ...savedEquipment.flatMap(e => [e.x, e.x + e.w])];
      const ys = [...tags.map(tag => tag.Tag_Y), ...savedEquipment.flatMap(e => [e.y, e.y + e.h])];
      displayDraft({nodes, ...buildGraph(nodes), equipment:savedEquipment, texts:[], scan:[], reflectors:[],
        bounds:[Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)]}, true);
      status(name + " · 已載入儲存的路網" + (savedEquipment.length ? "與 " + savedEquipment.length + " 筆設備圖層。" : "。"));
    } catch (error) {
      mappingMessage(error.message, true);
    }
  }

  async function saveMapping(remove) {
    if (savingMapping || !mappingMatches || !tagSelect.value) return;
    const id = mappingVersion.id;
    const tag = tagSelect.value;
    if (remove && !confirm("清除 Tag " + tag + " 的站點對照？")) return;
    const mapping = {
      purpose: purposeSelect.value,
      code: codeInput.value,
      label: nameInput.value,
      initial_vehicle: null,
      model_id: modelSelect.value || null,
      equipment_side: sideSelect.value || null
    };
    savingMapping = true;
    syncMapping();
    renderMappingList();
    try {
      const saved = await versionApi("/api/maps/stations", {
        version:id, tag, expected_revision:mappingVersion.stations.revision,
        action: remove ? "remove" : "save",
        ...(remove ? {} : {mapping})
      });
      if (mappingVersion?.id === id) {
        mappingVersion.stations = saved.stations;
        syncSimSpawnPanel();
        setMappingTag(tag);
        mappingMessage("Tag " + tag + (remove ? " 的對照已清除。" : " 的對照已儲存。"));
      }
    } catch (error) {
      if (error.status === 409) await loadStations(id, tag, false);
      mappingMessage(error.message, true);
    } finally {
      savingMapping = false;
      syncMapping();
      renderMappingList();
    }
  }

  versionSelect.addEventListener("change", () => loadStations(versionSelect.value));
  tagSelect.addEventListener("change", () => setMappingTag(tagSelect.value));
  purposeSelect.addEventListener("change", () => { selectPurpose(); draw(); });
  modelSelect.addEventListener("change", draw);
  sideSelect.addEventListener("change", draw);
  if (mappingFilterInput) mappingFilterInput.addEventListener("input", renderMappingList);
  get("mapping-show").addEventListener("click", showSavedRouting);
  get("mapping-form").addEventListener("submit", event => { event.preventDefault(); saveMapping(false); });
  get("mapping-remove").addEventListener("click", () => saveMapping(true));
  get("sim-spawn-form").addEventListener("submit", async event => {
    event.preventDefault();
    if (savingSpawns || !mappingVersion) return;
    const id = mappingVersion.id;
    const spawns = Object.fromEntries(simSpawnSelects.map(([vid, select]) => [vid, select.value || null]));
    const models = Object.fromEntries(simSpawnSelects.map(([vid, , modelSel]) => [vid, modelSel?.value || null]));
    savingSpawns = true;
    syncMapping();
    try {
      const saved = await versionApi("/api/maps/sim-spawns", {version:id, spawns, models});
      if (mappingVersion?.id === id) {
        mappingVersion.sim_spawns = saved.sim_spawns;
        mappingVersion.sim_models = saved.sim_models ?? {};
        mappingVersion.stations = saved.stations;
        syncSimSpawnPanel();
        renderMappingList();
        draw();
        await refreshVersions(id);
        simSpawnMessage("模擬起始位置與 3D 車型已儲存。");
      }
    } catch (error) {
      simSpawnMessage(error.message, true);
    } finally {
      savingSpawns = false;
      syncMapping();
    }
  });
  stationPanel.addEventListener("toggle", () => { syncMapping(); draw(); });
  pickButton.addEventListener("click", () => {
    stationPanel.open = true;
    mappingPick = !mappingPick;
    syncMapping();
    draw();
  });
  if (location.hash === "#station-mapping") stationPanel.open = true;

  new ResizeObserver(draw).observe(canvas);
  refreshVersions();
  loadExample(true);
})();
