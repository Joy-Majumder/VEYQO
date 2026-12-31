/* VEYQO dashboard client. No build step and no external libraries. */
'use strict';

const $ = (selector, root = document) => root.querySelector(selector);

class ApiError extends Error {
  constructor(message, status, code) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.code = code;
  }
}

const STATUS_LABEL = {
  created: 'Created',
  queued: 'Queued',
  paused: 'Paused',
  running: 'Running',
  retrying: 'Retrying',
  waiting_for_approval: 'Needs approval',
  completed: 'Completed',
  failed: 'Failed',
  cancelled: 'Cancelled',
};

const STATUS_TONE = {
  created: 'neutral',
  queued: 'neutral',
  paused: 'neutral',
  running: 'active',
  retrying: 'active',
  waiting_for_approval: 'warn',
  completed: 'ok',
  failed: 'bad',
  cancelled: 'muted',
};

const AVAILABILITY_LABEL = {
  available: 'Available',
  busy: 'Busy',
  disabled: 'Disabled',
  unhealthy: 'Unhealthy',
};

const AVAILABILITY_TONE = {
  available: 'ok',
  busy: 'active',
  disabled: 'muted',
  unhealthy: 'bad',
};

const state = {
  runs: [],
  selectedId: null,
  detail: null,
  events: [],
  eventIds: new Set(),
  employees: [],
  project: null,
  setup: null,
  tab: 'overview',
  stream: null,
  live: false,
  pollTimer: null,
  loadedOnce: false,
  busy: false,
  detailTimer: null,
  runsTimer: null,
  toastTimer: null,
};

/* ---------- Small helpers ---------- */

function storageGet(key, fallback = null) {
  try {
    return window.localStorage.getItem(key) ?? fallback;
  } catch {
    return fallback;
  }
}

function storageSet(key, value) {
  try {
    window.localStorage.setItem(key, value);
  } catch {
    /* storage is optional */
  }
}

function esc(value) {
  return String(value ?? '').replace(/[&<>"']/g, (ch) => {
    switch (ch) {
      case '&':
        return '&amp;';
      case '<':
        return '&lt;';
      case '>':
        return '&gt;';
      case '"':
        return '&quot;';
      default:
        return '&#39;';
    }
  });
}

function shortId(value) {
  return String(value ?? '').slice(0, 8);
}

function isTerminal(status) {
  return status === 'completed' || status === 'failed' || status === 'cancelled';
}

function pill(status) {
  const label = STATUS_LABEL[status] || status;
  const tone = STATUS_TONE[status] || 'neutral';
  return `<span class="pill" data-tone="${tone}">${esc(label)}</span>`;
}

function fmtDate(value) {
  if (!value) return '—';
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return esc(value);
  return date.toLocaleString(undefined, {
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  });
}

