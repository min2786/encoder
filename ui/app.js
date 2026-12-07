'use strict';
window.__errors = [];
addEventListener('error', (e) => window.__errors.push(e.message));
addEventListener('unhandledrejection', (e) => window.__errors.push(String(e.reason)));

const $ = (s) => document.querySelector(s), $$ = (s) => [...document.querySelectorAll(s)];
const el = (tag, props = {}, ...kids) => { const e = Object.assign(document.createElement(tag), props); e.append(...kids); return e; };
const size = (b) => b >= 999.5e6 ? (b / 1e9).toFixed(1) + 'GB' : b >= 9.95e6 ? Math.round(b / 1e6) + 'MB' : b >= 1e6 ? (b / 1e6).toFixed(1) + 'MB' : Math.max(1, Math.round(b / 1e3)) + 'KB';
const clock = (s) => { s = Math.round(s); return s >= 3600 ? `${Math.floor(s / 3600)}시간 ${Math.floor(s % 3600 / 60)}분` : s >= 60 ? `${Math.floor(s / 60)}분 ${s % 60}초` : `${s}초`; };
const num = (n) => Math.round(n).toLocaleString('ko-KR');

const ICON = {
  mail: 'M4 4.5h14a1.5 1.5 0 0 1 1.5 1.5v10a1.5 1.5 0 0 1-1.5 1.5H4A1.5 1.5 0 0 1 2.5 16V6A1.5 1.5 0 0 1 4 4.5zM3 6l8 6 8-6',
  global: 'M11 2.5a8.5 8.5 0 1 0 0 17a8.5 8.5 0 1 0 0-17zM2.5 11h17M11 2.5c5 5 5 12 0 17M11 2.5c-5 5-5 12 0 17',
  std: 'M4 4h14a1.5 1.5 0 0 1 1.5 1.5v11A1.5 1.5 0 0 1 18 18H4a1.5 1.5 0 0 1-1.5-1.5v-11A1.5 1.5 0 0 1 4 4zM9 8l5 3-5 3z',
  master: 'M11 2.5l7.5 4v9L11 19.5l-7.5-4v-9zM3.5 6.5l7.5 4 7.5-4M11 10.5v9',
};
const PRESETS = [
  ['kakao', '카톡 전송용', '파일당 300MB 이하'], ['mail', '메일', '대용량 첨부, 2GB 이하'], ['global', '해외 전송용', '느린 인터넷용 작은 용량'],
  ['std', '표준', '원본 해상도, 높은 화질'], ['master', '납품용', '화질과 소리 모두 무손실'],
];
const svg = (d) => { const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg'); s.setAttribute('viewBox', '0 0 22 22'); const p = document.createElementNS(s.namespaceURI, 'path'); p.setAttribute('d', d); s.append(p); return s; };

const st = { files: [], hero: null, set: {}, est: null, cur: null, prog: null, logs: [], version: '', update: { stage: 'idle' }, finish: null };
const stage = (s) => { if (s) document.body.dataset.stage = s; return document.body.dataset.stage; };

/* 프리셋 */
function buildPresets() {
  for (const [id, name, desc] of PRESETS) {
    const input = el('input', { type: 'radio', name: 'preset', value: id });
    input.onchange = () => { st.set.preset = id; sid.setSetting('preset', id); paint(); };
    const ico = id === 'kakao' ? el('img', { className: 'ico', src: 'assets/kakaotalk.png', alt: '' }) : el('span', { className: 'ico' }, svg(ICON[id]));
    const title = el('b'); if (id === 'mail') title.append(el('img', { src: 'assets/naver.png', alt: '네이버' })); title.append(name);
    const box = el('div', { className: 'preset' }, el('label', {}, input, ico, el('span', { className: 'txt' }, title, el('small', { textContent: desc })), el('span', { className: 'sz' })));
    box.dataset.id = id;
    if (id === 'kakao') {
      const m = el('div', { className: 'modes' }); m.setAttribute('role', 'radiogroup'); m.setAttribute('aria-label', '카톡 전송 방식');
      for (const [k, t] of [['quality', '화질 우선'], ['speed', '속도 우선']]) {
        const b = el('button', { type: 'button', textContent: t }); b.setAttribute('role', 'radio'); b.dataset.mode = k;
        b.onclick = () => { st.set.mode = k; sid.setSetting('mode', k); paint(); };
        m.append(b);
      }
      box.append(m);
    }
    $('#presets').append(box);
  }
}
const estOf = (id) => !st.est ? 0 : id === 'kakao' ? st.est.kakao[st.set.mode] : st.est[id];

/* 그리기 */
function paint() {
  const { files, set } = st, s = stage(), ready = s === 'ready', run = s === 'run';
  document.body.classList.toggle('empty', !files.length);
  if (run && st.cur) st.hero = st.cur;
  if (!files.some((f) => f.id === st.hero)) st.hero = files[0]?.id ?? null;
  const h = files.find((f) => f.id === st.hero);
  for (const i of [$('#heroBase'), $('#heroTop')]) if (h?.thumb) { if (i.getAttribute('src') !== h.thumb) i.src = h.thumb; } else i.removeAttribute('src');
  $('#heroName').textContent = h ? (!ready && h.out ? h.out.name : h.name) : '';
  $('#heroInfo').textContent = !h ? '' : run && h.id === st.cur ? `변환 ${Math.floor((st.prog?.p ?? 0) * 100)}%` : h.out && !ready ? size(h.out.size) : `${clock(h.duration)}, ${size(h.size)}, ${h.audio ? '소리 포함' : '소리 없음'}`;
  $('#heroName').title = h?.name ?? '';

  for (const f of files) {
    f.btn.setAttribute('aria-pressed', f.id === st.hero);
    f.btn.classList.toggle('gray', run && !f.out); f.btn.classList.toggle('out', !ready && !!f.out);
    f.btn.querySelector('i').textContent = ready ? size(f.size) : f.out ? '완료 ' + size(f.out.size) : f.fail ? '실패' : f.id === st.cur && run ? Math.floor((st.prog?.p ?? 0) * 100) + '%' : '대기';
  }
  $('#addCell').hidden = !ready;

  for (const b of $$('.preset')) {
    const on = b.dataset.id === set.preset;
    b.classList.toggle('on', on); b.querySelector('input').checked = on;
    b.querySelector('.sz').textContent = files.length ? size(estOf(b.dataset.id)) : '';
  }
  for (const b of $$('.modes button')) b.setAttribute('aria-checked', b.dataset.mode === set.mode);
  const before = files.reduce((a, f) => a + f.size, 0), after = estOf(set.preset);
  $('#before').textContent = !files.length ? '' : after > before * 1.02 ? `원본 ${size(before)}보다 커집니다` : `원본 ${size(before)}, 변환 후 예상`;
  $('#after').textContent = files.length ? size(after) : '';
  $('#start').disabled = !files.length; $('#start').textContent = files.length ? `영상 ${files.length}개 인코딩 시작` : '인코딩 시작';
  const opt = $('#dir option[value=custom]'); opt.hidden = !set.dir; opt.textContent = set.dir || ''; $('#dir').value = set.useDir && set.dir ? 'custom' : 'same'; $('#dir').title = set.useDir ? set.dir : '';

  if (run) {
    const p = st.prog, i = files.findIndex((f) => f.id === st.cur), fp = (p?.p ?? 0) * 100;
    $('#logTitle').textContent = `영상 ${files.length}개 중 ${i + 1}번째`;
    $('#big').textContent = Math.floor((p?.overall ?? 0) * 100) + '%';
    $('#heroTop').style.clipPath = `inset(0 ${100 - fp}% 0 0)`; $('#wipe').style.left = fp + '%';
    const left = p && p.overall > 0.02 ? p.elapsed / p.overall * (1 - p.overall) : null;
    stats([['프레임', p?.frames ? `${num(p.frame)}/${num(p.frames)}` : '-'], ['남은 시간', left === null ? '계산 중' : clock(left)], ['속도', p?.speed ? p.speed + '배속' : '-'], ['저장됨', p?.bytes ? size(p.bytes) : '-']]);
    $('#leftNote').textContent = '원본은 그대로 둡니다. 다른 작업을 하셔도 됩니다.';
  } else if (!ready && st.finish) {
    const f = st.finish;
    $('#logTitle').textContent = !f.ok ? '인코딩하지 못했습니다' : f.failed ? '일부만 마쳤습니다' : '인코딩을 마쳤습니다';
    $('#big').textContent = f.ok ? size(f.total) : '';
    stats([['성공', f.ok + '개'], ['걸린 시간', clock(f.seconds)], ['실패', f.failed + '개'], ['원본', size(before)]]);
    $('#leftNote').textContent = f.ok ? '위 영상을 잡아 채팅방이나 메일로 끌어다 놓을 수 있습니다.' : '오른쪽 로그에서 이유를 확인하세요.';
    $('#kakao').disabled = $('#openDir').disabled = !f.ok;
  }
  const all = run ? (st.prog?.overall ?? 0) * 100 : 100; $('.pbar i').style.width = all + '%'; $('.pbar').setAttribute('aria-valuenow', Math.floor(all));
  document.body.dataset.kakao = set.preset === 'kakao' ? 'yes' : 'no';
}
function stats(list) {
  const box = $('#stats');
  while (box.children.length < list.length) box.append(el('div', {}, el('span'), el('b')));
  list.forEach(([k, v], i) => { box.children[i].firstChild.textContent = k; box.children[i].lastChild.textContent = v; });
}
function addLog({ tag, text }) {
  const time = new Date().toTimeString().slice(0, 8);
  st.logs.push(`${time} [${tag}] ${text}`);
  const box = $('#log'), top = box.scrollTop;
  box.prepend(el('div', { className: 'line ' + tag }, el('time', { textContent: time }), el('b', { textContent: tag }), el('span', { textContent: text })));
  if (top > 4) box.scrollTop = top + box.firstChild.offsetHeight;
}

/* 파일 */
async function added({ added: list, errors }) {
  if (stage() !== 'ready') return;
  for (const f of list) {
    f.btn = el('button', { type: 'button', className: 'thumb', title: f.name }, el('span', { className: 'pic' }, ...(f.thumb ? [el('img', { src: f.thumb, alt: '' })] : [])), el('b', { textContent: f.name.replace(/\.[^.]+$/, '') }), el('i'));
    f.btn.dataset.id = f.id;
    f.btn.onclick = () => { if (stage() !== 'run') { st.hero = f.id; paint(); } };
    f.btn.ondragstart = (e) => e.preventDefault();
    // 변환한 영상을 다른 프로그램으로 끌어다 놓기: 조금 움직이면 시작
    f.btn.onpointerdown = (e) => { f.from = e.button === 0 && f.out && stage() !== 'ready' ? [e.clientX, e.clientY] : null; };
    f.btn.onpointermove = (e) => { if (f.from && e.buttons === 1 && Math.hypot(e.clientX - f.from[0], e.clientY - f.from[1]) > 5) { f.from = null; sid.drag(f.out.index); } };
    f.btn.onpointerup = () => { f.from = null; };
    const x = el('button', { type: 'button', className: 'x', textContent: '×' }); x.setAttribute('aria-label', f.name + ' 빼기');
    x.onclick = async () => { st.files = st.files.filter((y) => y !== f); f.cell.remove(); await sid.removeFile(f.id); refresh(); };
    f.cell = el('div', { className: 'cell' }, f.btn, x);
    $('#strip').insertBefore(f.cell, $('#addCell'));
    st.files.push(f);
  }
  $('#msg').textContent = errors.join('\n');
  if (list.length) st.hero = list[0].id;
  await refresh();
}
async function refresh() { st.est = await sid.estimate(st.files.map((f) => f.id)); paint(); }
const busy = async (p) => { $('#msg').textContent = '파일을 읽는 중입니다'; try { await added(await p); } catch (e) { $('#msg').textContent = '파일을 읽지 못했습니다'; } };
const pick = () => busy(sid.pickFiles());

/* 카톡: 열려 있는 채팅방을 고르고, 방 이름이 적힌 버튼을 눌러야 보냄 */
const kk = { rooms: [], pick: null, busy: false, timer: null };
async function openKakao() {
  kk.pick = null; kk.rooms = []; $('#sendMsg').textContent = ''; stage('sent'); paint(); paintRooms();
  clearInterval(kk.timer);
  const look = async () => {
    if (stage() !== 'sent') { clearInterval(kk.timer); return; }
    if (kk.busy) return;
    const list = await sid.kakaoRooms();
    if (JSON.stringify(list) === JSON.stringify(kk.rooms)) return;
    kk.rooms = list;
    if (kk.pick && !list.some((r) => r.id === kk.pick.id && r.title === kk.pick.title)) kk.pick = null;
    paintRooms();
  };
  kk.timer = setInterval(look, 1500); look();
}
function paintRooms() {
  $('#rooms').hidden = !kk.rooms.length; $('#noRooms').hidden = !!kk.rooms.length;
  $('#rooms').replaceChildren(...kk.rooms.map((r) => {
    const i = el('input', { type: 'radio', name: 'room', checked: kk.pick?.id === r.id, disabled: kk.busy });
    i.onchange = () => { kk.pick = r; $('#sendMsg').textContent = ''; paintSend(); };
    return el('label', { title: r.title }, i, el('span', { textContent: r.title }));
  }));
  paintSend();
}
function paintSend() {
  const n = st.files.filter((f) => f.out).length;
  $('#send').disabled = !kk.pick || kk.busy;
  $('#send span').textContent = kk.busy ? '보내는 중' : kk.pick ? `${kk.pick.title}에 영상 ${n}개 보내기` : '채팅방을 고르세요';
}
async function sendKakao() {
  if (!kk.pick || kk.busy) return;
  const room = kk.pick; let msg, bad = false;
  kk.busy = true; $('#sendMsg').textContent = '보내는 동안 마우스와 키보드를 잠시 쓰지 마세요.'; $('#sendMsg').className = ''; paintRooms();
  try { const n = await sid.kakaoSend({ id: room.id, title: room.title }); msg = `${room.title}에 영상 ${n}개를 보냈습니다. 채팅방에서 확인하세요.`; addLog({ tag: '전송', text: msg }); }
  catch (e) { msg = String(e); bad = true; addLog({ tag: '오류', text: '카톡 전송: ' + msg }); }
  kk.busy = false; kk.pick = null; // 같은 방에 두 번 보내지 않도록 선택을 푼다
  $('#sendMsg').textContent = msg; $('#sendMsg').className = bad ? 'bad' : ''; paintRooms();
}

/* 업데이트 */
let countdown = null;
function paintUpdate() {
  const u = st.update, s = u.stage, v = st.version, inst = s === 'install', done = s === 'done';
  $('#newver').hidden = !u.version || !['found', 'install', 'done'].includes(s); $('#newver .pill').textContent = '새 버전 ' + (u.version ?? '');
  const T = {
    idle: ['설정', '업데이트는 누를 때만 설치합니다.', '업데이트 확인'], check: ['새 버전을 조회하고 있습니다', '잠시만 기다려 주세요.', ''],
    latest: ['최신 버전입니다', '업데이트는 누를 때만 설치합니다.', '업데이트 확인'],
    found: ['새 버전이 있습니다', `지금 ${v}을 쓰고 있습니다.${u.size ? ` 내려받을 크기는 ${size(u.size)}입니다.` : ''}`, `${u.version} 설치`],
    install: ['업데이트를 내려받고 있습니다', '끝나면 설치하고 다시 시작합니다.', ''], done: ['설치할 준비를 마쳤습니다', `${countdown ?? 5}초 뒤에 설치하고 다시 시작합니다.`, '지금 다시 시작'],
  }[s];
  const running = stage() === 'run';
  $('#uBig').textContent = inst ? Math.floor(u.percent ?? 0) + '%' : done || s === 'found' ? u.version : v;
  $('#uLabel').textContent = inst ? `${v}에서 ${u.version}으로` : s === 'found' || done ? '새 버전' : '현재 버전';
  $('#uTitle').textContent = T[0]; $('#uDesc').textContent = u.error || (running && (s === 'found') ? '인코딩이 끝난 뒤에 설치할 수 있습니다.' : T[1]);
  if (done && running) $('#uDesc').textContent = '인코딩이 끝난 뒤에 다시 시작할 수 있습니다.';
  $('#uBtn').textContent = T[2]; $('#uBtn').hidden = !T[2]; $('#uBtn').disabled = running && ['found', 'done'].includes(s);
  $('#uNotes').hidden = s !== 'found' || !u.notes?.length; $('#uNotes ul').replaceChildren(...(u.notes ?? []).map((n) => el('li', { textContent: n })));
  $('#uBar').hidden = !(inst || done); $('#uOpts').hidden = s === 'found' || inst || done;
  const p = done ? 100 : u.percent ?? 0;
  $('.bar i').style.transform = `scaleX(${p / 100})`; $('#grow').style.clipPath = inst ? `inset(${100 - p}% 0 0 0)` : 'none';
  const steps = [['다운로드', done ? '완료' : `${size(u.got || 1)} / ${size(u.size || 1)}`, done], ['파일 검증', done ? '완료' : '대기', done], ['설치 후 다시 시작', done && !running ? `${countdown ?? 5}초` : '대기', false]];
  $('#uSteps').replaceChildren(...steps.map(([a, b, f], i) => el('li', { className: f ? 'fin' : (inst && i === 0) || (done && i === 2) ? 'now' : '' }, el('span', { textContent: a }), el('span', { textContent: b }))));
}
let timer = null;
function tick() {
  if (st.update.stage !== 'done' || stage() === 'run') { clearInterval(timer); timer = null; countdown = null; return paintUpdate(); }
  if (--countdown <= 0) { clearInterval(timer); timer = null; sid.restart(); return; }
  paintUpdate();
}
function onUpdate(u) {
  st.update = { ...st.update, ...u };
  if (u.show) view('update');
  if (st.update.stage === 'done' && !timer && stage() !== 'run') { countdown = 5; timer = setInterval(tick, 1000); }
  paintUpdate();
}
const view = (v) => { document.body.dataset.view = v; paintUpdate(); };

/* 이벤트 */
function onEncode(e) {
  const f = st.files.find((x) => x.id === e.id);
  if (e.type === 'log') return addLog(e);
  if (e.type === 'file') { st.cur = e.id; st.prog = { ...(st.prog ?? {}), p: 0, frame: 0, frames: 0, speed: 0, bytes: 0 }; }
  if (e.type === 'progress') { if (e.id !== st.cur) return; st.prog = e; }
  if (e.type === 'fileDone') f.out = { name: e.name, size: e.size, index: e.out };
  if (e.type === 'fileFail') f.fail = true;
  if (e.type === 'done') { st.finish = e; st.cur = null; st.hero = st.files[0]?.id; stage('done'); }
  if (e.type === 'cancelled') reset();
  paint(); if (['done', 'cancelled'].includes(e.type)) onUpdate({});
}
function reset() { for (const f of st.files) { f.out = null; f.fail = false; } st.cur = st.prog = st.finish = null; ask(false); stage('ready'); paint(); }
const ask = (on) => { $('#askBtns').hidden = !on; $('#runBtns').hidden = on; };

(async () => {
  const i = await sid.init();
  Object.assign(st, { set: i.settings, version: i.version, update: i.update });
  buildPresets();
  $('#strip').append(el('div', { id: 'addCell', className: 'cell' }, el('button', { type: 'button', className: 'thumb', onclick: pick }, el('span', { className: 'pic plus' }, el('span', { textContent: '+', style: 'font-size:24px' })), el('b', { textContent: '영상 추가' }), el('i', { textContent: '끌어다 놓기' }))));
  $('#drop').onclick = pick;
  $('#start').onclick = () => {
    st.logs = []; $('#log').replaceChildren(); $('#msg').textContent = ''; st.prog = null; st.cur = st.files[0].id; ask(false); stage('run'); paint();
    sid.start({ ids: st.files.map((f) => f.id), preset: st.set.preset, mode: st.set.mode });
  };
  $('#stop').onclick = () => ask(true); $('#keep').onclick = () => ask(false); $('#stopYes').onclick = () => sid.cancel();
  $$('.savelog').forEach((b) => { b.onclick = () => { const d = new Date(), z = (n) => String(n).padStart(2, '0'); sid.saveLog(`SID Encoder 로그 ${d.getFullYear()}-${z(d.getMonth() + 1)}-${z(d.getDate())} ${z(d.getHours())}${z(d.getMinutes())}.txt`, st.logs.join('\n')); }; }); $$('.again').forEach((b) => { b.onclick = reset; });
  $$('.openDir').forEach((b) => { b.onclick = () => sid.openOut(); });
  $('#kakao').onclick = openKakao; $('#send').onclick = sendKakao; $('#kakaoOpen').onclick = async () => { if (!(await sid.kakaoOpen())) { $('#sendMsg').textContent = '카톡을 찾지 못했습니다. 직접 열어 주세요.'; $('#sendMsg').className = 'bad'; } }; $('#showLog').onclick = () => { stage('done'); paint(); };
  $('#pickDir').onclick = async () => { st.set = await sid.pickDir(); paint(); };
  $('#dir').onchange = (e) => { st.set.useDir = e.target.value === 'custom'; sid.setSetting('useDir', st.set.useDir); paint(); };
  $('#settings').onclick = $('#newver').onclick = () => view('update'); $('#back').onclick = () => view('main');
  $('#uBtn').onclick = () => ({ idle: sid.checkUpdate, latest: sid.checkUpdate, found: sid.installUpdate, done: sid.restart })[st.update.stage]?.();
  $('#optNotify').checked = st.set.notify; $('#optNotify').onchange = (e) => sid.setSetting('notify', e.target.checked);
  $('#optGpu').checked = st.set.gpu; $('#optGpu').onchange = (e) => sid.setSetting('gpu', e.target.checked);
  $('#optFps').value = st.set.fps; $('#optFps').onchange = (e) => sid.setSetting('fps', Number(e.target.value));
  const canDrop = () => stage() === 'ready' && document.body.dataset.view === 'main';
  sid.on('tauri://drag-enter', (d) => document.body.classList.toggle('dragover', canDrop() && !!d.paths?.length));
  sid.on('tauri://drag-leave', () => document.body.classList.remove('dragover'));
  sid.on('tauri://drag-drop', (d) => { document.body.classList.remove('dragover'); if (canDrop() && d.paths?.length) busy(sid.addFiles(d.paths)); });
  addEventListener('contextmenu', (e) => { if (!e.target.closest('#log, .msg')) e.preventDefault(); });
  addEventListener('keydown', (e) => { if (e.key === 'F5' || (e.ctrlKey && 'rRpP'.includes(e.key))) e.preventDefault(); });
  sid.on('encode', onEncode); sid.on('update', onUpdate);
  paint(); paintUpdate();
  if (i.selftest) { window.__added = added; document.body.append(el('script', { src: 'selftest.js' })); }
})();
