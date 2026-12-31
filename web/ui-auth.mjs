// Universal Role-Based Access Control (RBAC) UI across all 7 AGV Fleet Studio services.
// Roles: admin (full 7 services + account mgmt), operator (:8210 dispatch/cancel), viewer (:8210 read-only).

const ROLE_LABELS = {
  admin: '系統管理員',
  fleet_eng: 'AGV／系統工程師',
  equipment_eng: '設備／PLC 工程師',
  supervisor: '操作員主管',
  operator: '產線操作員',
  viewer: '檢視員',
};
const ROLE_SERVICES = {
  viewer: new Set(['central']),
  operator: new Set(['central']),
  supervisor: new Set(['central', 'wcs']),
  equipment_eng: new Set(['central', 'ecs']),
  fleet_eng: new Set(['central', 'wcs', 'rcs', 'agv', 'v1']),
  admin: new Set(['central', 'wcs', 'rcs', 'ecs', 'agv', 'v1']),
};
const DISPATCH_ROLES = new Set(['operator', 'supervisor', 'fleet_eng', 'admin']);
const ENG_TAB_ROLES = new Set(['fleet_eng', 'admin']);
const ADMIN_ONLY_VIEWS = new Set(['vehicles', 'stations', 'api', 'catalog']);
const ROLE_OPTIONS_HTML = (selected) =>
  [
    ['admin', '系統管理員 (admin)'],
    ['fleet_eng', 'AGV／系統工程師 (fleet_eng)'],
    ['equipment_eng', '設備／PLC 工程師 (equipment_eng)'],
    ['supervisor', '操作員主管 (supervisor)'],
    ['operator', '產線操作員 (operator)'],
    ['viewer', '檢視員 (viewer)'],
  ]
    .map(([v, l]) => `<option value="${v}"${selected === v ? ' selected' : ''}>${l}</option>`)
    .join('');

let authState = { auth_enabled: false, operator: null };
let modalsReady = false;

async function authApi(path, body) {
  const res = await fetch(
    path,
    body === undefined
      ? { credentials: 'same-origin' }
      : {
          method: 'POST',
          credentials: 'same-origin',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(body),
        }
  );
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
  return data;
}

function currentService() {
  const port = location.port;
  if (port === '8210') return location.pathname.startsWith('/v1') ? 'v1' : 'central';
  if (port === '8211') return 'rcs';
  if (port === '8215') return 'wcs';
  if (port === '8216') return 'ecs';
  if (['8212', '8213', '8214'].includes(port)) return 'agv';
  return document.querySelector('.app-nav a[aria-current="page"]')?.dataset.service || 'central';
}

function ensureModals() {
  if (modalsReady) return;
  modalsReady = true;

  // 1. Login dialog (works on every page, including WCS/ECS/AGV)
  const loginDlg = document.createElement('dialog');
  loginDlg.id = 'rbac-login-dialog';
  loginDlg.className = 'recovery-dialog rbac-dialog';
  loginDlg.innerHTML = `
    <form id="rbac-login-form" method="dialog">
      <div class="panel-head">
        <div>
          <img src="/assets/logo-chingtech.svg" alt="Ching Tech 擎添工業" style="height:36px;width:auto;display:block;margin-bottom:6px">
          <h2>操作員帳號登入</h2>
        </div>
        <button type="button" class="button" id="rbac-login-close">關閉</button>
      </div>
      <div class="recovery-body">
        <div class="recovery-fields">
          <label>帳號<input id="rbac-login-user" required autocomplete="username" maxlength="40" placeholder="例如 admin 或 operator01"></label>
          <label>密碼<input id="rbac-login-pass" type="password" required autocomplete="current-password" maxlength="80"></label>
        </div>
        <p class="sub">登入一次即自動同步所有服務（:8210–8216）。操作員與檢視員僅顯示外部介接入口。</p>
        <p id="rbac-login-err" class="job-wait" hidden></p>
      </div>
      <div class="recovery-actions">
        <button type="button" class="button" id="rbac-login-cancel">取消</button>
        <button type="submit" class="button primary" id="rbac-login-submit">登入</button>
      </div>
    </form>`;
  document.body.appendChild(loginDlg);

  // 2. Account & permission management dialog (for bootstrap & admin)
  const adminDlg = document.createElement('dialog');
  adminDlg.id = 'rbac-admin-dialog';
  adminDlg.className = 'recovery-dialog rbac-dialog rbac-admin-dialog';
  adminDlg.innerHTML = `
    <div class="panel-head">
      <div><div class="eyebrow">RBAC · data/operators.json</div><h2>帳號與權限管理</h2></div>
      <button type="button" class="button" id="rbac-admin-close">關閉</button>
    </div>
    <div class="recovery-body" id="rbac-admin-body"></div>`;
  document.body.appendChild(adminDlg);

  // 3. Fullscreen gate for non-admin accessing internal services
  const gate = document.createElement('div');
  gate.id = 'rbac-internal-gate';
  gate.className = 'rbac-gate';
  gate.hidden = true;
  gate.innerHTML = `
    <div class="rbac-gate-card">
      <div class="eyebrow">INTERNAL SERVICE · 內部工程服務</div>
      <h2>此頁面僅限管理員（admin）存取</h2>
      <p id="rbac-gate-desc">一般產線操作員與檢視員請使用「外部介接入口（:8210）」進行日常叫車與監看。</p>
      <div class="rbac-gate-actions">
        <a class="button primary" href="http://127.0.0.1:8210/">返回外部介接入口 (:8210)</a>
        <button type="button" class="button" id="rbac-gate-login">以管理員帳號登入</button>
      </div>
    </div>`;
  document.body.appendChild(gate);

  // Wire login events
  const closeLogin = () => loginDlg.close();
  document.getElementById('rbac-login-close').onclick = closeLogin;
  document.getElementById('rbac-login-cancel').onclick = closeLogin;
  document.getElementById('rbac-gate-login').onclick = () => openLoginDialog();
  document.getElementById('rbac-admin-close').onclick = () => adminDlg.close();

  document.getElementById('rbac-login-form').onsubmit = async (e) => {
    e.preventDefault();
    const errEl = document.getElementById('rbac-login-err');
    const submitBtn = document.getElementById('rbac-login-submit');
    errEl.hidden = true;
    submitBtn.disabled = true;
    try {
      await authApi('/api/auth/login', {
        username: document.getElementById('rbac-login-user').value.trim(),
        password: document.getElementById('rbac-login-pass').value,
      });
      loginDlg.close();
      await refreshAuth();
    } catch (err) {
      errEl.textContent = err.message;
      errEl.hidden = false;
    } finally {
      submitBtn.disabled = false;
    }
  };
}