function timeAgo(value) {
  if (!value) return '';
  const date = new Date(value);
  const seconds = Math.floor((Date.now() - date.getTime()) / 1000);
  if (Number.isNaN(seconds)) return '';
  if (seconds < 45) return 'just now';
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes}m ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours}h ago`;
  const days = Math.floor(hours / 24);
  if (days < 7) return `${days}d ago`;
  return date.toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
}

function clockTime(value) {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return '';
  return date.toLocaleTimeString(undefined, {
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
  });
}

function toast(message, tone = '') {
  const element = $('#toast');
  element.textContent = message;
  element.dataset.tone = tone;
  element.hidden = false;
  window.clearTimeout(state.toastTimer);
  state.toastTimer = window.setTimeout(() => {
    element.hidden = true;
  }, 3200);
}

/* ---------- API ---------- */

async function api(path, options = {}) {
  const { skipAuth = false, ...init } = options;
  const headers = { ...(init.headers || {}) };
  if (init.body !== undefined) {
    headers['Content-Type'] = 'application/json';
  }
  let response;
  try {
    response = await fetch('/api/v1' + path, {
      credentials: 'same-origin',
      ...init,
      headers,
    });
  } catch {
    throw new ApiError('Cannot reach the VEYQO server.', 0, 'network');
  }
  const text = await response.text();
  let data = null;
  if (text) {
    try {
      data = JSON.parse(text);
    } catch {
      data = null;
    }
  }
  if (!response.ok) {
    if (response.status === 401 && !skipAuth) {
      showLogin();
    }
    const message = data?.error?.message || `Request failed (${response.status})`;
    throw new ApiError(message, response.status, data?.error?.code);
  }
  return data;
}

/* ---------- Session and boot ---------- */

function showLogin(message = '') {
  closeStream();
  stopPolling();
  state.loadedOnce = false;
  state.detail = null;
  state.events = [];
  state.eventIds = new Set();
  state.selectedId = null;
  state.runs = [];
  state.busy = false;
  $('#app-view').hidden = true;
  $('#login-view').hidden = false;
  const error = $('#login-error');
  error.textContent = message;
  error.hidden = !message;
  $('#token-input').value = '';
  $('#login-submit').disabled = false;
  $('#login-submit').textContent = 'Sign in';
  window.setTimeout(() => $('#token-input').focus(), 0);
}

async function enterApp() {
  $('#login-view').hidden = true;
  $('#app-view').hidden = false;
  await loadTeam();
  await loadSetup().catch(() => {});
  await loadRuns();
  if (!state.selectedId || !state.runs.some((item) => item.run.id === state.selectedId)) {
    state.selectedId = state.runs[0]?.run.id ?? null;
    if (state.selectedId) {
      storageSet('veyqo.selected', state.selectedId);
    }
  }
  state.loadedOnce = true;
  renderRuns();
  if (state.selectedId) {
    await selectRun(state.selectedId, { force: true });
  } else {
    renderMain();
  }
  startPolling();
}

async function boot() {
  try {
    await api('/auth/session');
  } catch (error) {
    if (error instanceof ApiError && error.status === 401) {
      showLogin();
    } else {
      showLogin(error.message || 'Cannot reach the VEYQO server.');
    }
    return;
  }
  try {
    await enterApp();
  } catch (error) {
    if (!(error instanceof ApiError && error.status === 401)) {
      toast(error.message || 'Could not load the dashboard.', 'bad');
    }
  }
}

/* ---------- Data loading ---------- */

async function loadTeam() {
  const data = await api('/employees');
  state.employees = data.employees || [];
  state.project = data.project || null;
  $('#project-name').textContent = state.project?.name || 'project';
  $('#project-name').title = state.project?.name || '';
}

async function loadSetup() {
  state.setup = await api('/setup');
  if (state.project && state.setup.project) {
    state.project = { ...state.project, ...state.setup.project };
  }
  if (state.detail) renderMain();
}

function keyStatus(items, optional) {
  if (!items || !items.length) {
    return optional
      ? '<span class="pill" data-tone="muted">No key needed</span>'
      : '<span class="pill" data-tone="bad">Key needed</span>';
  }
  const set = items.filter((item) => item.set);
  if (set.length) {
    return `<span class="pill" data-tone="ok">Key set</span> <span class="muted small"><code>${esc(set.map((item) => item.name).join(', '))}</code></span>`;
  }
  if (optional) {
    return `<span class="pill" data-tone="muted">Key optional</span> <span class="muted small"><code>${esc(items.map((item) => item.name).join(', '))}</code></span>`;
  }
  return `<span class="pill" data-tone="bad">Key missing</span> <span class="muted small"><code>${esc(items.map((item) => item.name).join(', '))}</code></span>`;
}

function keyEntries(names, set) {
  const selected = new Set(set || []);
  return (names || []).map((name) => ({ name, set: selected.has(name) }));
}

function plannerSummary() {
  const planner = state.setup?.planner;
  if (!planner) return 'Unknown';
  if (planner.mode !== 'model') {
    return '<span class="muted">Deterministic plan (no model provider)</span>';
  }
  const ready = planner.ready
    ? '<span class="pill" data-tone="ok">Ready</span>'
    : '<span class="pill" data-tone="bad">Not ready</span>';
  return `<code>${esc(planner.provider)}</code> · <code>${esc(planner.model)}</code> ${ready}`;
}

function renderSetup() {
  const body = $('#setup-body');
  const setup = state.setup;
  if (!setup) {
    body.innerHTML = '<p class="muted">Setup is not loaded yet.</p>';
    return;
  }
  const planner = setup.planner || {};
  const parts = [];

  const planner_facts = [];
  if (planner.mode === 'model') {
    planner_facts.push(`<dt>Provider</dt><dd><code>${esc(planner.provider)}</code></dd>`);
    planner_facts.push(`<dt>Model</dt><dd><code>${esc(planner.model)}</code></dd>`);
    if (planner.base_url) {
      planner_facts.push(`<dt>Base URL</dt><dd><code>${esc(planner.base_url)}</code></dd>`);
    }
    planner_facts.push(
      `<dt>API key</dt><dd>${keyStatus(keyEntries(planner.key_vars, planner.key_set), planner.key_optional)}</dd>`
    );
    planner_facts.push(
      `<dt>Status</dt><dd>${
        planner.ready
          ? '<span class="pill" data-tone="ok">Ready</span>'
          : `<span class="pill" data-tone="bad">Not ready</span><br><span class="muted small">${esc(planner.error || '')}</span>`
      }</dd>`
    );
  } else {
    planner_facts.push(
      '<dt>Mode</dt><dd>Deterministic plan. No model API is used for planning.</dd>'
    );
    planner_facts.push(
      '<dt>Tip</dt><dd class="muted">Set <code>[boss]</code> <code>provider</code> and <code>model</code> in <code>veyqo.toml</code> to plan with a model.</dd>'
    );
  }
  parts.push(`<section class="setup-section" aria-label="Planner">
    <details class="setup-det" open>
      <summary><span class="setup-title">Planner</span>${plannerSummary()}</summary>
      <dl class="facts">${planner_facts.join('')}</dl>
    </details>
  </section>`);

  const providers = (setup.providers || [])
    .map((provider) => {
      const current = planner.mode === 'model' && planner.provider === provider.name;
      const entries = keyEntries(provider.key_vars, provider.key_set);
      const source = provider.source === 'config' ? '<span class="chip">veyqo.toml</span>' : '';
      return `<li class="setup-row">
        <span class="setup-row-main">
          <span class="team-name">${esc(provider.name)}${current ? ' <span class="pill" data-tone="active">current</span>' : ''}</span> ${source}<br>
          <span class="team-role">${esc(provider.kind)}${provider.base_url ? ` · <code>${esc(provider.base_url)}</code>` : ''}${provider.description ? ` · ${esc(provider.description)}` : ''}</span><br>
          ${keyStatus(entries, provider.key_optional)}
        </span>
      </li>`;
    })
    .join('');
  parts.push(`<section class="setup-section" aria-label="Model providers">
    <details class="setup-det">
      <summary><span class="setup-title">Model providers</span><span class="muted small">${(setup.providers || []).length} available</span></summary>
      <p class="muted small">Edit <code>veyqo.toml</code> to add <code>[providers.&lt;name&gt;]</code> for any OpenAI-compatible, Anthropic, or Gemini API. Set the key in the named environment variable.</p>
      <ul class="team">${providers}</ul>
    </details>
  </section>`);

  const adapters = (setup.adapters || [])
    .map(
      (adapter) => `<li>
        <span><span class="team-name">${esc(adapter.name)}</span><br><span class="team-role">${esc(adapter.kind)}${adapter.detail ? ` · ${esc(adapter.detail)}` : ''}</span></span>
        ${
          adapter.ready
            ? '<span class="pill" data-tone="ok">Ready</span>'
            : `<span class="pill" data-tone="bad">Not ready</span>`
        }
      </li>`
    )
    .join('');
  const adapterErrors = (setup.adapters || [])
    .filter((adapter) => adapter.error)
    .map(
      (adapter) => `<p class="setup-error"><strong>${esc(adapter.name)}:</strong> ${esc(adapter.error)}</p>`
    )
    .join('');
  parts.push(`<section class="setup-section" aria-label="Adapters">
    <details class="setup-det">
      <summary><span class="setup-title">Team adapters</span><span class="muted small">${(setup.adapters || []).length} in use</span></summary>
      <p class="muted small">An employee with <code>agent = "model"</code> uses the Boss model. Use <code>[adapters.&lt;name&gt;] provider</code> and <code>model</code> for a model-backed employee.</p>
      <ul class="team">${adapters}</ul>
      ${adapterErrors}
    </details>
  </section>`);

  const commands = setup.project?.verification_commands || [];
  parts.push(`<section class="setup-section" aria-label="Verification">
    <details class="setup-det">
      <summary><span class="setup-title">Verification</span><span class="muted small">${commands.length ? `${commands.length} command(s)` : 'none configured'}</span></summary>
      ${commands.length ? `<ul class="setup-commands">${commands.map((command) => `<li><code>${esc(command)}</code></li>`).join('')}</ul>` : '<p class="muted small">Add <code>[verification] commands</code> in <code>veyqo.toml</code> so the harness can check results.</p>'}
    </details>
  </section>`);

  body.innerHTML = parts.join('');
}

async function openSetup() {
  const dialog = $('#setup-dialog');
  const result = $('#setup-test-result');
  result.textContent = '';
  result.dataset.tone = '';
  $('#setup-body').innerHTML = '<p class="muted">Loading setup…</p>';
  dialog.showModal();
  try {
    await loadSetup();
  } catch (error) {
    if (!(error instanceof ApiError && error.status === 401)) {
      $('#setup-body').innerHTML = `<p class="setup-error">${esc(error.message || 'Could not load setup.')}</p>`;
    }
    return;
  }
  renderSetup();
}

async function testModel() {
  const button = $('#setup-test-btn');
  const result = $('#setup-test-result');
  if (button.disabled) return;
  button.disabled = true;
  button.textContent = 'Testing…';
  result.textContent = 'Contacting the model provider…';
  result.dataset.tone = '';
  try {
    const data = await api('/setup/test-model', {
      method: 'POST',
      body: JSON.stringify({}),
    });
    const reply = data.reply ? `“${data.reply}”` : 'no text';
    result.textContent = `✓ ${data.provider} / ${data.model} replied in ${data.latency_ms} ms: ${reply}`;
    result.dataset.tone = 'ok';
  } catch (error) {
    if (!(error instanceof ApiError && error.status === 401)) {
      result.textContent = `✗ ${error.message || 'Model test failed.'}`;
      result.dataset.tone = 'bad';
    }
  } finally {
    button.disabled = false;
    button.textContent = 'Test model';
  }
}

async function loadRuns() {
  const data = await api('/runs');
  state.runs = data.runs || [];
  renderRuns();
}

async function loadRunDetail() {
  const id = state.selectedId;
  if (!id) return;
  const data = await api(`/runs/${encodeURIComponent(id)}`);
  if (state.selectedId !== id) return;
  state.detail = data;
  renderMain();
}

async function loadEvents() {
  const id = state.selectedId;
  if (!id) {
    state.events = [];
    state.eventIds = new Set();
    return;
  }
  const data = await api(`/events?run_id=${encodeURIComponent(id)}`);
  if (state.selectedId !== id) return;
  state.events = data.events || [];
  state.eventIds = new Set(state.events.map((event) => event.id));
}

function scheduleDetail() {
  window.clearTimeout(state.detailTimer);
  state.detailTimer = window.setTimeout(() => {
    loadRunDetail().catch(() => {});
  }, 250);
}

function scheduleRuns() {
  window.clearTimeout(state.runsTimer);
  state.runsTimer = window.setTimeout(() => {
    loadRuns().catch(() => {});
  }, 450);
}

async function refreshAfterChange() {
  try {
    await loadRuns();
    await loadRunDetail();
  } catch (error) {
    if (!(error instanceof ApiError && error.status === 401)) {
      toast(error.message, 'bad');
    }
  }
}

/* ---------- Live stream ---------- */

function setLive(live) {
  state.live = live;
  const element = $('#live-state');
  element.dataset.state = live ? 'on' : 'off';
  $('#live-label').textContent = live ? 'Live' : 'Reconnecting';
}

function closeStream() {
  if (state.stream) {
    state.stream.close();
    state.stream = null;
  }
  setLive(false);
}

function openStreamFor(id) {
  closeStream();
  const last = state.events.length ? state.events[state.events.length - 1].id : '';
  let url = `/api/v1/events/stream?run_id=${encodeURIComponent(id)}`;
  if (last) {
    url += `&after=${encodeURIComponent(last)}`;
  }
  const stream = new EventSource(url);
  stream.onopen = () => setLive(true);
  stream.onmessage = (message) => onStreamEvent(message.data);
  stream.onerror = () => setLive(false);
  state.stream = stream;
  $('#live-label').textContent = 'Connecting';
}

function onStreamEvent(payload) {
  let event;
  try {
    event = JSON.parse(payload);
  } catch {
    return;
  }
  if (event.run_id !== state.selectedId) {
    scheduleRuns();
    return;
  }
  if (!state.eventIds.has(event.id)) {
    state.eventIds.add(event.id);
    state.events.push(event);
    if (state.tab === 'events') {
      renderMain();
    }
  }
  scheduleDetail();
  scheduleRuns();
}

function startPolling() {
  stopPolling();
  state.pollTimer = window.setInterval(async () => {
    if (document.hidden || !state.loadedOnce) return;
    try {
      await loadRuns();
      if (!state.live && state.selectedId) {
        await loadRunDetail();
        await loadEvents();
        if (state.tab === 'events') renderMain();
      }
    } catch {
      /* 401 is handled by api() */
    }
  }, 12000);
}

function stopPolling() {
  if (state.pollTimer) {
    window.clearInterval(state.pollTimer);
    state.pollTimer = null;
  }
}

/* ---------- Run selection ---------- */

async function selectRun(id, options = {}) {
  if (!id) return;
  if (
    !options.force &&
    id === state.selectedId &&
    state.detail &&
    state.detail.run.id === id
  ) {
    await loadRunDetail().catch(() => {});
    return;
  }
  state.selectedId = id;
  storageSet('veyqo.selected', id);
  state.detail = null;
  state.events = [];
  state.eventIds = new Set();
  closeStream();
  renderRuns();
  renderMain();
  try {
    await loadRunDetail();
    await loadEvents();
    if (state.selectedId !== id) return;
    openStreamFor(id);
    renderMain();
  } catch (error) {
    if (!(error instanceof ApiError && error.status === 401)) {
      toast(error.message, 'bad');
    }
  }
}

/* ---------- Sidebar ---------- */

function renderRuns() {
  $('#runs-count').textContent = String(state.runs.length);
  const list = $('#runs-list');
  if (!state.runs.length) {
    list.innerHTML = '<p class="runs-empty">No runs yet.</p>';
    return;
  }
  list.innerHTML = state.runs
    .map(({ run, task_counts: counts }) => {
      const selected = run.id === state.selectedId;
      const waiting = counts.waiting
        ? ` · <span class="meta-warn">${counts.waiting} need${counts.waiting === 1 ? 's' : ''} you</span>`
        : '';
      const failed = counts.failed ? ` · ${counts.failed} failed` : '';
      return `<button type="button" class="run-card${selected ? ' is-selected' : ''}" data-run-id="${esc(run.id)}" aria-current="${selected ? 'true' : 'false'}">
        <span class="run-card-top">${pill(run.status)}<time class="run-card-time" datetime="${esc(run.created_at)}" title="${esc(fmtDate(run.created_at))}">${esc(timeAgo(run.created_at))}</time></span>
        <span class="run-card-objective">${esc(run.objective)}</span>
        <span class="run-card-meta">${counts.completed}/${counts.total} tasks done${waiting}${failed}</span>
      </button>`;
    })
    .join('');
}

/* ---------- Main view ---------- */

function renderMain() {
  const noRuns = state.loadedOnce && state.runs.length === 0;
  const hasDetail =
    Boolean(state.detail) && state.selectedId === state.detail.run.id;
  $('#empty-state').hidden = !noRuns;
  $('#main-loading').hidden = noRuns || hasDetail;
  $('#run-view').hidden = noRuns || !hasDetail;
  if (!hasDetail) {
    return;
  }
  renderRunHead();
  renderTabs();
  renderPanel();
}

function renderRunHead() {
  const { run, tasks } = state.detail;
  const active = !isTerminal(run.status);
  let actions = '';
  if (run.status === 'waiting_for_approval') {
    actions = '<span class="muted small">Waiting for your decision.</span>';
  } else if (active) {
    if (run.status === 'running') {
      actions += `<button type="button" class="btn btn-ghost btn-small" data-action="pause-run"${state.busy ? ' disabled' : ''}>Pause run</button>`;
    }
    if (run.status === 'paused' || run.status === 'created') {
      actions += `<button type="button" class="btn btn-ghost btn-small" data-action="resume-run"${state.busy ? ' disabled' : ''}>Resume run</button>`;
    }
    actions += `<button type="button" class="btn btn-ghost btn-small btn-danger-text" data-action="cancel-run"${state.busy ? ' disabled' : ''}>Cancel run</button>`;
  }
  const meta = [];
  meta.push(`<span><strong>Created</strong> ${esc(fmtDate(run.created_at))}</span>`);
  if (run.started_at) {
    meta.push(`<span><strong>Started</strong> ${esc(fmtDate(run.started_at))}</span>`);
  }
  if (run.finished_at) {
    meta.push(`<span><strong>Finished</strong> ${esc(fmtDate(run.finished_at))}</span>`);
  }
  if (tasks.length) {
    meta.push(`<span><strong>Tasks</strong> ${tasks.length}</span>`);
  }
  $('#run-head').innerHTML = `<header class="run-head">
    <div class="run-head-top">${pill(run.status)}<span class="run-id mono" title="Run ID">${esc(run.id)}</span></div>
    <div class="run-head-row">
      <h1 class="run-objective">${esc(run.objective)}</h1>
      <div class="run-actions">${actions}</div>
    </div>
    <div class="run-meta">${meta.join('')}</div>
  </header>`;
}

function renderTabs() {
  const { tasks } = state.detail;
  const tabs = [
    ['overview', 'Overview', ''],
    ['tasks', 'Tasks', tasks.length ? String(tasks.length) : ''],
    ['events', 'Events', state.events.length ? String(state.events.length) : ''],
    ['report', 'Report', ''],
  ];
  $('#tabs').innerHTML = tabs
    .map(
      ([id, label, count]) =>
        `<button type="button" class="tab" role="tab" id="tab-${id}" data-tab="${id}" aria-selected="${state.tab === id}" aria-controls="panel">${label}${count ? `<span class="tab-count">${count}</span>` : ''}</button>`
    )
    .join('');
}

function renderPanel() {
  const panel = $('#panel');
  const stick =
    state.tab === 'events' &&
    window.innerHeight + window.scrollY >= document.body.scrollHeight - 160;
  switch (state.tab) {
    case 'tasks':
      panel.innerHTML = renderTasks(state.detail);
      break;
    case 'events':
      panel.innerHTML = renderEvents();
      break;
    case 'report':
      panel.innerHTML = renderReport(state.detail);
      break;
    default:
      panel.innerHTML = renderOverview(state.detail);
  }
  if (stick) {
    window.scrollTo(0, document.body.scrollHeight);
  }
}

function renderOverview(detail) {
  const { run, tasks } = detail;
  const pending = tasks.filter(
    (task) => task.status === 'waiting_for_approval' && !task.approved
  );
  const count = (statuses) =>
    tasks.filter((task) => statuses.includes(task.status)).length;
  const done = count(['completed']);
  const failed = count(['failed']);
  const running = count(['running', 'retrying']);
  const queued = count(['created', 'queued']);
  const waiting = count(['waiting_for_approval']);
  const cancelled = count(['cancelled']);
  const total = tasks.length;
  const denominator = total || 1;
  const segment = (amount, tone) =>
    amount
      ? `<span class="seg-${tone}" style="width:${((amount / denominator) * 100).toFixed(2)}%"></span>`
      : '';

  const parts = [];
  if (pending.length) {
    parts.push(pending.map(approvalCard).join(''));
  }
  if (run.error) {
    parts.push(`<div class="alert" role="alert"><strong>Run stopped</strong><span>${esc(run.error)}</span></div>`);
  }

  const progress = total
    ? `<div class="progress" role="img" aria-label="${done} of ${total} tasks completed">
        ${segment(done, 'ok')}${segment(failed, 'bad')}${segment(waiting, 'warn')}${segment(running, 'active')}${segment(queued, 'muted')}${segment(cancelled, 'muted')}
      </div>`
    : '<div class="progress"><span class="progress-empty"></span></div>';

  const stats = [
    ['ok', done, 'done'],
    ['bad', failed, 'failed'],
    ['warn', waiting, 'waiting'],
    ['active', running, 'running'],
  ]
    .map(
      ([tone, amount, label]) =>
        `<span class="stat" data-tone="${tone}"><span class="stat-num">${amount}</span><span class="stat-label">${label}</span></span>`
    )
    .join('');

  parts.push(`<section class="card" aria-label="Progress">
    <div class="card-head"><h2>Progress</h2><span class="muted small">${done}/${total} tasks done</span></div>
    ${progress}
    <div class="stats">${stats}${queued ? `<span class="stat"><span class="stat-num">${queued}</span><span class="stat-label">queued</span></span>` : ''}${cancelled ? `<span class="stat"><span class="stat-num">${cancelled}</span><span class="stat-label">cancelled</span></span>` : ''}</div>
    <dl class="facts">
      <dt>Boss</dt><dd>${esc(state.project?.boss || 'boss')}</dd>
      <dt>Planner</dt><dd>${plannerSummary()}</dd>
      <dt>Workspace</dt><dd><code>${esc(state.project?.workspace || './workspace')}</code></dd>
      <dt>Verification</dt><dd>${verificationText()}</dd>
    </dl>
  </section>`);

  parts.push(`<div class="grid-2">
    <section class="card" aria-label="Team">
      <div class="card-head"><h2>Team</h2><span class="muted small">${state.employees.length} configured</span></div>
      ${renderTeam()}
    </section>
    <section class="card" aria-label="Run details">
      <div class="card-head"><h2>Run details</h2></div>
      <dl class="facts">
        <dt>Run ID</dt><dd><code>${esc(run.id)}</code></dd>
        <dt>Created</dt><dd>${esc(fmtDate(run.created_at))}</dd>
        <dt>Started</dt><dd>${esc(fmtDate(run.started_at))}</dd>
        <dt>Finished</dt><dd>${esc(fmtDate(run.finished_at))}</dd>
        <dt>Status</dt><dd>${esc(STATUS_LABEL[run.status] || run.status)}</dd>
      </dl>
    </section>
  </div>`);

  return parts.join('');
}

function verificationText() {
  const commands = state.project?.verification_commands || [];
  if (!commands.length) {
    return '<span class="muted">No checks configured</span>';
  }
  return commands.map((command) => `<code>${esc(command)}</code>`).join('<br>');
}

function renderTeam() {
  if (!state.employees.length) {
    return '<p class="muted small">No employees in the config file.</p>';
  }
  return `<ul class="team">${state.employees
    .map((employee) => {
      const tone = AVAILABILITY_TONE[employee.availability] || 'neutral';
      const label = AVAILABILITY_LABEL[employee.availability] || employee.availability;
      const roles = (employee.roles || []).join(', ');
      return `<li>
        <span><span class="team-name">${esc(employee.name || employee.id)}</span><br><span class="team-role">${esc(roles)} · ${esc(employee.adapter)}</span></span>
        <span class="pill" data-tone="${tone}">${esc(label)}</span>
      </li>`;
    })
    .join('')}</ul>`;
}

function approvalCard(task) {
  return `<div class="attention" role="group" aria-label="Needs approval">
    <span class="attention-mark" aria-hidden="true">!</span>
    <div class="attention-body">
      <p class="eyebrow">Needs your approval</p>
      <h3>${esc(task.title)}</h3>
      ${task.description ? `<p class="muted small">${esc(task.description)}</p>` : ''}
      <div class="attention-actions">
        <button type="button" class="btn btn-ok btn-small" data-action="approve" data-task-id="${esc(task.id)}"${state.busy ? ' disabled' : ''}>Approve</button>
        <button type="button" class="btn btn-ghost btn-small btn-danger-text" data-action="reject" data-task-id="${esc(task.id)}"${state.busy ? ' disabled' : ''}>Reject</button>
      </div>
    </div>
  </div>`;
}

function renderTasks(detail) {
  const { tasks } = detail;
  if (!tasks.length) {
    if (isTerminal(detail.run.status)) {
      return '<p class="panel-empty">This run has no tasks.</p>';
    }
    return '<p class="panel-empty">No tasks yet. The Boss adds tasks when it plans the run.</p>';
  }
  return `<div class="task-list">${tasks.map(taskCard).join('')}</div>`;
}

function taskCard(task) {
  const tone = STATUS_TONE[task.status] || 'neutral';
  const waiting = task.status === 'waiting_for_approval' && !task.approved;
  const tags = [];
  if (task.assigned_employee_id) {
    tags.push(`<span class="chip">Employee ${esc(task.assigned_employee_id)}</span>`);
  }
  if (task.requires_approval) {
    tags.push(`<span class="chip">${task.approved ? 'Approved' : 'Needs approval'}</span>`);
  }
  if (task.retry_count) {
    tags.push(`<span class="chip">Attempts ${task.retry_count}/${task.max_retries + 1}</span>`);
  }
  if (task.required_capabilities?.length) {
    tags.push(`<span class="chip">${esc(task.required_capabilities.join(', '))}</span>`);
  }

  const evidence = [];
  if (task.agent_reported_result) {
    evidence.push(`<div><dt>Agent claim</dt><dd>${esc(task.agent_reported_result)}</dd></div>`);
  }
  if (task.harness_observed_result) {
    evidence.push(`<div><dt>Harness observed</dt><dd>${esc(task.harness_observed_result)}</dd></div>`);
  }
  if (task.verification_evidence?.length) {
    evidence.push(`<div><dt>Verification evidence</dt><dd><ul>${task.verification_evidence
      .map((line) => `<li>${esc(line)}</li>`)
      .join('')}</ul></dd></div>`);
  }

  return `<article class="task-card" data-tone="${tone}">
    <div class="task-head">
      ${pill(task.status)}
      <h3>${esc(task.title)}</h3>
      <span class="task-id mono" title="Task ID">${esc(shortId(task.id))}</span>
    </div>
    ${task.description ? `<p class="task-desc">${esc(task.description)}</p>` : ''}
    ${tags.length ? `<div class="task-tags">${tags.join('')}</div>` : ''}
    ${task.error ? `<p class="task-error"><strong>Error:</strong> ${esc(task.error)}</p>` : ''}
    ${evidence.length ? `<dl class="evidence">${evidence.join('')}</dl>` : ''}
    ${
      waiting
        ? `<div class="task-actions">
            <button type="button" class="btn btn-ok btn-small" data-action="approve" data-task-id="${esc(task.id)}"${state.busy ? ' disabled' : ''}>Approve</button>
            <button type="button" class="btn btn-ghost btn-small btn-danger-text" data-action="reject" data-task-id="${esc(task.id)}"${state.busy ? ' disabled' : ''}>Reject</button>
          </div>`
        : ''
    }
  </article>`;
}

function eventTone(kind) {
  if (kind.includes('failed') || kind.includes('rejected') || kind.includes('cancelled')) {
    return 'bad';
  }
  if (kind.includes('completed') || kind === 'approval_approved') return 'ok';
  if (kind.includes('approval') || kind.includes('waiting')) return 'warn';
  if (kind.startsWith('run_')) return 'accent';
  if (kind.startsWith('agent_') || kind.startsWith('task_')) return 'active';
  return 'neutral';
}

function renderEventData(event) {
  const data = event.data;
  if (data == null) return '';
  if (typeof data === 'string') return esc(data);
  if (typeof data !== 'object') return esc(String(data));
  if (event.kind === 'agent_output' && typeof data.line === 'string') {
    const stream = data.stream ? `<span class="event-field"><span class="event-key">stream</span> ${esc(data.stream)}</span>` : '';
    return `${stream}<code class="event-line">${esc(data.line)}</code>`;
  }
  return Object.entries(data)
    .map(([key, value]) => {
      const text =
        value !== null && typeof value === 'object' ? JSON.stringify(value) : String(value);
      return `<span class="event-field"><span class="event-key">${esc(key)}</span> ${esc(text)}</span>`;
    })
    .join('');
}

function renderEvents() {
  if (!state.events.length) {
    return '<p class="panel-empty">No events yet. Activity appears here as it happens.</p>';
  }
  return `<ol class="timeline">${state.events
    .map(
      (event) => `<li class="event" data-tone="${eventTone(event.kind)}">
        <span class="event-dot" aria-hidden="true"></span>
        <div class="event-head">
          <time class="event-time" datetime="${esc(event.created_at)}" title="${esc(fmtDate(event.created_at))}">${esc(clockTime(event.created_at))}</time>
          <span class="event-kind mono">${esc(event.kind)}</span>
          ${event.task_id ? `<span class="event-task mono">task ${esc(shortId(event.task_id))}</span>` : ''}
        </div>
        ${event.data != null ? `<div class="event-data">${renderEventData(event)}</div>` : ''}
      </li>`
    )
    .join('')}</ol>`;
}

function renderReport(detail) {
  return `<div class="card-head" style="margin-bottom:0">
      <h2>Execution report</h2>
      <button type="button" class="btn btn-ghost btn-small" data-action="copy-report">Copy report</button>
    </div>
    <pre class="report">${esc(detail.report)}</pre>`;
}

/* ---------- Actions ---------- */

function findTask(taskId) {
  return (state.detail?.tasks || []).find((task) => task.id === taskId);
}

async function decide(taskId, decision) {
  if (state.busy) return;
  const task = findTask(taskId);
  const title = task?.title || 'this task';
  if (decision === 'reject') {
    const confirmed = await askConfirm({
      title: `Reject "${title}"?`,
      body: 'The task fails and the run stops. This cannot be undone.',
      action: 'Reject task',
      danger: true,
    });
    if (!confirmed) return;
  }
  state.busy = true;
  renderMain();
  try {
    await api(`/approvals/${encodeURIComponent(taskId)}/decision`, {
      method: 'POST',
      body: JSON.stringify({ decision }),
    });
    toast(decision === 'approve' ? 'Approved. The run continues.' : 'Rejected. The run has stopped.');
  } catch (error) {
    if (!(error instanceof ApiError && error.status === 401)) {
      toast(error.message, 'bad');
    }
  } finally {
    state.busy = false;
    await refreshAfterChange();
  }
}

async function cancelRun() {
  const run = state.detail?.run;
  if (!run || state.busy) return;
  const confirmed = await askConfirm({
    title: 'Cancel this run?',
    body: 'Unfinished tasks are cancelled. This cannot be undone.',
    action: 'Cancel run',
    danger: true,
  });
  if (!confirmed) return;
  state.busy = true;
  renderMain();
  try {
    await api(`/runs/${encodeURIComponent(run.id)}/cancel`, { method: 'POST' });
    toast('Run cancelled.');
  } catch (error) {
    if (!(error instanceof ApiError && error.status === 401)) {
      toast(error.message, 'bad');
    }
  } finally {
    state.busy = false;
    await refreshAfterChange();
  }
}

async function pauseRun() {
  const run = state.detail?.run;
  if (!run || state.busy) return;
  state.busy = true;
  renderMain();
  try {
    await api(`/runs/${encodeURIComponent(run.id)}/pause`, { method: 'POST' });
    toast('Run paused. It stops at the next step.');
  } catch (error) {
    if (!(error instanceof ApiError && error.status === 401)) {
      toast(error.message, 'bad');
    }
  } finally {
    state.busy = false;
    await refreshAfterChange();
  }
}

async function resumeRun() {
  const run = state.detail?.run;
  if (!run || state.busy) return;
  state.busy = true;
  renderMain();
  try {
    await api(`/runs/${encodeURIComponent(run.id)}/resume`, { method: 'POST' });
    toast('Run resumed.');
  } catch (error) {
    if (!(error instanceof ApiError && error.status === 401)) {
      toast(error.message, 'bad');
    }
  } finally {
    state.busy = false;
    await refreshAfterChange();
  }
}

function askConfirm({ title, body, action, danger }) {
  return new Promise((resolve) => {
    const dialog = $('#confirm-dialog');
    $('#confirm-title').textContent = title;
    $('#confirm-body').textContent = body;
    const button = $('#confirm-action');
    button.textContent = action;
    button.className = `btn ${danger ? 'btn-danger' : 'btn-primary'}`;
    const finish = (result) => {
      button.onclick = null;
      dialog.onclose = null;
      resolve(result);
    };
    button.onclick = () => {
      dialog.close();
      finish(true);
    };
    dialog.onclose = () => finish(false);
    dialog.showModal();
  });
}

function openRunDialog() {
  const dialog = $('#run-dialog');
  const error = $('#run-error');
  error.hidden = true;
  error.textContent = '';
  $('#objective-input').value = '';
  $('#run-submit').disabled = false;
  $('#run-submit').textContent = 'Start run';
  dialog.showModal();
  window.setTimeout(() => $('#objective-input').focus(), 0);
}

async function submitRun(event) {
  event.preventDefault();
  const input = $('#objective-input');
  const objective = input.value.trim();
  const error = $('#run-error');
  if (!objective) {
    error.textContent = 'Write an objective first.';
    error.hidden = false;
    input.focus();
    return;
  }
  const button = $('#run-submit');
  button.disabled = true;
  button.textContent = 'Starting…';
  error.hidden = true;
  try {
    const data = await api('/runs', {
      method: 'POST',
      body: JSON.stringify({ objective }),
    });
    $('#run-dialog').close();
    toast('Run started.');
    state.tab = 'overview';
    storageSet('veyqo.tab', state.tab);
    await loadRuns();
    await selectRun(data.run.id);
  } catch (failure) {
    if (!(failure instanceof ApiError && failure.status === 401)) {
      error.textContent = failure.message || 'Could not start the run.';
      error.hidden = false;
    }
  } finally {
    button.disabled = false;
    button.textContent = 'Start run';
  }
}

/* ---------- Events wiring ---------- */

async function onPanelClick(event) {
  const button = event.target.closest('[data-action]');
  if (!button) return;
  const action = button.dataset.action;
  if (action === 'approve') {
    await decide(button.dataset.taskId, 'approve');
  } else if (action === 'reject') {
    await decide(button.dataset.taskId, 'reject');
  } else if (action === 'cancel-run') {
    await cancelRun();
  } else if (action === 'pause-run') {
    await pauseRun();
  } else if (action === 'resume-run') {
    await resumeRun();
  } else if (action === 'copy-report') {
    try {
      await navigator.clipboard.writeText(state.detail?.report || '');
      toast('Report copied.');
    } catch {
      toast('Could not copy the report.', 'bad');
    }
  }
}

function wireEvents() {
  $('#login-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    const input = $('#token-input');
    const token = input.value.trim();
    const error = $('#login-error');
    if (!token) {
      error.textContent = 'Paste the access token first.';
      error.hidden = false;
      return;
    }
    const button = $('#login-submit');
    button.disabled = true;
    button.textContent = 'Signing in…';
    error.hidden = true;
    try {
      await api('/auth/session', {
        method: 'POST',
        body: JSON.stringify({ token }),
        skipAuth: true,
      });
      state.loadedOnce = false;
      await enterApp();
    } catch (failure) {
      error.textContent = failure.message || 'Sign in failed.';
      error.hidden = false;
      button.disabled = false;
      button.textContent = 'Sign in';
      input.select();
    }
  });

  $('#signout-btn').addEventListener('click', async () => {
    try {
      await api('/auth/session', { method: 'DELETE', skipAuth: true });
    } catch {
      /* sign out locally even when the server is gone */
    }
    showLogin();
  });

  $('#refresh-btn').addEventListener('click', async () => {
    try {
      await loadRuns();
      if (state.selectedId) {
        await loadRunDetail();
        await loadEvents();
      }
      if (state.tab === 'events') renderMain();
      toast('Refreshed.');
    } catch (error) {
      if (!(error instanceof ApiError && error.status === 401)) {
        toast(error.message, 'bad');
      }
    }
  });

  $('#setup-btn').addEventListener('click', openSetup);
  $('#setup-test-btn').addEventListener('click', testModel);
  $('#new-run-btn').addEventListener('click', openRunDialog);
  $('#empty-state').addEventListener('click', (event) => {
    if (event.target.closest('[data-action="new-run"]')) openRunDialog();
  });
  $('#run-form').addEventListener('submit', submitRun);

  $('#runs-list').addEventListener('click', (event) => {
    const card = event.target.closest('[data-run-id]');
    if (card) selectRun(card.dataset.runId);
  });

  $('#tabs').addEventListener('click', (event) => {
    const tab = event.target.closest('[data-tab]');
    if (!tab) return;
    state.tab = tab.dataset.tab;
    storageSet('veyqo.tab', state.tab);
    renderTabs();
    renderPanel();
    if (state.tab === 'events') {
      window.scrollTo(0, document.body.scrollHeight);
    }
  });

  $('#panel').addEventListener('click', onPanelClick);

  document.addEventListener('click', (event) => {
    const closer = event.target.closest('[data-close]');
    if (closer) {
      document.getElementById(closer.dataset.close)?.close();
    }
  });

  $('#run-dialog').addEventListener('keydown', (event) => {
    if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      submitRun(event);
    }
  });

  document.addEventListener('visibilitychange', () => {
    if (!document.hidden && state.loadedOnce) {
      loadRuns().catch(() => {});
      if (state.selectedId) {
        loadRunDetail().catch(() => {});
      }
    }
  });
}

/* ---------- Start ---------- */

if ('serviceWorker' in navigator) {
  window.addEventListener('load', () => {
    navigator.serviceWorker.register('/sw.js').catch(() => {
      /* the dashboard works without offline caching */
    });
  });
}

if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', () => {
    wireEvents();
    boot();
  });
} else {
  wireEvents();
  boot();
}
