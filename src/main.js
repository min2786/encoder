'use strict';
const { app, BrowserWindow, dialog, ipcMain, Menu, Notification, powerSaveBlocker, shell } = require('electron');
const { autoUpdater } = require('electron-updater');
const { execFile } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const E = require('./engine');
const { estimate, NAMES, MODES } = require('./presets');

const SELFTEST = process.argv.find((a) => a.startsWith('--selftest='))?.slice(11);
if (SELFTEST) app.setPath('userData', path.join(SELFTEST, 'profile'));
if (process.platform === 'win32') app.setAppUserModelId('kr.sid.encoder');
const ffDir = app.isPackaged ? path.join(process.resourcesPath, 'ffmpeg') : path.join(__dirname, '..', 'vendor', 'ffmpeg');
if (process.platform === 'win32' && fs.existsSync(ffDir)) E.setBinDir(ffDir);

let win, nextId = 1, job = null, outputs = [];
const files = new Map();
const send = (ch, d) => { if (win && !win.isDestroyed()) win.webContents.send(ch, d); };
const notify = (title, body, onClick) => {
  if (!Notification.isSupported()) return;
  const n = new Notification({ title, body, icon: path.join(__dirname, '..', 'assets', 'icon.png') });
  n.on('click', () => { win?.show(); win?.focus(); onClick?.(); });
  n.show();
};

/* 설정 */
const settingsFile = () => path.join(app.getPath('userData'), 'settings.json');
const defaults = { preset: 'kakao', mode: 'quality', dir: '', useDir: false, notify: true, fps: 30, gpu: false };
let settings = { ...defaults };
const valid = {
  preset: (v) => v in NAMES, mode: (v) => v in MODES, dir: (v) => typeof v === 'string', useDir: (v) => typeof v === 'boolean',
  notify: (v) => typeof v === 'boolean', gpu: (v) => typeof v === 'boolean', fps: (v) => [24, 25, 30, 60].includes(v),
};
function loadSettings() {
  try {
    for (const [k, v] of Object.entries(JSON.parse(fs.readFileSync(settingsFile(), 'utf8')))) if (valid[k]?.(v)) settings[k] = v;
  } catch { /* 처음 실행 */ }
}
function setSetting(k, v) {
  if (!valid[k]?.(v)) return;
  settings[k] = v;
  try { fs.writeFileSync(settingsFile(), JSON.stringify(settings)); } catch { /* 다음에 다시 저장 */ }
}

/* 파일 */
async function addPaths(paths) {
  const { items, errors } = await E.collect(paths, settings.fps);
  const known = new Set([...files.values()].map((f) => f.path));
  const added = [];
  for (const info of items) {
    if (known.has(info.path)) continue;
    known.add(info.path);
    const id = nextId++;
    files.set(id, info);
    added.push({ id, name: info.name, size: info.size, duration: info.duration, audio: !!info.audio, seq: info.kind === 'seq', thumb: await E.thumbnail(info) });
  }
  return { added, errors };
}

/* 인코딩 */
async function startEncode({ ids, preset, mode }) {
  if (job || !(preset in NAMES) || !(mode in MODES)) return;
  const list = ids.map((id) => [id, files.get(id)]).filter(([, f]) => f);
  if (!list.length) return;
  const dir = settings.useDir && settings.dir ? settings.dir : '';
  const ac = new AbortController();
  job = ac; outputs = [];
  const blocker = powerSaveBlocker.start('prevent-app-suspension');
  const t0 = Date.now();
  const log = (tag, text) => send('encode', { type: 'log', time: new Date().toTimeString().slice(0, 8), tag, text });
  const weight = list.map(([, f]) => Math.max(0.1, f.duration)), all = weight.reduce((a, b) => a + b, 0);
  let before = 0, ok = 0, failed = 0, total = 0;
  for (let i = 0; i < list.length; i++) {
    const [id, info] = list[i];
    send('encode', { type: 'file', id, index: i });
    try {
      const r = await E.encode(info, { preset, mode, dir, gpu: settings.gpu }, {
        log, signal: ac.signal,
        progress: (x) => {
          const overall = (before + weight[i] * x.p) / all;
          win?.setProgressBar(overall);
          send('encode', { type: 'progress', id, ...x, overall, elapsed: (Date.now() - t0) / 1000 });
        },
      });
      ok++; total += r.size;
      outputs.push(r.out);
      send('encode', { type: 'fileDone', id, name: path.basename(r.out), size: r.size, out: outputs.length - 1 });
    } catch (e) {
      if (e.cancelled) break;
      failed++;
      log('오류', `${info.name}: ${friendly(e)}`);
      send('encode', { type: 'fileFail', id });
    }
    before += weight[i];
  }
  powerSaveBlocker.stop(blocker);
  win?.setProgressBar(-1);
  job = null;
  if (ac.signal.aborted) return send('encode', { type: 'cancelled' });
  log('완료', failed ? `성공 ${ok}개, 실패 ${failed}개` : `영상 ${ok}개를 모두 저장했습니다`);
  send('encode', { type: 'done', ok, failed, total, seconds: (Date.now() - t0) / 1000 });
  if (!win?.isFocused()) notify('SID Encoder', failed ? `인코딩을 마쳤습니다. 실패 ${failed}개` : `영상 ${ok}개 인코딩을 마쳤습니다.`);
}
function friendly(e) {
  const s = String(e.stderr ?? e.message);
  if (/No space left|ENOSPC|not enough space/i.test(s)) return '저장할 디스크 공간이 부족합니다';
  if (/Permission denied|EACCES|EPERM/i.test(s)) return '폴더에 저장할 권한이 없거나 파일이 사용 중입니다';
  if (/No such file|ENOENT/i.test(s)) return '파일을 찾을 수 없습니다';
  return e.message;
}

