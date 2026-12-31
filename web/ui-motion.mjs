// Offline industrial micro-motion & animated numbers powered by:
// - barvian/number-flow@0.5.10 (web/vendor/number-flow/)
// - motiondivision/motion@12.6.2 (web/vendor/motion/)
import '/assets/vendor/number-flow/number-flow.mjs';
import { animate, spring } from '/assets/vendor/motion/motion.mjs';

const reducedMotion = () =>
  typeof window !== 'undefined' &&
  window.matchMedia &&
  window.matchMedia('(prefers-reduced-motion: reduce)').matches;

const SPRING_SNAPPY = { type: spring, visualDuration: 0.24, bounce: 0.1 };
const EASE_OUT = [0.22, 1, 0.36, 1];

function formatFallback(num, opts = {}) {
  const { decimals, prefix = '', suffix = '', format, locales = 'zh-TW' } = opts;
  try {
    const fmt = format || (typeof decimals === 'number'
      ? { minimumFractionDigits: decimals, maximumFractionDigits: decimals }
      : undefined);
    return prefix + new Intl.NumberFormat(locales, fmt).format(num) + suffix;
  } catch {
    return prefix + (typeof decimals === 'number' ? num.toFixed(decimals) : String(num)) + suffix;
  }
}

/**
 * In-place animated numeric readout using <number-flow>.
 * Never recreates the DOM node on polling refreshes; only animates when the value changes.
 */