function openLoginDialog() {
  ensureModals();
  const dlg = document.getElementById('rbac-login-dialog');
  document.getElementById('rbac-login-err').hidden = true;
  document.getElementById('rbac-login-pass').value = '';
  dlg.showModal();
  document.getElementById('rbac-login-user').focus();
}

async function openAdminDialog() {
  ensureModals();
  const dlg = document.getElementById('rbac-admin-dialog');
  const body = document.getElementById('rbac-admin-body');
  body.innerHTML = '<p class="sub">讀取帳號設定中…</p>';
  dlg.showModal();
  await renderAdminBody();
}

async function renderAdminBody() {
  const body = document.getElementById('rbac-admin-body');
  let res;
  try {
    res = await authApi('/api/auth/operators');
  } catch (err) {
    body.innerHTML = `<p class="job-wait">${err.message}</p>`;
    return;
  }

  if (!res.auth_enabled) {
    body.innerHTML = `
      <div class="job-recovery-info">
        <strong>目前為「開發免登入模式」（尚未建立 data/operators.json）</strong>
        <div>啟用後將建立 6 組工廠標準角色預設帳號，並依角色能力自動隔離服務與操作權限：</div>
        <ul class="rbac-preset-list">
          <li><code>admin</code> / <code>admin1234</code>（<b>系統管理員</b>：全 7 服務＋帳號與權限管理）</li>
          <li><code>fleet01</code> / <code>eng1234</code>（<b>AGV／系統工程師</b>：RCS／AGV／WCS／地圖／車隊／API）</li>
          <li><code>equip01</code> / <code>plc1234</code>（<b>設備／PLC 工程師</b>：外部入口＋ECS 機台訊號與模板）</li>
          <li><code>supervisor01</code> / <code>sup1234</code>（<b>操作員主管</b>：外部入口＋WCS 異常復歸與認領）</li>
          <li><code>operator01</code> / <code>op1234</code>（<b>產線操作員</b>：僅 :8210 下單與取消）</li>
          <li><code>viewer01</code> / <code>view1234</code>（<b>檢視員</b>：僅 :8210 唯讀監看與匯出）</li>
        </ul>
      </div>
      <div class="rbac-admin-footer">
        <button type="button" class="button primary" id="rbac-bootstrap-btn">一鍵啟用 6 角色權限保護</button>
      </div>
      <p id="rbac-admin-err" class="job-wait" hidden></p>`;
    document.getElementById('rbac-bootstrap-btn').onclick = async (e) => {
      e.currentTarget.disabled = true;
      try {
        await authApi('/api/auth/operators', { action: 'bootstrap' });
        await refreshAuth();
        await renderAdminBody();
      } catch (err) {
        const er = document.getElementById('rbac-admin-err');
        er.textContent = err.message;
        er.hidden = false;
        e.currentTarget.disabled = false;
      }
    };
    return;
  }

  const me = authState.operator?.username || '';
  const rows = (res.operators || [])
    .map(
      (op) => `
      <tr data-user="${op.username}">
        <td><strong>${op.username}</strong>${op.username === me ? ' <span class="badge">目前登入</span>' : ''}</td>
        <td>
          <select class="rbac-role-sel">${ROLE_OPTIONS_HTML(op.role)}</select>
        </td>
        <td><span class="badge ${op.enabled ? 'COMPLETED' : 'CANCELED'}">${op.enabled ? '啟用中' : '已停用'}</span></td>
        <td class="rbac-row-actions">
          <button type="button" class="button rbac-toggle-btn">${op.enabled ? '停用' : '啟用'}</button>
          <button type="button" class="button rbac-pw-btn">改密碼</button>
          ${op.username !== me ? '<button type="button" class="button danger rbac-del-btn">刪除</button>' : ''}
        </td>
      </tr>`
    )
    .join('');

  body.innerHTML = `
    <div class="rbac-me-bar">
      <span>目前登入：<strong>${me}</strong>（${ROLE_LABELS[authState.operator?.role] || ''}）</span>
      <button type="button" class="button" id="rbac-logout-btn">登出目前帳號</button>
    </div>
    <table class="rbac-table">
      <thead><tr><th>帳號</th><th>角色</th><th>狀態</th><th>操作</th></tr></thead>
      <tbody>${rows}</tbody>
    </table>
    <form id="rbac-add-form" class="rbac-add-form">
      <strong>新增帳號</strong>
      <div class="recovery-fields">
        <label>帳號（英數／底線）<input id="rbac-new-user" required maxlength="40" pattern="[A-Za-z0-9_-]+"></label>
        <label>角色<select id="rbac-new-role">${ROLE_OPTIONS_HTML('operator')}</select></label>
        <label>初始密碼（至少 4 碼）<input id="rbac-new-pass" type="password" required minlength="4" maxlength="80"></label>
      </div>
      <button type="submit" class="button primary">新增帳號</button>
    </form>
    <div class="rbac-admin-footer">
      <button type="button" class="button danger" id="rbac-disable-all-btn">停用權限保護（切回開發免登入）</button>
    </div>
    <p id="rbac-admin-err" class="job-wait" hidden></p>`;

  const showErr = (msg) => {
    const er = document.getElementById('rbac-admin-err');
    er.textContent = msg;
    er.hidden = false;
  };

  document.getElementById('rbac-logout-btn').onclick = async () => {
    await authApi('/api/auth/logout', {});
    document.getElementById('rbac-admin-dialog').close();
    await refreshAuth();
  };

  document.getElementById('rbac-add-form').onsubmit = async (e) => {
    e.preventDefault();
    try {
      await authApi('/api/auth/operators', {
        action: 'upsert',
        username: document.getElementById('rbac-new-user').value.trim(),
        role: document.getElementById('rbac-new-role').value,
        password: document.getElementById('rbac-new-pass').value,
        enabled: true,
      });
      await renderAdminBody();
    } catch (err) {
      showErr(err.message);
    }
  };

  body.querySelectorAll('tr[data-user]').forEach((tr) => {
    const uname = tr.dataset.user;
    const sel = tr.querySelector('.rbac-role-sel');
    sel.onchange = async () => {
      try {
        await authApi('/api/auth/operators', { action: 'upsert', username: uname, role: sel.value });
        await refreshAuth();
        await renderAdminBody();
      } catch (err) {
        showErr(err.message);
        await renderAdminBody();
      }
    };
    tr.querySelector('.rbac-toggle-btn').onclick = async () => {
      const curEnabled = tr.querySelector('.rbac-toggle-btn').textContent === '停用';
      try {
        await authApi('/api/auth/operators', {
          action: 'upsert',
          username: uname,
          role: sel.value,
          enabled: !curEnabled,
        });
        await renderAdminBody();
      } catch (err) {
        showErr(err.message);
      }
    };
    tr.querySelector('.rbac-pw-btn').onclick = async () => {
      const pw = window.prompt(`請輸入 ${uname} 的新密碼（至少 4 字元）：`);
      if (!pw) return;
      try {
        await authApi('/api/auth/operators', { action: 'upsert', username: uname, role: sel.value, password: pw });
        alert(`已更新 ${uname} 密碼。`);
      } catch (err) {
        showErr(err.message);
      }
    };
    const delBtn = tr.querySelector('.rbac-del-btn');
    if (delBtn) {
      delBtn.onclick = async () => {
        if (!window.confirm(`確定刪除帳號 ${uname}？`)) return;
        try {
          await authApi('/api/auth/operators', { action: 'delete', username: uname });
          await renderAdminBody();
        } catch (err) {
          showErr(err.message);
        }
      };
    }
  });

  document.getElementById('rbac-disable-all-btn').onclick = async () => {
    if (!window.confirm('確定停用權限保護並切回「開發免登入模式」？')) return;
    try {
      await authApi('/api/auth/operators', { action: 'disable_all' });
      document.getElementById('rbac-admin-dialog').close();
      await refreshAuth();
    } catch (err) {
      showErr(err.message);
    }
  };
}

