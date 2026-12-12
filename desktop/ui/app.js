'use strict';

// Unlost UI. Talks to the Rust backend through Tauri commands (see desktop/src/main.rs).
// All file names are inserted with textContent, never as HTML.

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

/* ----------------------------------------------------------------------------
 * Small helpers
 * ------------------------------------------------------------------------- */

const $ = (selector, root = document) => root.querySelector(selector);
const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];

/** Creates an element. Props: class, text, title, on* handlers, data-*, aria-*, other attributes. */
function h(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(props)) {
    if (value == null || value === false) continue;
    if (key === 'class') node.className = value;
    else if (key === 'text') node.textContent = value;
    else if (key.startsWith('on')) node.addEventListener(key.slice(2), value);
    else node.setAttribute(key, value === true ? '' : value);
  }
  for (const child of children.flat()) {
    if (child == null || child === false) continue;
    node.append(child instanceof Node ? child : String(child));
  }
  return node;
}

const ICONS = {
  folder: '<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>',
  file: '<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/>',
  drive: '<rect x="3" y="13" width="18" height="7" rx="2"/><path d="M5 13 7.5 5h9L19 13"/><path d="M7 16.5h.01"/>',
  check: '<path d="M20 6 9 17l-5-5"/>',
  alert: '<path d="M12 8v5"/><path d="M12 16.5h.01"/><path d="M10.3 3.9 2.4 17.5A2 2 0 0 0 4.1 20.5h15.8a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z"/>',
  x: '<path d="M18 6 6 18M6 6l12 12"/>',
  reveal: '<path d="M14 3h7v7"/><path d="M10 14 21 3"/><path d="M19 14v5a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2h5"/>',
  copy: '<rect x="9" y="9" width="12" height="12" rx="2"/><path d="M5 15H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v1"/>',
  download: '<path d="M12 3v12"/><path d="m7 10 5 5 5-5"/><path d="M5 21h14"/>',
  refresh: '<path d="M21 12a9 9 0 1 1-3-6.7L21 8"/><path d="M21 3v5h-5"/>',
};

function icon(name) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('aria-hidden', 'true');
  svg.innerHTML = ICONS[name]; // static markup from the table above
  return svg;
}

const fmtCount = (n) => Number(n || 0).toLocaleString();
const plural = (n, one, many = `${one}s`) => `${fmtCount(n)} ${n === 1 ? one : many}`;

function fmtBytes(n) {
  if (n == null) return '—';
  if (n < 1024) return `${n} B`;
  const units = ['KB', 'MB', 'GB', 'TB', 'PB'];
  let value = n;
  let unit = -1;
  do { value /= 1024; unit += 1; } while (value >= 1024 && unit < units.length - 1);
  return `${value.toFixed(value < 10 ? 2 : 1)} ${units[unit]}`;
}