function setNumber(container, rawValue, opts = {}) {
  if (!container) return;
  const num = Number(rawValue);
  if (!Number.isFinite(num)) {
    container.textContent = rawValue == null ? '—' : String(rawValue);
    delete container.dataset.nfLast;
    return;
  }
  const { decimals, prefix = '', suffix = '', format, locales = 'zh-TW' } = opts;
  const sig = `${num}|${decimals ?? ''}|${prefix}|${suffix}`;
  if (container.dataset.nfLast === sig && container.firstElementChild?.tagName === 'NUMBER-FLOW') {
    return;
  }
  container.dataset.nfLast = sig;

  if (reducedMotion() || !customElements.get('number-flow')) {
    container.textContent = formatFallback(num, opts);
    return;
  }

  let flow = container.querySelector(':scope > number-flow');
  if (!flow) {
    container.textContent = '';
    flow = document.createElement('number-flow');
    flow.transformTiming = { duration: 340, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' };
    flow.spinTiming = { duration: 360, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' };
    flow.opacityTiming = { duration: 180, easing: 'ease-out' };
    flow.willChange = false;
    container.appendChild(flow);
  }
  flow.locales = locales;
  flow.format = format || (typeof decimals === 'number'
    ? { minimumFractionDigits: decimals, maximumFractionDigits: decimals }
    : { maximumFractionDigits: 2 });
  flow.numberPrefix = prefix;
  flow.numberSuffix = suffix;
  flow.update(num);
}

/** Subtle industrial entrance animation for newly inserted cards, rows, or callouts. */
function animateEnter(el, opts = {}) {
  if (!el || reducedMotion()) return;
  const { y = 6, duration = 0.22, delay = 0 } = opts;
  try {
    animate(el, { opacity: [0, 1], y: [y, 0] }, { duration, delay, ease: EASE_OUT });
  } catch {}
}

/** Spring scale-and-fade entrance for native <dialog> modals. */
function animateDialog(dialog) {
  if (!dialog || reducedMotion()) return;
  try {
    animate(dialog, { opacity: [0, 1], scale: [0.97, 1], y: [8, 0] }, SPRING_SNAPPY);
  } catch {}
}

/** Crisp highlight pulse when an ECS signal flips or a live value changes. */
function animatePulse(el) {
  if (!el || reducedMotion()) return;
  try {
    animate(el, { scale: [1, 1.03, 1] }, { duration: 0.26, ease: EASE_OUT });
  } catch {}
}

/** Smooth spring width transition for progress bars (WCS 9-step / AGV progress). */
function animateWidth(el, pct) {
  if (!el) return;
  const clamped = Math.min(100, Math.max(0, Number(pct) || 0));
  const target = clamped + '%';
  if (el.dataset.motionWidth === target) return;
  el.dataset.motionWidth = target;
  if (reducedMotion()) {
    el.style.width = target;
    return;
  }
  try {
    animate(el, { width: target }, SPRING_SNAPPY);
  } catch {
    el.style.width = target;
  }
}

/** Auto-attaches a spring-gliding underline indicator to any [role="tablist"]. */
function initTabIndicator(tablist) {
  if (!tablist || tablist.dataset.motionTabs) return;
  tablist.dataset.motionTabs = '1';
  if (getComputedStyle(tablist).position === 'static') {
    tablist.style.position = 'relative';
  }
  const bar = document.createElement('span');
  bar.className = 'motion-tab-indicator';
  bar.setAttribute('aria-hidden', 'true');
  tablist.appendChild(bar);

  let initialized = false;
  const sync = () => {
    const active = tablist.querySelector('[role="tab"][aria-selected="true"], .view-tab.active, .service-tab.active');
    if (!active || active.hidden || active.offsetParent === null) {
      bar.style.opacity = '0';
      return;
    }
    const left = active.offsetLeft;
    const width = active.offsetWidth;
    if (width <= 0) return;
    if (!initialized || reducedMotion()) {
      initialized = true;
      bar.style.opacity = '1';
      bar.style.transform = `translateX(${left}px)`;
      bar.style.width = `${width}px`;
      return;
    }
    try {
      animate(bar, { opacity: 1, x: left, width }, SPRING_SNAPPY);
    } catch {
      bar.style.opacity = '1';
      bar.style.transform = `translateX(${left}px)`;
      bar.style.width = `${width}px`;
    }
  };

  const mo = new MutationObserver(() => requestAnimationFrame(sync));
  mo.observe(tablist, { subtree: true, attributes: true, attributeFilter: ['aria-selected', 'class', 'hidden'] });
  if (typeof ResizeObserver !== 'undefined') {
    new ResizeObserver(() => requestAnimationFrame(sync)).observe(tablist);
  }
  window.addEventListener('resize', () => requestAnimationFrame(sync));
  requestAnimationFrame(sync);
  setTimeout(sync, 220);
}

/** Magnetic hover highlight pill that glides smoothly behind top nav items. */
function initNavHighlight(nav) {
  if (!nav || nav.dataset.motionNav) return;
  nav.dataset.motionNav = '1';
  if (getComputedStyle(nav).position === 'static') nav.style.position = 'relative';
  const pill = document.createElement('span');
  pill.className = 'motion-nav-highlight';
  pill.setAttribute('aria-hidden', 'true');
  nav.prepend(pill);

  let active = false;
  const moveTo = (item) => {
    if (!item || reducedMotion()) return;
    const x = item.offsetLeft;
    const y = item.offsetTop;
    const w = item.offsetWidth;
    const h = item.offsetHeight;
    if (w <= 0 || h <= 0) return;
    if (!active) {
      active = true;
      pill.style.transform = `translate(${x}px, ${y}px)`;
      pill.style.width = `${w}px`;
      pill.style.height = `${h}px`;
      try { animate(pill, { opacity: [0, 1] }, { duration: 0.14 }); } catch { pill.style.opacity = '1'; }
    } else {
      try { animate(pill, { opacity: 1, x, y, width: w, height: h }, SPRING_SNAPPY); }
      catch { pill.style.transform = `translate(${x}px, ${y}px)`; pill.style.width = `${w}px`; pill.style.height = `${h}px`; }
    }
  };
  nav.querySelectorAll('a').forEach((a) => {
    a.addEventListener('pointerenter', () => moveTo(a));
    a.addEventListener('focus', () => moveTo(a));
  });
  nav.addEventListener('pointerleave', () => {
    active = false;
    try { animate(pill, { opacity: 0 }, { duration: 0.16 }); } catch { pill.style.opacity = '0'; }
  });
}

/** Animated SVG icon micro-feedback on nav links, view tabs, and brand mark. */
function initAnimatedIcons() {
  if (reducedMotion()) return;
  const brand = document.querySelector('.app-brand');
  const brandIcon = brand?.querySelector('svg');
  if (brand && brandIcon) {
    brand.addEventListener('pointerenter', () => {
      try { animate(brandIcon, { x: [0, 3, 0] }, { duration: 0.34, ease: EASE_OUT }); } catch {}
    });
  }
  document.addEventListener('pointerenter', (e) => {
    const target = e.target?.closest?.('.app-nav a, .view-tab, .service-tab');
    if (!target) return;
    const svg = target.querySelector('svg.nav-icon, svg.tab-icon');
    if (!svg || svg.dataset.iconAnim === '1') return;
    svg.dataset.iconAnim = '1';
    try {
      animate(svg, { scale: [1, 1.14, 1], y: [0, -1.5, 0] }, { duration: 0.3, ease: EASE_OUT })
        .finished.finally(() => { delete svg.dataset.iconAnim; });
    } catch { delete svg.dataset.iconAnim; }
  }, true);
}

/** Smooth accordion reveal/collapse for all native <details> elements (delegated). */
function initSmoothDetails() {
  document.addEventListener('click', (e) => {
    if (reducedMotion()) return;
    const summary = e.target?.closest?.('details > summary');
    if (!summary) return;
    const details = summary.parentElement;
    if (!details || details.tagName !== 'DETAILS') return;
    const bodyEls = [...details.children].filter((c) => c !== summary);
    if (!bodyEls.length) return;
    if (!details.open) {
      // Opening: let native open happen, then animate content in smoothly.
      requestAnimationFrame(() => {
        if (!details.open) return;
        bodyEls.forEach((node) => {
          try { animate(node, { opacity: [0, 1], y: [-5, 0] }, { duration: 0.2, ease: EASE_OUT }); } catch {}
        });
      });
    } else {
      // Closing: animate content out briefly before closing.
      e.preventDefault();
      Promise.all(bodyEls.map((node) => {
        try { return animate(node, { opacity: [1, 0], y: [0, -4] }, { duration: 0.13, ease: EASE_OUT }).finished; }
        catch { return Promise.resolve(); }
      })).finally(() => {
        details.open = false;
        bodyEls.forEach((node) => { node.style.opacity = ''; node.style.transform = ''; });
      });
    }
  });
}

/** Tactile spring press feedback on interactive buttons & copy confirmation flash. */
function initTactileButtons() {
  if (reducedMotion()) return;
  const sel = '.button, button.primary, button.danger, .signal-toggle, .job-subtask-chip';
  document.addEventListener('pointerdown', (e) => {
    const btn = e.target?.closest?.(sel);
    if (!btn || btn.disabled) return;
    try { animate(btn, { scale: 0.97 }, { duration: 0.08, ease: EASE_OUT }); } catch {}
  }, true);
  const release = (e) => {
    const btn = e.target?.closest?.(sel);
    if (!btn) return;
    try { animate(btn, { scale: 1 }, SPRING_SNAPPY); } catch { btn.style.transform = ''; }
  };
  document.addEventListener('pointerup', release, true);
  document.addEventListener('pointercancel', release, true);
  document.addEventListener('pointerleave', (e) => {
    const btn = e.target?.closest?.(sel);
    if (btn && btn.style.transform) {
      try { animate(btn, { scale: 1 }, { duration: 0.12 }); } catch { btn.style.transform = ''; }
    }
  }, true);

  // Copy button feedback pop when clicking buttons labeled 複製
  document.addEventListener('click', (e) => {
    const btn = e.target?.closest?.('button');
    if (!btn || btn.disabled) return;
    const txt = (btn.textContent || '').trim();
    if (!txt.includes('複製') || btn.dataset.copyFlashing) return;
    btn.dataset.copyFlashing = '1';
    const orig = btn.textContent;
    btn.classList.add('copy-success-flash');
    try { animate(btn, { scale: [0.96, 1.04, 1] }, { duration: 0.28, ease: EASE_OUT }); } catch {}
    setTimeout(() => {
      if (btn.textContent === orig) btn.textContent = '✓ 已複製';
      setTimeout(() => {
        if (btn.textContent === '✓ 已複製') btn.textContent = orig;
        btn.classList.remove('copy-success-flash');
        delete btn.dataset.copyFlashing;
      }, 1300);
    }, 60);
  });
}

/** Universal page enhancers: sliding tabs, magnetic nav, animated icons, smooth details, tactile press, spring <dialog>, and alert banner slide-in. */
function bootstrapUniversalMotion() {
  document.querySelectorAll('[role="tablist"]').forEach(initTabIndicator);
  document.querySelectorAll('.app-nav').forEach(initNavHighlight);
  initAnimatedIcons();
  initSmoothDetails();
  initTactileButtons();

  // Patch HTMLDialogElement.prototype.showModal once so every modal gets spring entrance.
  if (typeof HTMLDialogElement !== 'undefined' && !HTMLDialogElement.prototype.__uiMotionPatched) {
    const origShowModal = HTMLDialogElement.prototype.showModal;
    HTMLDialogElement.prototype.__uiMotionPatched = true;
    HTMLDialogElement.prototype.showModal = function (...args) {
      const res = origShowModal.apply(this, args);
      animateDialog(this);
      return res;
    };
  }

  // Smooth slide-in whenever error/attention banners become visible.
  const banners = document.querySelectorAll('#error, #attention-banner, .banner');
  banners.forEach((banner) => {
    let wasHidden = banner.hidden;
    new MutationObserver(() => {
      if (wasHidden && !banner.hidden) {
        animateEnter(banner, { y: -6, duration: 0.22 });
      }
      wasHidden = banner.hidden;
    }).observe(banner, { attributes: true, attributeFilter: ['hidden'] });
  });
}

window.UiMotion = Object.freeze({
  setNumber,
  animateEnter,
  animateDialog,
  animatePulse,
  animateWidth,
  initTabIndicator,
  reducedMotion,
});

if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', bootstrapUniversalMotion);
} else {
  bootstrapUniversalMotion();
}