/* 카톡 */
function kakao() {
  const list = outputs.filter((f) => fs.existsSync(f));
  if (!list.length) return Promise.resolve({ ok: false, reason: '보낼 파일이 없습니다' });
  if (process.platform !== 'win32') return Promise.resolve({ ok: true, opened: false });
  const ps = `
$ErrorActionPreference='Stop'
Set-Clipboard -LiteralPath ($env:SID_FILES -split '\\|')
$exe = (Get-Process KakaoTalk -ErrorAction SilentlyContinue | Select-Object -First 1).Path
if (-not $exe) { $exe = @("\${env:ProgramFiles(x86)}\\Kakao\\KakaoTalk\\KakaoTalk.exe","$env:ProgramFiles\\Kakao\\KakaoTalk\\KakaoTalk.exe","$env:LOCALAPPDATA\\Kakao\\KakaoTalk\\KakaoTalk.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1 }
if ($env:SID_NOOPEN) { 'copied' } elseif ($exe) { Start-Process -FilePath $exe; 'opened' } else { 'copied' }`;
  return new Promise((res) => {
    execFile(path.join(process.env.SystemRoot || 'C:\\Windows', 'System32\\WindowsPowerShell\\v1.0\\powershell.exe'),
      ['-NoProfile', '-NonInteractive', '-STA', '-EncodedCommand', Buffer.from(ps, 'utf16le').toString('base64')],
      { windowsHide: true, timeout: 20000, env: { ...process.env, SID_FILES: list.join('|') } },
      (err, out) => res(err ? { ok: false, reason: '파일을 복사하지 못했습니다' } : { ok: true, opened: out.includes('opened'), count: list.length }));
  });
}

/* 업데이트: 확인은 자동, 설치는 사용자가 누를 때만 */
let update = { stage: 'idle', version: null, notes: [] };
const setUpdate = (u) => { update = { ...update, ...u }; send('update', update); };
let told = '';
function setupUpdater() {
  autoUpdater.autoDownload = false;
  autoUpdater.autoInstallOnAppQuit = false;
  autoUpdater.on('update-available', (i) => {
    const notes = String(i.releaseNotes ?? '').replace(/<[^>]+>/g, '\n').split('\n').map((s) => s.replace(/^[\s*-]+/, '').trim()).filter(Boolean).slice(0, 5);
    const size = i.files?.find((f) => f.url.endsWith('.exe'))?.size ?? 0;
    setUpdate({ stage: 'found', version: i.version, notes, size, error: '' });
    if (settings.notify && told !== i.version) { told = i.version; notify('SID Encoder 업데이트', `새 버전 ${i.version}이 나왔습니다.`, () => send('update', { ...update, show: true })); }
  });
  autoUpdater.on('update-not-available', () => setUpdate({ stage: 'latest', error: '' }));
  autoUpdater.on('download-progress', (p) => setUpdate({ stage: 'install', percent: p.percent, got: p.transferred, size: p.total }));
  autoUpdater.on('update-downloaded', () => setUpdate({ stage: 'done', percent: 100 }));
}
async function check(manual) {
  if (!app.isPackaged || ['install', 'done'].includes(update.stage)) { if (manual && !app.isPackaged) setUpdate({ stage: 'latest' }); return; }
  if (manual) setUpdate({ stage: 'check', error: '' });
  try { await autoUpdater.checkForUpdates(); } catch { if (manual) setUpdate({ stage: 'idle', error: '업데이트를 확인하지 못했습니다. 인터넷 연결을 확인해 주세요.' }); }
}