function applyRoleUi() {
  const pill = document.getElementById('auth-pill');
  const enabled = Boolean(authState.auth_enabled);
  const op = authState.operator;
  const role = op?.role || null;
  const allowedServices = !enabled ? null : (ROLE_SERVICES[role] || new Set(['central']));
  const canOperate = !enabled || DISPATCH_ROLES.has(role);
  const canSeeEngTabs = !enabled || ENG_TAB_ROLES.has(role);
  const svc = currentService();

  if (pill) {
    pill.hidden = false;
    if (!enabled) {
      pill.textContent = '權限管理（未啟用）';
      pill.dataset.role = 'open';
    } else if (!op) {
      pill.textContent = '登入帳號';
      pill.dataset.role = 'guest';
    } else if (role === 'admin') {
      pill.textContent = `${op.username}（系統管理員）· 權限`;
      pill.dataset.role = 'admin';
    } else {
      pill.textContent = `${op.username}（${ROLE_LABELS[role] || role}）· 登出`;
      pill.dataset.role = role;
    }
  }

  // 1. Top nav isolation by capability matrix
  document.querySelectorAll('.app-nav a[data-service]').forEach((a) => {
    const targetSvc = a.dataset.service;
    a.hidden = Boolean(enabled && allowedServices && !allowedServices.has(targetSvc));
  });

  // 2. View tab isolation on :8210
  document.querySelectorAll('.view-tabs [data-view]').forEach((tab) => {
    const v = tab.dataset.view;
    if (ADMIN_ONLY_VIEWS.has(v)) {
      if (enabled && !canSeeEngTabs) {
        tab.hidden = true;
        if (tab.getAttribute('aria-selected') === 'true') {
          document.querySelector('.view-tabs [data-view="overview"]')?.click();
        }
      } else if (svc !== 'agv') {
        tab.hidden = false;
      }
    }
  });

  // 3. Read-only mode for roles without dispatch capability (viewer / equipment_eng / guest)
  document.body.classList.toggle('rbac-readonly', enabled && !canOperate);
  const submitBtn = document.getElementById('submit');
  if (submitBtn) submitBtn.disabled = enabled && !canOperate;
  const mobileOrder = document.getElementById('mobile-order-toggle');
  if (mobileOrder && enabled && !canOperate) mobileOrder.hidden = true;

  // 4. Internal service gate based on ROLE_SERVICES
  const gate = document.getElementById('rbac-internal-gate');
  if (gate) {
    const blocked = Boolean(enabled && allowedServices && !allowedServices.has(svc));
    gate.hidden = !blocked;
    if (blocked) {
      const desc = document.getElementById('rbac-gate-desc');
      if (desc) {
        desc.textContent = op
          ? `目前登入帳號 ${op.username}（${ROLE_LABELS[role] || role}）無權存取此服務頁面，請返回外部介接入口（:8210）或切換具對應權限之帳號。`
          : '系統已啟用權限保護，請先登入具備此服務權限之帳號。';
      }
    }
  }
}

async function refreshAuth() {
  try {
    authState = await authApi('/api/auth/me');
  } catch {
    authState = { auth_enabled: false, operator: null };
  }
  ensureModals();
  applyRoleUi();
  document.dispatchEvent(new CustomEvent('rbac-state', { detail: authState }));
}

function initRbac() {
  ensureModals();
  const pill = document.getElementById('auth-pill');
  if (pill) {
    pill.onclick = async () => {
      if (!authState.auth_enabled || authState.operator?.role === 'admin') {
        await openAdminDialog();
      } else if (!authState.operator) {
        openLoginDialog();
      } else {
        if (window.confirm(`目前為 ${authState.operator.username}（${ROLE_LABELS[authState.operator.role] || authState.operator.role}），確定登出？`)) {
          await authApi('/api/auth/logout', {});
          await refreshAuth();
        }
      }
    };
  }
  refreshAuth();
}

window.UiAuth = Object.freeze({ refreshAuth, openLoginDialog, openAdminDialog, getState: () => authState });

if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', initRbac);
} else {
  initRbac();
}