function fmtDuration(seconds) {
  if (!Number.isFinite(seconds)) return '';
  const s = Math.max(0, Math.round(seconds));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m ${String(s % 60).padStart(2, '0')}s`;
  return `${Math.floor(m / 60)}h ${String(m % 60).padStart(2, '0')}m`;
}

function baseName(path) {
  const trimmed = String(path).replace(/[\\/]+$/, '');
  const parts = trimmed.split(/[\\/]/);
  return parts[parts.length - 1] || trimmed || path;
}

function dirName(path) {
  const i = Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\'));
  return i > 0 ? path.slice(0, i) : path;
}

function today() {
  const d = new Date();
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}

const samePath = (a, b) => a.replace(/[\\/]+$/, '').toLowerCase() === b.replace(/[\\/]+$/, '').toLowerCase();
const isCancelled = (err) => String(err) === 'cancelled';
const ALGORITHMS = { blake3: 'BLAKE3', sha256: 'SHA-256' };

const STATUS = {
  missing: { label: 'Missing', tone: 'bad', help: 'In the originals but not in this backup.' },
  corrupted: { label: 'Corrupted', tone: 'bad', help: 'Same name and size, but the contents differ.' },
  sizeMismatch: { label: 'Size differs', tone: 'bad', help: 'The copy has a different size; often an interrupted copy.' },
  unreadable: { label: 'Unreadable', tone: 'warn', help: 'Could not be read, so it could not be checked.' },
  extra: { label: 'Only in backup', tone: 'info', help: 'In this backup but not in the originals. Not a problem by itself.' },
  match: { label: 'OK', tone: 'ok', help: '' },
};
const isProblem = (status) => status !== 'match' && status !== 'extra';

const PRESETS = {
  raw: 'cr2, cr3, crw, nef, nrw, arw, srf, sr2, raf, orf, rw2, pef, dng, srw, 3fr, iiq, x3f, rwl, erf, mef, mos',
  rawjpeg: 'cr2, cr3, crw, nef, nrw, arw, srf, sr2, raf, orf, rw2, pef, dng, srw, 3fr, iiq, x3f, rwl, erf, mef, mos, jpg, jpeg, heic, heif, hif',
  video: 'mp4, mov, mts, m2ts, avi, mxf, braw, r3d, crm, insv, lrv',
  '': '',
};

/* ----------------------------------------------------------------------------
 * State
 * ------------------------------------------------------------------------- */

const SETTINGS_KEY = 'unlost.settings.v1';
const SETTINGS_DEFAULTS = {
  mode: 'hash',
  algorithm: 'blake3',
  fingerprintAlgorithm: 'blake3',
  ignore: null, // null = the backend's defaults
  onlyExtensions: '',
  ignoreCase: false,
  normalizeUnicode: true,
  parallelFiles: 1,
  sourceKind: 'folder',
  source: '',
  backups: [],
  fingerprintFolder: '',
};

function loadSettings() {
  try {
    return { ...SETTINGS_DEFAULTS, ...JSON.parse(localStorage.getItem(SETTINGS_KEY) || '{}') };
  } catch {
    return { ...SETTINGS_DEFAULTS };
  }
}

const settings = loadSettings();
function saveSettings() {
  if (state.checkInputs && state.checkInputs !== JSON.stringify(checkRequest())) {
    clearCheck();
  }
  if (state.fingerprintInputs && state.fingerprintInputs !== JSON.stringify(fingerprintRequest())) {
    state.fingerprintInputs = null;
    $('#fp-result').replaceChildren();
  }
  try {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(settings));
  } catch {
    // Storage unavailable: settings simply aren't remembered.
  }
}

const state = {
  defaults: { version: '', ignore: [] },
  pathKinds: new Map(), // path -> 'folder' | 'file' | 'missing'
  checkInputs: null,
  fingerprintInputs: null,
  report: null,
  reportStale: false,
  activeDest: 0,
  filter: 'problems',
  search: '',
  limit: 500,
  busy: false,
  job: { stage: '', samples: [] },
};

function filterOptions() {
  return {
    ignore: settings.ignore ?? state.defaults.ignore,
    onlyExtensions: settings.onlyExtensions.split(/[\s,;]+/).filter(Boolean),
  };
}

function checkRequest() {
  return {
    source: { kind: settings.sourceKind, path: settings.source },
    destinations: settings.backups.slice(),
    options: {
      mode: settings.mode,
      algorithm: settings.algorithm,
      filter: filterOptions(),
      matching: { ignoreCase: settings.ignoreCase, normalizeUnicode: settings.normalizeUnicode },
      parallelFiles: Number(settings.parallelFiles) || 1,
    },
  };
}

function fingerprintRequest() {
  return {
    folder: settings.fingerprintFolder,
    algorithm: settings.fingerprintAlgorithm,
    filter: filterOptions(),
    parallelFiles: Number(settings.parallelFiles) || 1,
  };
}

/* ----------------------------------------------------------------------------
 * Toasts and modals
 * ------------------------------------------------------------------------- */

function toast(message, tone = 'info', { action, onAction, timeout = 6000 } = {}) {
  const close = () => node.remove();
  const node = h('div', { class: `toast ${tone}`, role: 'status' },
    h('span', { class: 'msg', text: message }),
    action && h('button', { class: 'link', text: action, onclick: () => { close(); onAction(); } }),
    h('button', { class: 'icon-btn', title: 'Dismiss', onclick: close }, icon('x')));
  $('#toasts').append(node);
  if (timeout) setTimeout(close, timeout);
}

const showError = (err) => toast(String(err), 'bad', { timeout: 12000 });

/** Shows a modal; resolves with the value of the clicked action (or null when dismissed). */
function modal({ title, body = [], actions = [{ label: 'Close', value: null }] }) {
  const dialog = $('#modal');
  return new Promise((resolve) => {
    const finish = (value) => { dialog.close(); resolve(value); };
    dialog.replaceChildren(
      h('div', { class: 'modal-body' }, h('h2', { text: title }), body),
      h('div', { class: 'modal-actions' }, actions.map((a) =>
        h('button', { class: `btn ${a.primary ? 'primary' : ''}`, text: a.label, onclick: () => finish(a.value) }))),
    );
    dialog.onclose = () => resolve(null);
    dialog.showModal();
    $('.modal-actions .primary', dialog)?.focus();
  });
}

/* ----------------------------------------------------------------------------
 * Background jobs and the progress bar
 * ------------------------------------------------------------------------- */

function beginJob(stage) {
  state.busy = true;
  state.job = { stage: '', samples: [] };
  document.body.classList.add('busy');
  $('#jobbar').hidden = false;
  $('#job-cancel').disabled = false;
  renderProgress({ stage, current: '', filesDone: 0, filesTotal: 0, bytesDone: 0, bytesTotal: 0 });
}

function endJob() {
  state.busy = false;
  document.body.classList.remove('busy');
  $('#jobbar').hidden = true;
}

function renderProgress(p) {
  $('#job-stage').textContent = p.stage || 'Working…';
  $('#job-current').replaceChildren(h('bdi', { dir: 'ltr', text: p.current || '' }));
  const fill = $('#job-fill');
  const meter = fill.parentElement;
  let numbers = '';
  if (p.bytesTotal > 0) {
    meter.classList.remove('indeterminate');
    const fraction = Math.min(1, p.bytesDone / p.bytesTotal);
    fill.style.width = `${(fraction * 100).toFixed(1)}%`;

    if (state.job.stage !== p.stage) state.job = { stage: p.stage, samples: [] };
    const now = performance.now();
    const samples = state.job.samples;
    samples.push([now, p.bytesDone]);
    while (samples.length > 2 && now - samples[0][0] > 5000) samples.shift();
    const [t0, b0] = samples[0];
    const speed = now - t0 > 800 ? (p.bytesDone - b0) / ((now - t0) / 1000) : 0;
    const left = speed > 0 ? (p.bytesTotal - p.bytesDone) / speed : NaN;

    numbers = `${Math.floor(fraction * 100)}% · ${fmtBytes(p.bytesDone)} of ${fmtBytes(p.bytesTotal)}`;
    if (p.filesTotal) numbers += ` · ${fmtCount(p.filesDone)} of ${plural(p.filesTotal, 'file')}`;
    if (speed > 0) numbers += ` · ${fmtBytes(speed)}/s`;
    if (left > 2) numbers += ` · about ${fmtDuration(left)} left`;
  } else {
    meter.classList.add('indeterminate');
    fill.style.width = '';
    if (p.filesDone) numbers = `${plural(p.filesDone, 'file')} found`;
  }
  $('#job-numbers').textContent = numbers;
}

/* ----------------------------------------------------------------------------
 * Paths: existence checks and pickers
 * ------------------------------------------------------------------------- */

async function refreshPathKinds() {
  const paths = [settings.source, ...settings.backups, settings.fingerprintFolder].filter(Boolean);
  await Promise.all(paths.map(async (path) => {
    try { state.pathKinds.set(path, await invoke('path_kind', { path })); } catch { /* ignore */ }
  }));
  renderSource();
  renderBackups();
  renderFingerprint();
}

function pathItem(path, { kind = 'folder', onRemove, onChange, removeLabel = 'Remove' }) {
  const found = state.pathKinds.get(path);
  const missing = found === 'missing';
  const name = baseName(path);
  return h('li', { class: `path-item ${missing ? 'missing' : ''}` },
    icon(kind === 'file' ? 'file' : /^[a-z]:\\?$/i.test(path) ? 'drive' : 'folder'),
    h('span', { class: 'path-text', title: path },
      h('span', { class: 'path-name', text: name }),
      h('span', { class: 'path-full' }, h('bdi', { dir: 'ltr', text: path })),
      missing && h('span', { class: 'path-warning', text: 'Not found. Is the drive connected?' })),
    onChange && h('button', { class: 'btn small', text: 'Change…', onclick: onChange, 'data-busy-disable': true }),
    h('button', { class: 'icon-btn', title: 'Show in file manager', onclick: () => reveal(path) }, icon('reveal')),
    onRemove && h('button', { class: 'icon-btn', title: removeLabel, onclick: onRemove, 'data-busy-disable': true }, icon('x')));
}

function emptyPicker(label, onClick, note) {
  return h('div', { class: 'path-empty' },
    h('button', { class: 'btn primary', onclick: onClick, 'data-busy-disable': true }, icon('folder'), label),
    h('span', { class: 'muted', text: note }));
}

async function reveal(root, rel = null) {
  try { await invoke('reveal', { root, rel }); } catch (err) { showError(err); }
}

async function chooseFolder(title) {
  try { return await invoke('pick_folder', { title }); } catch (err) { showError(err); return null; }
}

async function setSource(kind, path) {
  // A different memory card can be mounted at the same path.
  clearCheck();
  settings.sourceKind = kind;
  settings.source = path;
  saveSettings();
  state.pathKinds.set(path, kind === 'manifest' ? 'file' : 'folder');
  renderSource();
  renderRunState();
}

async function chooseSource() {
  let path;
  if (settings.sourceKind === 'manifest') {
    try {
      path = await invoke('pick_file', { title: 'Choose a fingerprint file', filterName: 'Unlost fingerprint', extensions: ['json'] });
    } catch (err) { showError(err); }
  } else {
    path = await chooseFolder('Choose the folder with your original files');
  }
  if (path) setSource(settings.sourceKind, path);
}

function addBackup(path) {
  if (!path) return;
  if (settings.sourceKind === 'folder' && settings.source && samePath(path, settings.source)) {
    toast('That is the originals folder. Choose the folder the files were copied to.', 'warn');
    return;
  }
  if (settings.backups.some((p) => samePath(p, path))) {
    toast('That backup folder is already in the list.', 'info');
    return;
  }
  settings.backups.push(path);
  saveSettings();
  state.pathKinds.set(path, 'folder');
  renderBackups();
  renderRunState();
}

/* ----------------------------------------------------------------------------
 * Verify page: setup
 * ------------------------------------------------------------------------- */

function renderSource() {
  const kind = settings.sourceKind;
  for (const button of $$('#source-kind button')) {
    button.setAttribute('aria-checked', String(button.dataset.kind === kind));
  }
  $('#source-hint').textContent = kind === 'manifest'
    ? 'A fingerprint saved earlier on the Fingerprint page. Lets you check a backup without the original files.'
    : 'The folder you copied from: a memory card, a camera import, a working drive.';
  const slot = $('#source-slot');
  if (settings.source) {
    slot.replaceChildren(h('ul', { class: 'path-list' }, pathItem(settings.source, {
      kind: kind === 'manifest' ? 'file' : 'folder',
      onChange: chooseSource,
      onRemove: () => setSource(kind, ''),
      removeLabel: 'Clear',
    })));
  } else {
    slot.replaceChildren(kind === 'manifest'
      ? emptyPicker('Choose fingerprint file…', chooseSource, 'or drop a .unlost.json file here')
      : emptyPicker('Choose folder…', chooseSource, 'or drop a folder or memory card here'));
  }
}

function renderBackups() {
  const list = $('#backup-list');
  list.replaceChildren(...settings.backups.map((path, i) => pathItem(path, {
    onRemove: () => {
      settings.backups.splice(i, 1);
      saveSettings();
      renderBackups();
      renderRunState();
    },
  })));
  if (!settings.backups.length) {
    list.append(h('li', { class: 'list-empty', text: 'No backup folders yet. Add one, or drop folders here.' }));
  }
  $('#backups-count').textContent = settings.backups.length > 1 ? `${settings.backups.length} backups` : '';
}

function renderModes() {
  for (const input of $$('input[name="mode"]')) input.checked = input.value === settings.mode;
  $('#algorithm').value = settings.algorithm;
}

function renderRunState() {
  const ready = settings.source && settings.backups.length;
  $('#verify-btn').disabled = !ready;
  $('#verify-btn').title = ready ? '' : 'Choose the originals and at least one backup first';

  const parts = [];
  const ignore = (settings.ignore ?? state.defaults.ignore).filter((line) => line.trim() && !line.trim().startsWith('#'));
  parts.push(ignore.length ? `Skipping ${plural(ignore.length, 'system-file pattern')}` : 'Comparing every file');
  const only = filterOptions().onlyExtensions;
  if (only.length) parts.push(`only ${only.length > 6 ? `${only.slice(0, 6).join(', ')}…` : only.join(', ')}`);
  if (settings.ignoreCase) parts.push('ignoring upper/lower case');
  if (Number(settings.parallelFiles) > 1) parts.push(`${settings.parallelFiles} files at a time`);
  const summary = $('#filter-summary');
  summary.replaceChildren(`${parts.join(' · ')}. `, h('button', { class: 'link', text: 'Change in Settings', onclick: () => showPage('settings') }));
}

function clearCheck() {
  state.checkInputs = null;
  state.report = null;
  state.reportStale = false;
  $('#results').hidden = true;
  $('#results').replaceChildren();
}

async function runVerify() {
  if (!settings.source || !settings.backups.length || state.busy) return;
  clearCheck();
  const request = checkRequest();
  state.checkInputs = JSON.stringify(request);
  beginJob('Starting…');
  try {
    const report = await invoke('run_verify', request);
    if (!state.checkInputs) {
      toast('Your selection changed during the check. Verify the new selection.', 'warn');
      return;
    }
    state.report = report;
    const firstBad = report.destinations.findIndex((d) => problemCount(d.summary) > 0);
    state.activeDest = Math.max(0, firstBad);
    state.filter = firstBad >= 0 ? 'problems' : 'all';
    state.search = '';
    state.limit = 500;
    renderResults();
    $('#results').scrollIntoView({ behavior: 'smooth', block: 'start' });
  } catch (err) {
    clearCheck();
    if (isCancelled(err)) toast('Verification cancelled.', 'info');
    else showError(err);
  } finally {
    endJob();
    refreshPathKinds();
  }
}

/* ----------------------------------------------------------------------------
 * Verify page: results
 * ------------------------------------------------------------------------- */

const problemCount = (s) => s.missing + s.corrupted + s.sizeMismatch + s.unreadable + s.scanIssues;

function renderResults() {
  const root = $('#results');
  const report = state.report;
  root.hidden = !report;
  if (!report) return;

  const quick = report.options.mode === 'quick';
  const algorithm = ALGORITHMS[report.options.algorithm] || report.options.algorithm;
  const backups = report.destinations.length;
  const problems = report.sourceIssues.length + report.destinations.reduce((sum, d) => sum + problemCount(d.summary), 0);
  const ok = problems === 0 && report.sourceFiles > 0;
  const seconds = (new Date(report.finishedAt) - new Date(report.startedAt)) / 1000;
  const fromManifest = report.source.kind === 'manifest';

  const subject = report.sourceFiles === 1 ? '1 file is' : `All ${plural(report.sourceFiles, 'file')} are`;
  const title = ok
    ? `${subject} ${quick ? 'present' : 'safely backed up'}${backups > 1 ? ` in all ${backups} backups` : ''}`
    : `${plural(problems, 'problem')} found`;
  const method = quick ? 'Quick check (names and sizes)' : `Full check with ${algorithm}`;
  const detail = [
    method,
    `${plural(report.sourceFiles, fromManifest ? 'file in the fingerprint' : 'original', fromManifest ? 'files in the fingerprint' : 'originals')} (${fmtBytes(report.sourceBytes)})`,
    `took ${fmtDuration(seconds) || '0s'}`,
    new Date(report.finishedAt).toLocaleString(),
  ].join(' · ');

  const children = [
    h('div', { class: `verdict ${ok ? 'ok' : 'bad'}` },
      h('div', { class: 'verdict-icon' }, icon(ok ? 'check' : 'alert')),
      h('div', {}, h('h2', { text: title }), h('p', { text: detail })),
      h('button', { class: 'btn', onclick: runVerify, 'data-busy-disable': true }, icon('refresh'), 'Check again')),
  ];

  if (state.reportStale) {
    children.push(h('div', { class: 'notice warn' }, icon('alert'),
      h('span', { text: 'Files were copied after this check, so these results are out of date.' }),
      h('button', { class: 'btn small primary', text: 'Check again', onclick: runVerify, 'data-busy-disable': true })));
  } else if (quick && ok) {
    children.push(h('div', { class: 'notice' },
      h('span', { text: 'A quick check confirms every file is there with the right size. It cannot see files that are damaged but still the right size.' }),
      h('button', { class: 'btn small', text: 'Run full check', onclick: () => { settings.mode = 'hash'; saveSettings(); renderModes(); runVerify(); }, 'data-busy-disable': true })));
  }

  if (report.sourceIssues.length) {
    children.push(h('div', { class: 'notice warn' }, icon('alert'), h('div', {},
      h('strong', { text: `${plural(report.sourceIssues.length, 'part')} of the originals could not be read, so ${report.sourceIssues.length === 1 ? 'its' : 'their'} files were not checked:` }),
      h('ul', {}, report.sourceIssues.slice(0, 20).map((i) => h('li', { text: `${i.path || '(top folder)'}: ${i.message}` }))))));
  }

  if (backups > 1) {
    children.push(h('div', { class: 'dest-tabs', role: 'tablist' }, report.destinations.map((d, i) => {
      const n = problemCount(d.summary) + report.sourceIssues.length;
      return h('button', {
        class: 'dest-tab', role: 'tab', 'aria-selected': String(i === state.activeDest), title: d.path,
        onclick: () => { state.activeDest = i; state.filter = n ? 'problems' : 'all'; state.search = ''; state.limit = 500; renderResults(); },
      }, h('span', { class: `dot ${n ? 'bad' : 'ok'}` }), h('span', { class: 'name', text: baseName(d.path) }),
      h('span', { class: 'muted small', text: n ? plural(n, 'problem') : 'OK' }));
    })));
  }

  children.push(renderDestination(report, report.destinations[state.activeDest]));
  root.replaceChildren(...children);
}

function renderDestination(report, dest) {
  const s = dest.summary;
  const quick = report.options.mode === 'quick';
  const canCopy = report.source.kind === 'folder' && s.missing > 0;

  const stat = (key, value, label, tone, sub, disabled = false) => h('button', {
    class: `stat ${tone} ${value ? 'nonzero' : 'zero'} ${state.filter === key ? 'active' : ''} ${disabled ? 'disabled' : ''}`,
    title: STATUS[key]?.help || '',
    onclick: disabled ? null : () => { state.filter = state.filter === key ? 'all' : key; state.limit = 500; renderResults(); },
  }, h('span', { class: 'value', text: disabled ? '—' : fmtCount(value) }), h('span', { class: 'label', text: label }), sub && h('span', { class: 'sub', text: sub }));

  const stats = h('div', { class: 'stats' },
    stat('match', s.matched, quick ? 'Present' : 'Verified', 'ok', fmtBytes(s.matchedBytes)),
    stat('missing', s.missing, 'Missing', 'bad', s.missing ? fmtBytes(s.missingBytes) : null),
    stat('corrupted', s.corrupted, 'Corrupted', 'bad', quick ? 'not checked in quick mode' : null, quick),
    stat('sizeMismatch', s.sizeMismatch, 'Size differs', 'bad'),
    stat('unreadable', s.unreadable, 'Unreadable', 'warn'),
    stat('extra', s.extra, 'Only in backup', 'info', s.extra ? fmtBytes(s.extraBytes) : null));

  const filterSelect = h('select', { 'aria-label': 'Show', onchange: (e) => { state.filter = e.target.value; state.limit = 500; renderResults(); } },
    [['problems', 'Problems only'], ['all', 'All files'], ...Object.entries(STATUS).map(([k, v]) => [k, v.label])]
      .map(([value, label]) => h('option', { value, selected: state.filter === value, text: label })));
  const search = h('input', {
    type: 'search', placeholder: 'Filter by name or folder…', value: state.search,
    oninput: (e) => { state.search = e.target.value; state.limit = 500; renderTable(dest, report); },
  });

  const toolbar = h('div', { class: 'toolbar' },
    filterSelect, search,
    canCopy && h('button', { class: 'btn primary', onclick: () => copyMissing(report, dest), 'data-busy-disable': true },
      icon('copy'), `Copy ${plural(s.missing, 'missing file')}`),
    h('button', { class: 'btn', onclick: exportReport, 'data-busy-disable': true }, icon('download'), 'Export report…'));

  const head = h('div', { class: 'result-head' },
    h('div', { class: 'result-title' },
      h('span', { class: `dot ${problemCount(s) || report.sourceIssues.length ? 'bad' : 'ok'}` }),
      h('h2', { text: baseName(dest.path) }),
      h('span', { class: 'path-full', text: dest.path }),
      h('button', { class: 'btn small', onclick: () => reveal(dest.path) }, icon('reveal'), 'Open folder')),
    stats,
    dest.issues.length > 0 && h('div', { class: 'notice warn' }, icon('alert'), h('div', {},
      h('strong', { text: `${plural(dest.issues.length, 'folder')} in this backup could not be read. Files inside may be reported as missing.` }),
      h('ul', {}, dest.issues.slice(0, 20).map((i) => h('li', { text: `${i.path || '(top folder)'}: ${i.message}` }))))),
    toolbar);

  return h('section', { class: 'card result-card' }, head, h('div', { id: 'table-slot' }, tableFor(dest, report)));
}

function renderTable(dest, report) {
  $('#table-slot')?.replaceChildren(tableFor(dest, report));
}

function visibleFiles(dest) {
  const query = state.search.trim().toLowerCase();
  return dest.files.filter((f) => {
    const statusOk = state.filter === 'all' || (state.filter === 'problems' ? isProblem(f.status) : f.status === state.filter);
    return statusOk && (!query || f.path.toLowerCase().includes(query) || (f.destPath || '').toLowerCase().includes(query));
  });
}

function shortHash(hash) {
  return hash ? `${hash.slice(0, 10)}…` : '';
}

function noteFor(file, report) {
  if (file.status === 'corrupted') {
    return h('span', {}, file.message || '', h('br'),
      h('span', { class: 'hash', title: `Original: ${file.sourceHash}\nBackup:   ${file.destHash}`, text: `original ${shortHash(file.sourceHash)} · backup ${shortHash(file.destHash)}` }));
  }
  if (file.status === 'match' && file.sourceHash) {
    return h('span', { class: 'hash', title: `${ALGORITHMS[report.options.algorithm]}: ${file.sourceHash}`, text: shortHash(file.sourceHash) });
  }
  return file.message || '';
}

function tableFor(dest, report) {
  const files = visibleFiles(dest);
  if (!files.length) {
    const text = dest.files.length === 0
      ? 'No files to compare. Check the folders and the filters in Settings.'
      : state.filter === 'problems' && !state.search
        ? 'No problems in this backup.'
        : 'No files match this filter.';
    return h('div', { class: 'table-empty', text });
  }
  const sourceRoot = report.source.kind === 'folder' ? report.source.path : null;
  const rows = files.slice(0, state.limit).map((f) => {
    const meta = STATUS[f.status];
    const slash = f.path.lastIndexOf('/');
    const inBackup = f.status !== 'missing';
    const revealTarget = inBackup ? [dest.path, f.destPath || f.path] : sourceRoot && [sourceRoot, f.path];
    return h('tr', {},
      h('td', {}, h('span', { class: `badge ${meta.tone}`, title: meta.help, text: meta.label })),
      h('td', { class: 'file' },
        slash >= 0 && h('span', { class: 'dir', text: f.path.slice(0, slash + 1) }),
        h('span', { class: 'name', text: f.path.slice(slash + 1) }),
        f.destPath && h('span', { class: 'alias', text: `in backup as ${f.destPath}` })),
      h('td', { class: 'num', text: fmtBytes(f.sourceSize) }),
      h('td', { class: 'num', text: fmtBytes(f.destSize) }),
      h('td', { class: 'note' }, noteFor(f, report)),
      h('td', { class: 'act' }, revealTarget && h('button', {
        class: 'icon-btn',
        title: inBackup ? 'Show in backup' : 'Show the original',
        onclick: () => reveal(revealTarget[0], revealTarget[1]),
      }, icon('reveal'))));
  });

  const table = h('div', { class: 'table-wrap' }, h('table', {},
    h('thead', {}, h('tr', {},
      h('th', { text: 'Status' }), h('th', { text: 'File' }),
      h('th', { class: 'num', text: 'Original' }), h('th', { class: 'num', text: 'Backup' }),
      h('th', { text: 'Details' }), h('th', {}))),
    h('tbody', {}, rows)));

  const foot = h('div', { class: 'table-foot' },
    `Showing ${fmtCount(Math.min(files.length, state.limit))} of ${plural(files.length, 'file')}`,
    files.length > state.limit && h('button', {
      class: 'btn small', text: 'Show more',
      onclick: () => { state.limit += 1000; renderTable(dest, report); },
    }));
  return h('div', {}, table, foot);
}

async function copyMissing(report, dest) {
  const missing = dest.files.filter((f) => f.status === 'missing');
  const bytes = missing.reduce((sum, f) => sum + (f.sourceSize || 0), 0);
  const algorithm = report.options.mode === 'hash' ? report.options.algorithm : 'blake3';
  const go = await modal({
    title: `Copy ${plural(missing.length, 'missing file')} (${fmtBytes(bytes)})?`,
    body: [
      h('p', {}, 'From the originals:'), h('div', { class: 'path-full', text: report.source.path }),
      h('p', {}, 'Into this backup, keeping the same folders:'), h('div', { class: 'path-full', text: dest.path }),
      h('ul', {},
        h('li', { text: 'The originals are only read.' }),
        h('li', { text: `Each copy is written to a temporary file, read back and compared with the original using ${ALGORITHMS[algorithm]}, and only kept if it matches.` }),
        h('li', { text: 'Files that already exist in the backup are never overwritten. Corrupted or wrong-size copies are left for you to review.' })),
    ],
    actions: [{ label: 'Cancel', value: false }, { label: 'Copy files', value: true, primary: true }],
  });
  if (!go || state.report !== report || state.busy) return;

  beginJob('Copying missing files');
  let outcome;
  try {
    outcome = await invoke('copy_missing_files', {
      source: report.source.path,
      destination: dest.path,
      paths: missing.map((f) => f.path),
      algorithm,
    });
  } catch (err) {
    if (isCancelled(err)) toast('Copying cancelled.', 'info');
    else showError(err);
    return;
  } finally {
    endJob();
  }

  if (state.report === report) {
    state.reportStale ||= outcome.copied.length > 0;
    renderResults();
  }
  const body = [h('p', {
    text: outcome.copied.length
      ? `${plural(outcome.copied.length, 'file')} (${fmtBytes(outcome.bytesCopied)}) copied. Every copy was read back and matched the original (${ALGORITHMS[outcome.algorithm]}).`
      : 'No files were copied.',
  })];
  if (outcome.skippedExisting.length) {
    body.push(h('p', { text: `${plural(outcome.skippedExisting.length, 'file')} already existed in the backup and ${outcome.skippedExisting.length === 1 ? 'was' : 'were'} left untouched:` }),
      h('ul', {}, outcome.skippedExisting.slice(0, 50).map((p) => h('li', { text: p }))));
  }
  if (outcome.failed.length) {
    body.push(h('p', { text: `${plural(outcome.failed.length, 'file')} could not be copied:` }),
      h('ul', {}, outcome.failed.slice(0, 50).map((f) => h('li', { text: `${f.path}: ${f.message}` }))));
  }
  if (outcome.cancelled) body.push(h('p', { text: 'Copying was cancelled before all files were done.' }));
  const again = await modal({
    title: outcome.failed.length ? 'Copy finished with problems' : 'Missing files copied',
    body,
    actions: [{ label: 'Close', value: false }, { label: 'Check again now', value: true, primary: true }],
  });
  if (again && state.report === report) await runVerify();
}

async function exportReport() {
  const report = state.report;
  if (!report || state.busy) return;
  let path;
  try {
    path = await invoke('pick_save_path', {
      title: 'Save verification report',
      defaultName: `unlost-report-${today()}.csv`,
      filters: [['CSV spreadsheet', ['csv']], ['JSON (complete report)', ['json']]],
    });
  } catch (err) { showError(err); return; }
  if (!path || state.report !== report) return;
  try {
    await invoke('export_report', { path });
    toast(`Report saved to ${path}`, 'ok', { action: 'Show', onAction: () => reveal(path) });
  } catch (err) { showError(err); }
}

/* ----------------------------------------------------------------------------
 * Fingerprint page
 * ------------------------------------------------------------------------- */

function renderFingerprint() {
  const slot = $('#fp-slot');
  const choose = async () => {
    const path = await chooseFolder('Choose the folder to fingerprint');
    if (path) {
      settings.fingerprintFolder = path;
      saveSettings();
      state.pathKinds.set(path, 'folder');
      renderFingerprint();
    }
  };
  slot.replaceChildren(settings.fingerprintFolder
    ? h('ul', { class: 'path-list' }, pathItem(settings.fingerprintFolder, {
      onChange: choose,
      onRemove: () => { settings.fingerprintFolder = ''; saveSettings(); renderFingerprint(); },
      removeLabel: 'Clear',
    }))
    : emptyPicker('Choose folder…', choose, 'for example a memory card before you format it'));
  $('#fp-algorithm').value = settings.fingerprintAlgorithm;
  $('#fp-btn').disabled = !settings.fingerprintFolder;
}

async function createFingerprint() {
  const request = fingerprintRequest();
  const { folder } = request;
  if (!folder || state.busy) return;
  let output;
  try {
    output = await invoke('pick_save_path', {
      title: 'Save fingerprint',
      defaultName: `${baseName(folder).replace(/[:\\/]/g, '') || 'drive'}-${today()}.unlost.json`,
      filters: [['Unlost fingerprint', ['json']]],
    });
  } catch (err) { showError(err); return; }
  if (!output || state.busy) return;
  const inputs = JSON.stringify(request);
  if (inputs !== JSON.stringify(fingerprintRequest())) {
    toast('The selection changed. Choose the fingerprint output again.', 'warn');
    return;
  }

  $('#fp-result').replaceChildren();
  state.fingerprintInputs = inputs;
  beginJob('Starting…');
  try {
    const saved = await invoke('save_manifest', { ...request, output });
    if (saved.status === 'saved' && settings.sourceKind === 'manifest' && samePath(settings.source, saved.output)) {
      clearCheck();
    }
    if (!state.fingerprintInputs) {
      toast(saved.status === 'saved' ? `Fingerprint saved for the previous selection at ${output}` : 'Fingerprint not saved. Check the original files.', 'warn');
      return;
    }
    if (saved.status !== 'saved') {
      $('#fp-result').replaceChildren(h('section', { class: 'card done-card bad' },
        h('div', { class: 'verdict-icon' }, icon('alert')),
        h('div', { class: 'grow fingerprint-errors' },
          h('strong', { text: 'Fingerprint not saved' }),
          h('span', { text: `Could not read ${plural(saved.issues.length, 'item')}. Resolve the errors and try again.` }),
          h('ul', {}, saved.issues.slice(0, 50).map((issue) => h('li', { text: `${issue.path || '(top folder)'} — ${issue.message}` })),
            saved.issues.length > 50 && h('li', { text: `… and ${fmtCount(saved.issues.length - 50)} more` })))));
      return;
    }
    $('#fp-result').replaceChildren(h('section', { class: 'card done-card' },
      h('div', { class: 'verdict-icon' }, icon('check')),
      h('div', { class: 'grow' },
        h('strong', { text: `Fingerprint of ${plural(saved.fileCount, 'file')} (${fmtBytes(saved.totalBytes)}) saved with ${ALGORITHMS[saved.algorithm]}` }),
        h('span', { class: 'path-full', text: saved.output })),
      h('button', { class: 'btn', onclick: () => reveal(saved.output) }, icon('reveal'), 'Show file'),
      h('button', {
        class: 'btn primary',
        text: 'Verify a backup with it',
        onclick: () => { setSource('manifest', saved.output); showPage('verify'); },
      })));
  } catch (err) {
    if (isCancelled(err)) toast('Fingerprint cancelled.', 'info');
    else showError(err);
  } finally {
    endJob();
  }
}

/* ----------------------------------------------------------------------------
 * Settings page
 * ------------------------------------------------------------------------- */

function renderSettings() {
  $('#ignore').value = (settings.ignore ?? state.defaults.ignore).join('\n');
  $('#only-ext').value = settings.onlyExtensions;
  $('#ignore-case').checked = settings.ignoreCase;
  $('#normalize-unicode').checked = settings.normalizeUnicode;
  $('#parallel').value = settings.parallelFiles;
  $('#version').textContent = state.defaults.version ? `version ${state.defaults.version}` : '';
}

function bindSettings() {
  $('#ignore').addEventListener('input', (e) => { settings.ignore = e.target.value.split(/\r?\n/); saveSettings(); renderRunState(); });
  $('#reset-ignore').addEventListener('click', () => { settings.ignore = null; saveSettings(); renderSettings(); renderRunState(); });
  $('#only-ext').addEventListener('input', (e) => { settings.onlyExtensions = e.target.value; saveSettings(); renderRunState(); });
  for (const chip of $$('.chip[data-preset]')) {
    chip.addEventListener('click', () => { settings.onlyExtensions = PRESETS[chip.dataset.preset]; saveSettings(); renderSettings(); renderRunState(); });
  }
  $('#ignore-case').addEventListener('change', (e) => { settings.ignoreCase = e.target.checked; saveSettings(); renderRunState(); });
  $('#normalize-unicode').addEventListener('change', (e) => { settings.normalizeUnicode = e.target.checked; saveSettings(); });
  $('#parallel').addEventListener('change', (e) => {
    settings.parallelFiles = Math.min(16, Math.max(1, Math.round(Number(e.target.value) || 1)));
    e.target.value = settings.parallelFiles;
    saveSettings();
    renderRunState();
  });
}

/* ----------------------------------------------------------------------------
 * Pages, drag and drop, start-up
 * ------------------------------------------------------------------------- */

function showPage(name) {
  for (const tab of $$('.tab')) tab.setAttribute('aria-selected', String(tab.dataset.page === name));
  for (const page of $$('.page')) page.hidden = page.id !== `page-${name}`;
  window.scrollTo({ top: 0 });
}

function dropZoneAt(position) {
  if (!position) return null;
  const scale = window.devicePixelRatio || 1;
  const target = document.elementFromPoint(position.x / scale, position.y / scale);
  return target?.closest('[data-drop]')?.dataset.drop ?? null;
}

/**
 * Folders dropped on Originals set the source (extra folders become backups);
 * folders dropped on Backups, or anywhere once a source is set, are added as backups.
 * A dropped .json file is used as a fingerprint.
 */
async function handleDrop(paths, zone) {
  if (state.busy || !paths?.length) return;
  const kinds = await Promise.all(paths.map((path) => invoke('path_kind', { path }).catch(() => 'missing')));

  if (!$('#page-fingerprint').hidden) {
    const folder = paths.find((_, i) => kinds[i] === 'folder');
    if (folder) {
      settings.fingerprintFolder = folder;
      saveSettings();
      state.pathKinds.set(folder, 'folder');
      renderFingerprint();
    }
    return;
  }

  showPage('verify');
  let sourceTaken = false;
  paths.forEach((path, i) => {
    const isFingerprint = kinds[i] === 'file' && /\.json$/i.test(path);
    if (kinds[i] === 'folder') {
      const asSource = !sourceTaken && (zone === 'source' || (zone == null && !settings.source));
      if (asSource) {
        sourceTaken = true;
        setSource('folder', path);
      } else {
        addBackup(path);
      }
    } else if (isFingerprint && zone !== 'backups' && !sourceTaken) {
      sourceTaken = true;
      setSource('manifest', path);
    } else {
      toast(`${baseName(path)} is not a folder${zone === 'backups' ? '' : ' or fingerprint file'}.`, 'warn');
    }
  });
}

async function setupDragAndDrop() {
  const webview = window.__TAURI__.webview?.getCurrentWebview?.();
  if (!webview) return;
  await webview.onDragDropEvent(({ payload }) => {
    const over = (zone) => {
      for (const node of $$('[data-drop]')) node.classList.toggle('drop-over', node.dataset.drop === zone);
    };
    if (payload.type === 'enter' || payload.type === 'over') {
      document.body.classList.add('dragging');
      $('#drop-hint').hidden = false;
      over(dropZoneAt(payload.position));
    } else {
      document.body.classList.remove('dragging');
      $('#drop-hint').hidden = true;
      over(null);
      if (payload.type === 'drop') handleDrop(payload.paths, dropZoneAt(payload.position));
    }
  });
}

async function init() {
  try {
    state.defaults = await invoke('defaults');
  } catch (err) {
    showError(err);
  }

  for (const tab of $$('.tab')) tab.addEventListener('click', () => showPage(tab.dataset.page));
  for (const button of $$('#source-kind button')) {
    button.addEventListener('click', () => {
      if (settings.sourceKind === button.dataset.kind) return;
      setSource(button.dataset.kind, '');
    });
  }
  for (const input of $$('input[name="mode"]')) {
    input.addEventListener('change', () => { settings.mode = input.value; saveSettings(); });
  }
  $('#algorithm').addEventListener('change', (e) => { settings.algorithm = e.target.value; saveSettings(); });
  $('#add-backup').addEventListener('click', async () => addBackup(await chooseFolder('Choose a backup folder')));
  $('#verify-btn').addEventListener('click', () => runVerify());
  $('#fp-algorithm').addEventListener('change', (e) => { settings.fingerprintAlgorithm = e.target.value; saveSettings(); });
  $('#fp-btn').addEventListener('click', createFingerprint);
  $('#job-cancel').addEventListener('click', () => {
    $('#job-cancel').disabled = true;
    $('#job-stage').textContent = 'Cancelling…';
    invoke('cancel_job');
  });
  bindSettings();

  await listen('job-progress', ({ payload }) => { if (state.busy) renderProgress(payload); });
  setupDragAndDrop().catch(() => {});
  window.addEventListener('focus', () => { if (!state.busy) refreshPathKinds(); });

  renderSource();
  renderBackups();
  renderModes();
  renderSettings();
  renderFingerprint();
  renderRunState();
  refreshPathKinds();
}

init();