/* 창 */
function createWindow() {
  win = new BrowserWindow({
    width: 800, height: 510, useContentSize: true, minWidth: 800, minHeight: 540, show: false, backgroundColor: '#FFFFFF', title: 'SID Encoder',
    icon: path.join(__dirname, '..', 'assets', 'icon.png'),
    webPreferences: { preload: path.join(__dirname, 'preload.js'), contextIsolation: true, sandbox: true, nodeIntegration: false },
  });
  win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
  win.webContents.on('will-navigate', (e) => e.preventDefault());
  win.once('ready-to-show', () => win.show());
  win.on('close', (e) => {
    if (!job) return;
    const r = dialog.showMessageBoxSync(win, { type: 'warning', title: 'SID Encoder', message: '인코딩 중입니다. 멈추고 닫을까요?', detail: '지금 변환하던 영상은 저장되지 않습니다.', buttons: ['계속 인코딩', '멈추고 닫기'], defaultId: 0, cancelId: 0 });
    if (r === 0) { e.preventDefault(); return; }
    job.abort();
  });
  return win.loadFile(path.join(__dirname, 'ui', 'index.html'));
}

function wire() {
  ipcMain.handle('init', () => ({ version: app.getVersion(), settings, update }));
  ipcMain.handle('settings:set', (_e, k, v) => setSetting(k, v));
  ipcMain.handle('files:pick', async () => {
    const r = await dialog.showOpenDialog(win, { properties: ['openFile', 'multiSelections'], filters: [{ name: '영상·이미지', extensions: ['mp4', 'mov', 'avi', 'mkv', 'wmv', 'm4v', 'webm', 'mpg', 'mpeg', 'mxf', 'ts', 'mts', 'm2ts', 'flv', 'png', 'jpg', 'jpeg', 'tif', 'tiff'] }] });
    return r.canceled ? { added: [], errors: [] } : addPaths(r.filePaths);
  });
  ipcMain.handle('files:add', (_e, paths) => addPaths(paths));
  ipcMain.handle('files:remove', (_e, id) => { if (!job) files.delete(id); });
  ipcMain.handle('dir:pick', async () => {
    const r = await dialog.showOpenDialog(win, { properties: ['openDirectory', 'createDirectory'], defaultPath: settings.dir || undefined });
    if (!r.canceled) { setSetting('dir', r.filePaths[0]); setSetting('useDir', true); }
    return settings;
  });
  ipcMain.handle('estimate', (_e, ids) => {
    const infos = ids.map((id) => files.get(id)).filter(Boolean);
    const sum = (id, mode) => infos.reduce((a, f) => a + estimate(id, mode, f), 0);
    return { kakao: { quality: sum('kakao', 'quality'), speed: sum('kakao', 'speed') }, mail: sum('mail'), global: sum('global'), std: sum('std'), master: sum('master') };
  });
  ipcMain.handle('encode:start', (_e, o) => { startEncode(o).catch((e) => dialog.showErrorBox('SID Encoder', e.message)); });
  ipcMain.handle('encode:cancel', () => job?.abort());
  ipcMain.handle('out:open', () => { const f = outputs.find((x) => fs.existsSync(x)); if (f) shell.showItemInFolder(f); });
  ipcMain.on('out:drag', (e, i) => {
    const f = outputs[i];
    if (f && fs.existsSync(f)) e.sender.startDrag({ file: f, icon: path.join(__dirname, '..', 'assets', 'drag.png') });
  });
  ipcMain.handle('kakao:send', kakao);
  ipcMain.handle('log:save', async (_e, text) => {
    const d = new Date(), z = (n) => String(n).padStart(2, '0');
    const r = await dialog.showSaveDialog(win, { defaultPath: path.join(app.getPath('documents'), `SID Encoder 로그 ${d.getFullYear()}-${z(d.getMonth() + 1)}-${z(d.getDate())} ${z(d.getHours())}${z(d.getMinutes())}.txt`) });
    if (!r.canceled) fs.writeFileSync(r.filePath, '\ufeff' + String(text).replace(/\n/g, '\r\n'));
  });
  ipcMain.handle('update:check', () => check(true));
  ipcMain.handle('update:install', async () => {
    if (job || update.stage !== 'found') return;
    setUpdate({ stage: 'install', percent: 0, got: 0, error: '' });
    try { await autoUpdater.downloadUpdate(); } catch { setUpdate({ stage: 'found', error: '내려받지 못했습니다. 잠시 뒤 다시 시도해 주세요.' }); }
  });
  ipcMain.handle('update:restart', () => { if (update.stage === 'done' && !job) autoUpdater.quitAndInstall(false, true); });
}

/* 설치본 자체 점검 (자동 배포 때 실행) */
async function selftest() {
  const out = { version: app.getVersion() };
  try {
    const js = (s) => win.webContents.executeJavaScript(s);
    const shot = async (n) => { await new Promise((r) => setTimeout(r, 600)); fs.writeFileSync(path.join(SELFTEST, n + '.png'), (await win.webContents.capturePage()).toPNG()); };
    const until = async (cond, ms) => { const t = Date.now(); while (!(await js(cond))) { if (Date.now() - t > ms) throw new Error('시간 초과: ' + cond); await new Promise((r) => setTimeout(r, 200)); } };
    await until('!!window.__ready', 20000);
    await shot('0-empty');
    const src = ['생활가전_제품영상.mov', '산업장비.mov'].map((n) => path.join(SELFTEST, n));
    await E.run(E.bins().ffmpeg, ['-v', 'error', '-y', '-f', 'lavfi', '-i', 'testsrc2=s=1920x1080:r=30:d=4', '-f', 'lavfi', '-i', 'sine=d=4', '-c:v', 'prores_ks', '-c:a', 'pcm_s16le', src[0]]);
    await E.run(E.bins().ffmpeg, ['-v', 'error', '-y', '-f', 'lavfi', '-i', 'mandelbrot=s=1920x1080:r=30', '-t', '2', '-c:v', 'prores_ks', src[1]]);
    send('added', await addPaths(src));
    await until('document.querySelectorAll(".thumb[data-id]").length === 2', 20000);
    await shot('1-ready');
    await js('document.querySelector("#start").click()');
    await until('document.querySelector("#log").children.length > 4', 60000);
    await shot('2-run');
    await until('document.body.dataset.stage === "done"', 300000);
    await shot('3-done');
    out.outputs = outputs.map((f) => [path.basename(f), fs.statSync(f).size]);
    if (outputs.length !== 2) throw new Error('결과 파일이 2개가 아닙니다');
    process.env.SID_NOOPEN = '1';
    out.kakao = await kakao();
    if (!out.kakao.ok) throw new Error('클립보드 복사 실패');
    await js('document.querySelector("#kakao").click()');
    await until('document.body.dataset.stage === "sent"', 20000);
    await shot('4-sent');
    await js('document.querySelector("#settings").click()');
    await shot('5-update');
    for (const [i, s] of [['6-found', { stage: 'found', version: '9.9.9', notes: ['예시 변경 사항'], size: 1.2e8 }], ['7-install', { stage: 'install', percent: 48, got: 5.8e7, size: 1.2e8 }]]) { send('update', s); await shot(i); }
    if (app.isPackaged) out.update = await autoUpdater.checkForUpdates().then((r) => r?.updateInfo?.version ?? null, (e) => '확인 실패: ' + e.message.slice(0, 200));
    out.errors = await js('window.__errors');
    if (out.errors.length) throw new Error(out.errors.join('; '));
    out.ok = true;
  } catch (e) { out.ok = false; out.error = e.stack; }
  fs.writeFileSync(path.join(SELFTEST, 'result.json'), JSON.stringify(out, null, 2));
  app.exit(out.ok ? 0 : 1);
}

if (!SELFTEST && !app.requestSingleInstanceLock()) app.quit();
else {
  app.on('second-instance', () => { if (win) { if (win.isMinimized()) win.restore(); win.focus(); } });
  app.on('window-all-closed', () => app.quit());
  app.whenReady().then(async () => {
    Menu.setApplicationMenu(null);
    loadSettings();
    wire();
    setupUpdater();
    const loaded = createWindow();
    await loaded;
    if (SELFTEST) return selftest();
    setTimeout(() => check(false), 4000);
    setInterval(() => check(false), 4 * 3600e3);
  });
}
