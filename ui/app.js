'use strict';
window.__errors = [];
addEventListener('error', (e) => window.__errors.push(e.message));
addEventListener('unhandledrejection', (e) => window.__errors.push(String(e.reason)));

const $ = (s) => document.querySelector(s), $$ = (s) => [...document.querySelectorAll(s)], B = document.body;
const el = (tag, props = {}, ...kids) => { const e = Object.assign(document.createElement(tag), props); e.append(...kids); return e; };
const size = (b) => b >= 999.5e6 ? (b / 1e9).toFixed(1) + 'GB' : b >= 9.95e6 ? Math.round(b / 1e6) + 'MB' : b >= 1e6 ? (b / 1e6).toFixed(1) + 'MB' : Math.max(1, Math.round(b / 1e3)) + 'KB';
const clock = (s) => { s = Math.round(s); return s >= 3600 ? `${Math.floor(s / 3600)}시간 ${Math.floor(s % 3600 / 60)}분` : s >= 60 ? `${Math.floor(s / 60)}분 ${s % 60}초` : `${s}초`; };
const num = (n) => Math.round(n).toLocaleString('ko-KR'), base = (p) => p.split(/[\\/]/).pop();

const ICON = {
  mail: 'M4 4.5h14a1.5 1.5 0 0 1 1.5 1.5v10a1.5 1.5 0 0 1-1.5 1.5H4A1.5 1.5 0 0 1 2.5 16V6A1.5 1.5 0 0 1 4 4.5zM3 6l8 6 8-6',
  global: 'M11 2.5a8.5 8.5 0 1 0 0 17a8.5 8.5 0 1 0 0-17zM2.5 11h17M11 2.5c5 5 5 12 0 17M11 2.5c-5 5-5 12 0 17',
  std: 'M4 4h14a1.5 1.5 0 0 1 1.5 1.5v11A1.5 1.5 0 0 1 18 18H4a1.5 1.5 0 0 1-1.5-1.5v-11A1.5 1.5 0 0 1 4 4zM9 8l5 3-5 3z',
  master: 'M11 2.5l7.5 4v9L11 19.5l-7.5-4v-9zM3.5 6.5l7.5 4 7.5-4M11 10.5v9',
  folder: 'M2.5 6.5A1.5 1.5 0 0 1 4 5h4.2l2 2.3H18a1.5 1.5 0 0 1 1.5 1.5V16a1.5 1.5 0 0 1-1.5 1.5H4A1.5 1.5 0 0 1 2.5 16z',
};
const svg = (d) => { const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg'); s.setAttribute('viewBox', '0 0 22 22'); s.setAttribute('class', 'ic'); s.setAttribute('aria-hidden', 'true'); const p = document.createElementNS(s.namespaceURI, 'path'); p.setAttribute('d', d); s.append(p); return s; };
const PRESETS = [
  ['kakao', '카톡 전송용', '파일당 300MB 이하'], ['mail', '메일', '대용량 첨부, 2GB 이하'], ['global', '해외 전송용', '느린 인터넷용 작은 용량'],
  ['std', '표준', '원본 해상도, 높은 화질'], ['master', '납품용', '화질과 소리 모두 무손실'],
];

const st = { files: [], job: [], hero: null, set: {}, est: null, cur: null, prog: null, logs: [], version: '', update: { stage: 'idle' }, finish: null, mark: '' };
const running = () => B.dataset.job === 'run';
const tab = (t) => { B.dataset.tab = t; for (const b of $$('#tabs button')) b.setAttribute('aria-selected', b.dataset.tab === t); if (t === 'his') paintHistory(); if (t === 'enc') fit(); };
const save = (k, v) => { st.set[k] = v; return sid.setSetting(k, v); };
const say = (t, bad = true) => { $('#msg').textContent = t; $('#msg').className = bad ? 'bad' : ''; };

/* 인코딩 탭 */
function buildPresets() {
  for (const [id, name, desc] of PRESETS) {
    const input = el('input', { type: 'radio', name: 'preset', value: id, onchange: () => { save('preset', id); paint(); } });
    const ico = id === 'kakao' ? el('img', { className: 'ico', src: 'assets/kakaotalk.png', alt: '' }) : el('span', { className: 'ico' }, svg(ICON[id]));
    const title = el('b'); if (id === 'mail') title.append(el('img', { src: 'assets/naver.png', alt: '네이버' })); title.append(name);
    const l = el('label', { className: 'preset' }, input, ico, el('span', { className: 'txt' }, title, el('small', { textContent: desc })), el('span', { className: 'sz' }));
    l.dataset.id = id; $('#presets').append(l);
  }
}
const estOf = (id) => !st.est ? 0 : id === 'kakao' ? st.est.kakao[st.set.mode] : st.est[id];
const hero = () => st.files.find((f) => f.id === st.hero);
function paint() {
  const { files, set } = st;
  B.classList.toggle('empty', !files.length);
  if (!hero()) st.hero = files[0]?.id ?? null;
  const h = hero();
  if (h) { if ($('#heroImg').getAttribute('src') !== h.thumb) $('#heroImg').src = h.thumb; $('#heroName').textContent = $('#heroName').title = h.name; $('#heroInfo').textContent = `${clock(h.duration)}, ${size(h.size)}, ${h.audio ? '소리 있음' : '소리 없음'}`; }
  for (const f of files) f.btn.setAttribute('aria-pressed', f.id === st.hero);
  for (const l of $$('.preset')) { const on = l.dataset.id === set.preset; l.classList.toggle('on', on); l.querySelector('input').checked = on; l.querySelector('.sz').textContent = files.length ? size(estOf(l.dataset.id)) : ''; }
  for (const s of $$('.seg')) for (const b of s.querySelectorAll('button')) b.setAttribute('aria-checked', b.dataset.v === set[s.dataset.key]);
  $('.seg[data-key=mode]').hidden = set.preset !== 'kakao';
  for (const k of ['size', 'op', 'vol']) { const i = $('#' + k); i.value = set[k]; i.nextElementSibling.textContent = set[k] + '%'; }
  $('#auName').textContent = set.audioFile ? base(set.audioFile) : '소리 파일을 골라 주세요';
  const logo = set.wm === 'logo', src = logo ? 'assets/sid-logo.png' : st.mark;
  $('#wmName').textContent = logo ? 'SID 로고' : set.wmFile ? base(set.wmFile) : '이미지를 골라 주세요'; $('#wmPick').hidden = logo;
  for (const i of [$('#wmThumb'), $('#wmImg')]) if (src) { if (i.getAttribute('src') !== src) i.src = src; } else i.removeAttribute('src');
  const w = $('#wmImg'); w.hidden = set.wm === 'none' || !src;
  // 여백은 엔진과 같이 가로의 3%
  Object.assign(w.style, { width: set.size + '%', opacity: set.op / 100, left: '', right: '', top: '', bottom: '', transform: '' });
  const g = Math.round(($('#frame').clientWidth || 0) * .03) + 'px';
  if (set.spot === 'c') Object.assign(w.style, { left: '50%', top: '50%', transform: 'translate(-50%,-50%)' });
  else { w.style[set.spot[1] === 'l' ? 'left' : 'right'] = g; w.style[set.spot[0] === 't' ? 'top' : 'bottom'] = g; }
  const opt = $('#dir option[value=custom]'); opt.hidden = !set.dir; opt.textContent = set.dir || ''; $('#dir').value = set.useDir && set.dir ? 'custom' : 'same'; $('#dir').title = set.useDir ? set.dir : '';
  $('#start').disabled = !files.length || running(); $('#start span').textContent = running() ? '인코딩 중' : files.length ? `영상 ${files.length}개 인코딩 시작` : '인코딩 시작';
}
/** 미리보기를 영상 비율대로 */
function fit() {
  const h = hero(), box = $('#hero'); if (!h || !box.clientWidth) return;
  const k = Math.min(box.clientWidth / h.w, box.clientHeight / h.h);
  Object.assign($('#frame').style, { width: h.w * k + 'px', height: h.h * k + 'px' });
  paint();
}
const refresh = async () => { st.est = await sid.estimate(st.files.map((f) => f.id)); paint(); fit(); };
async function added({ added: list, errors, need = [] }) {
  for (const f of list) {
    f.btn = el('button', { type: 'button', className: 'thumb', title: f.name, onclick: () => { st.hero = f.id; paint(); fit(); } }, el('span', { className: 'pic' }, ...(f.thumb ? [el('img', { src: f.thumb, alt: '' })] : [])), el('b', { textContent: f.name.replace(/\.[^.]+$/, '') }));
    f.btn.dataset.id = f.id;
    const x = el('button', { type: 'button', className: 'x', textContent: '×', onclick: () => drop([f]) }); x.setAttribute('aria-label', f.name + ' 빼기');
    f.cell = el('div', { className: 'cell' }, f.btn, x); $('#strip').insertBefore(f.cell, $('#addCell')); st.files.push(f);
  }
  say(errors.join('\n'));
  if (list.length) { st.hero = list[0].id; tab('enc'); }
  await refresh();
  if (need.length) openAddons(need);
}
async function drop(list) { if (running()) return; for (const f of list) { st.files = st.files.filter((y) => y !== f); f.cell.remove(); await sid.removeFile(f.id); } say(''); refresh(); }
const busy = async (p) => { if (running()) return; say('파일을 읽는 중입니다', false); try { await added(await p); } catch { say('파일을 읽지 못했습니다'); } };
const sub = (name) => { for (const k of ['Main', 'Wm', 'Audio']) $('#opt' + k).hidden = k !== name; };
async function choose(key, v) {
  await save(key, v);
  if (key === 'wm') { if (v === 'file' && !st.set.wmFile) await pickMark(); if (v !== 'none') sub('Wm'); refresh(); }
  if (key === 'audio' && v === 'add') { sub('Audio'); if (!st.set.audioFile) pickAudio(); }
  paint();
}
async function pickMark() { $('#wmErr').textContent = ''; try { st.set = await sid.pickMark(); st.mark = await sid.markImage(); } catch (e) { $('#wmErr').textContent = String(e); } paint(); }
async function pickAudio() { $('#auErr').textContent = ''; try { st.set = await sid.pickAudio(); } catch (e) { $('#auErr').textContent = String(e); } paint(); }
/** 파일을 고르지 않고 나가면 옵션을 원래대로 */
async function closeSub() {
  if (st.set.audio === 'add' && !st.set.audioFile) await save('audio', 'keep');
  if (st.set.wm === 'file' && !st.set.wmFile) { await save('wm', 'none'); refresh(); }
  sub('Main'); paint();
}
async function start() {
  await closeSub(); say('');
  try { await sid.start(st.files.map((f) => f.id)); } catch (e) { return say(String(e)); }
  st.logs = []; $('#log').replaceChildren(); st.prog = null; st.finish = null; st.cur = st.files[0].id;
  st.job = st.files.map((f) => ({ id: f.id, name: f.name, thumb: f.thumb, size: f.size, p: 0 }));
  $('#jobFiles').replaceChildren(...st.job.map((f) => {
    f.row = el('div', { className: 'jf' }, el('img', { src: f.thumb, alt: '', draggable: false }), el('div', {}, el('div', { className: 't' }, el('b', { textContent: f.name, title: f.name }), el('span')), el('div', { className: 'b' }, el('i'))));
    // 변환한 영상을 다른 프로그램으로 끌어다 놓기: 조금 움직이면 시작
    f.row.onpointerdown = (e) => { f.from = e.button === 0 && f.out ? [e.clientX, e.clientY] : null; };
    f.row.onpointermove = (e) => { if (f.from && e.buttons === 1 && Math.hypot(e.clientX - f.from[0], e.clientY - f.from[1]) > 5) { f.from = null; sid.drag(f.out.id); } };
    f.row.onpointerup = () => { f.from = null; };
    return f.row;
  }));
  B.dataset.job = 'run'; tab('job'); paint(); paintJob();
}

/* 작업 목록 탭 */
function paintJob() {
  const run = running(), p = st.prog, f = st.finish, i = st.job.findIndex((x) => x.id === st.cur), all = run ? (p?.overall ?? 0) * 100 : f ? 100 : 0;
  for (const j of st.job) {
    const now = run && j.id === st.cur && !j.out && !j.fail, pp = j.out ? 100 : now ? (p?.p ?? 0) * 100 : 0;
    j.row.className = 'jf' + (j.out ? ' out' : j.fail ? ' fail' : now ? ' now' : '');
    const b = j.row.querySelector('b'); if (j.out && b.textContent !== j.out.name) b.textContent = b.title = j.out.name;
    j.row.querySelector('.t span').textContent = j.out ? '완료 ' + size(j.out.size) : j.fail ? '실패' : now ? Math.floor(pp) + '%' : '대기'; j.row.querySelector('i').style.width = pp + '%';
  }
  $('#total .pbar i').style.width = all + '%'; $('#total .pbar').setAttribute('aria-valuenow', Math.floor(all)); $('#pct').textContent = Math.floor(all);
  const orig = st.job.reduce((a, x) => a + x.size, 0);
  if (run) {
    const left = p && p.overall > 0.02 ? p.elapsed / p.overall * (1 - p.overall) : null;
    $('#jobTitle').textContent = `영상 ${st.job.length}개 중 ${i + 1}번째 인코딩 중`; $('#jobSub').textContent = st.job[i]?.name ?? ''; $('#remain').textContent = left === null ? '남은 시간 계산 중' : '남은 시간 ' + clock(left);
    stats([['프레임', p?.frames ? `${num(p.frame)}/${num(p.frames)}` : '-'], ['속도', p?.speed ? p.speed + '배속' : '-'], ['저장됨', p?.bytes ? size(p.bytes) : '-']]);
  } else if (f) {
    $('#jobTitle').textContent = !f.ok ? '변환하지 못했습니다' : f.failed ? `영상 ${f.ok}개를 변환하고 ${f.failed}개는 실패했습니다` : `영상 ${f.ok}개를 모두 변환했습니다`;
    $('#jobSub').textContent = f.ok ? `원본 ${size(orig)}, 변환 후 ${size(f.total)}. 아래 영상을 다른 창으로 끌어다 놓을 수 있습니다.` : '오른쪽 로그에서 이유를 확인하세요.'; $('#remain').textContent = '걸린 시간 ' + clock(f.seconds);
    stats([['성공', f.ok + '개'], ['실패', f.failed + '개'], ['저장 용량', f.ok ? size(f.total) : '-']]);
    $('#openDir').disabled = !f.ok;
  }
}
function stats(list) { const box = $('#stats'); while (box.children.length < list.length) box.append(el('div', {}, el('span'), el('b'))); list.forEach(([k, v], i) => { box.children[i].firstChild.textContent = k; box.children[i].lastChild.textContent = v; }); }
function addLog({ tag, text }) {
  const time = new Date().toTimeString().slice(0, 8), box = $('#log'), top = box.scrollTop;
  st.logs.push(`${time} [${tag}] ${text}`);
  box.prepend(el('div', { className: 'line ' + tag }, el('time', { textContent: time }), el('b', { textContent: tag }), el('span', { textContent: text })));
  if (top > 4) box.scrollTop = top + box.firstChild.offsetHeight;
}
function onEncode(e) {
  if (e.type === 'log') return addLog(e);
  const f = st.job.find((x) => x.id === e.id);
  if (e.type === 'file') { st.cur = e.id; st.prog = { ...(st.prog ?? { overall: 0, elapsed: 0 }), p: 0, frame: 0, frames: 0, speed: 0, bytes: 0 }; }
  if (e.type === 'progress') { if (e.id !== st.cur) return; st.prog = e; }
  if (e.type === 'fileDone' && f) f.out = { id: e.out, name: e.name, size: e.size };
  if (e.type === 'fileFail' && f) f.fail = true;
  if (e.type === 'done') { st.finish = e; st.cur = null; B.dataset.job = 'done'; }
  if (e.type === 'cancelled') { B.dataset.job = ''; $('#stopDlg').close(); tab('enc'); }
  if (e.type === 'done') $('#stopDlg').close();
  paintJob();
  if (['done', 'cancelled'].includes(e.type)) { paint(); onUpdate({}); if (B.dataset.tab === 'his') paintHistory(); }
}
const outs = () => st.job.filter((f) => f.out).map((f) => f.out.id);

/* 완료 내역 탭 */
async function paintHistory() {
  const list = await sid.history(), day = (t) => new Date(t).toDateString(), today = day(Date.now()), yest = day(Date.now() - 864e5);
  const when = (t) => { const d = new Date(t), hm = `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`; return (day(t) === today ? '오늘 ' : day(t) === yest ? '어제 ' : `${d.getMonth() + 1}월 ${d.getDate()}일 `) + hm; };
  $('#hisList').classList.toggle('center', !list.length);
  $('#hisList').replaceChildren(...(list.length ? list.map((h) => {
    const open = el('button', { className: 'white', onclick: () => sid.openOut(h.id) }, svg(ICON.folder), '폴더 열기');
    return el('div', { className: 'h' + (h.exists ? '' : ' gone') }, el('img', { className: 'p', src: h.thumb, alt: '' }), el('div', {}, el('b', { textContent: h.name, title: h.name }), el('span', { textContent: h.exists ? when(h.time) : '파일이 옮겨졌거나 지워졌습니다' })), el('span', { className: 'pn', textContent: h.preset }), el('span', { className: 'ps', textContent: size(h.size) }), open);
  }) : [el('h1', { textContent: '완료한 작업이 없습니다' }), el('p', { textContent: '변환한 영상이 여기에 쌓입니다.' })]));
}

/* 설정과 업데이트 */
let countdown = null, timer = null;
function paintUpdate() {
  const u = st.update, s = u.stage, v = st.version, inst = s === 'install', done = s === 'done', run = running();
  $('#newver').hidden = !u.version || !['found', 'install', 'done'].includes(s); $('#newver .pill').textContent = '새 버전 ' + (u.version ?? '');
  const T = {
    idle: ['설정', '업데이트는 누를 때만 설치합니다.', '업데이트 확인'], check: ['새 버전을 조회하고 있습니다', '잠시만 기다려 주세요.', ''], latest: ['최신 버전입니다', '업데이트는 누를 때만 설치합니다.', '업데이트 확인'],
    found: ['새 버전이 있습니다', `지금 ${v}을 쓰고 있습니다.${u.size ? ` 내려받을 크기는 ${size(u.size)}입니다.` : ''}`, `${u.version} 설치`],
    install: ['업데이트를 내려받고 있습니다', '끝나면 설치하고 다시 시작합니다.', ''], done: ['설치할 준비를 마쳤습니다', `${countdown ?? 5}초 뒤에 설치하고 다시 시작합니다.`, '지금 다시 시작'],
  }[s];
  $('#uBig').textContent = inst ? Math.floor(u.percent ?? 0) + '%' : done || s === 'found' ? u.version : v; $('#uLabel').textContent = inst ? `${v}에서 ${u.version}으로` : s === 'found' || done ? '새 버전' : '현재 버전';
  $('#uTitle').textContent = T[0]; $('#uDesc').textContent = u.error || (run && (s === 'found' || done) ? '인코딩이 끝난 뒤에 설치할 수 있습니다.' : T[1]);
  $('#uBtn').textContent = T[2]; $('#uBtn').hidden = !T[2]; $('#uBtn').disabled = run && ['found', 'done'].includes(s); $('#setBack').hidden = inst || done && !run;
  $('#uNotes').hidden = s !== 'found' || !u.notes?.length; $('#uNotes ul').replaceChildren(...(u.notes ?? []).map((n) => el('li', { textContent: n }))); $('#uBar').hidden = !(inst || done); $('#uOpts').hidden = inst || done;
  const p = done ? 100 : u.percent ?? 0; $('#uBar .pbar i').style.width = p + '%'; $('#grow').style.clipPath = inst ? `inset(${100 - p}% 0 0 0)` : 'none';
  const steps = [['다운로드', done ? '완료' : `${size(u.got || 1)} / ${size(u.size || 1)}`, done], ['파일 검증', done ? '완료' : '대기', done], ['설치 후 다시 시작', done && !run ? `${countdown ?? 5}초` : '대기', false]];
  $('#uSteps').replaceChildren(...steps.map(([a, b, f], i) => el('li', { className: f ? 'fin' : (inst && i === 0) || (done && i === 2) ? 'now' : '' }, el('span', { textContent: a }), el('span', { textContent: b }))));
}
function tick() {
  if (st.update.stage !== 'done' || running()) { clearInterval(timer); timer = null; countdown = null; return paintUpdate(); }
  if (--countdown <= 0) { clearInterval(timer); timer = null; sid.restart(); return; }
  paintUpdate();
}
function onUpdate(u) {
  st.update = { ...st.update, ...u };
  if (st.update.stage === 'done' && !timer && !running()) { countdown = 5; timer = setInterval(tick, 1000); }
  paintUpdate();
}
/* 추가 기능: 기본 설치에 없는 기능은 필요할 때 받음 */
const ad = { list: [], got: {}, err: {}, need: [] };
async function loadAddons() {
  const r = await sid.addons(); ad.list = r.list; ad.error = r.error; paintAddons();
}
function paintAddons() {
  const n = ad.list.filter((a) => a.installed);
  $('#addonsSum').textContent = n.length ? `${n.length}개 설치됨` : '';
  const need = ad.need.length;
  $('#addWhy').textContent = need ? `${base(ad.need[0])}${need > 1 ? ` 외 ${need - 1}개` : ''}는 기본 기능으로 읽을 수 없는 형식입니다. 고급 코덱 팩을 받으면 바로 이어서 추가합니다.` : '필요한 기능만 받아서 씁니다. 기본 설치는 가볍게 유지합니다.';
  const shown = need ? ad.list.filter((a) => a.id === 'codecs') : ad.list;
  $('#addList').replaceChildren(...(shown.length ? shown.map((a) => {
    const g = ad.got[a.id], busy = a.getting || g;
    const btn = el('button', { type: 'button', className: a.installed && !a.old ? 'white sm' : 'green', textContent: busy ? '받는 중' : a.installed ? (a.old ? '새 버전 받기' : '삭제') : `받기 (${size(a.size)})`, disabled: !!busy || running() });
    btn.onclick = () => a.installed && !a.old ? removeAddon(a) : getAddon(a);
    const kids = [el('div', { className: 't' }, el('b', { textContent: a.name }), ...(a.installed ? [el('span', { className: 'tag', textContent: '설치됨' })] : []), btn), el('p', { textContent: a.desc })];
    if (g) { const bar = el('div', { className: 'pbar' }, el('i')); bar.firstChild.style.width = Math.min(100, g.got * 100 / (g.size || 1)) + '%'; kids.push(bar, el('div', { className: 'st', textContent: `${size(g.got || 1)} / ${size(g.size || 1)}` })); }
    else if (a.installed) kids.push(el('div', { className: 'st', textContent: `차지하는 용량 ${size(a.used || 1)}` }));
    if (ad.err[a.id]) kids.push(el('div', { className: 'st err', textContent: ad.err[a.id] }));
    return el('div', { className: 'ad' }, ...kids);
  }) : [el('div', { className: 'none', textContent: ad.error || '받을 수 있는 추가 기능이 없습니다.' })]));
}
async function openAddons(need = []) {
  ad.need = need; $('#addList').replaceChildren(el('div', { className: 'none', textContent: '목록을 불러오는 중입니다' })); paintAddons();
  if (!$('#addDlg').open) $('#addDlg').showModal();
  await loadAddons();
}
async function getAddon(a) {
  ad.err[a.id] = ''; ad.got[a.id] = { got: 0, size: a.size }; paintAddons();
  try { await sid.installAddon(a.id); } catch (e) { ad.err[a.id] = String(e); }
  delete ad.got[a.id]; await loadAddons();
  if (!ad.err[a.id] && a.id === 'codecs' && ad.need.length) { const n = ad.need; ad.need = []; $('#addDlg').close(); busy(sid.addFiles(n)); }
}
async function removeAddon(a) { ad.err[a.id] = ''; try { await sid.removeAddon(a.id); } catch (e) { ad.err[a.id] = String(e); } await loadAddons(); }
function onAddon(e) {
  if (e.done) { if (e.error) ad.err[e.id] = e.error; return; }
  ad.got[e.id] = { got: e.got, size: e.size }; paintAddons();
}

const view = (v) => { B.dataset.view = v; paintUpdate(); if (v === 'main') fit(); };

(async () => {
  const i = await sid.init();
  Object.assign(st, { set: i.settings, version: i.version, update: i.update });
  if (st.set.wmFile) sid.markImage().then((m) => { st.mark = m; if (!m) st.set.wmFile = ''; paint(); });
  buildPresets();
  $('#strip').append(el('div', { id: 'addCell', className: 'cell' }, el('button', { type: 'button', className: 'thumb', onclick: () => busy(sid.pickFiles()) }, el('span', { className: 'pic plus' }, svg('M11 4v14M4 11h14')), el('b', { textContent: '추가' }))));
  const click = (s, f) => $$(s).forEach((b) => { b.onclick = f; });
  click('#addFile', () => busy(sid.pickFiles())); click('#addDir', () => busy(sid.pickFolder())); click('#start', start);
  click('#tabs button', (e) => tab(e.currentTarget.dataset.tab)); click('.win', (e) => sid.win(e.currentTarget.dataset.win)); click('.seg button', (e) => choose(e.currentTarget.closest('.seg').dataset.key, e.currentTarget.dataset.v));
  click('.back', closeSub); click('.back2', closeSub); click('#wmPick', pickMark); click('#auPick', pickAudio);
  for (const k of ['size', 'op', 'vol']) { $('#' + k).oninput = (e) => { st.set[k] = +e.target.value; paint(); }; $('#' + k).onchange = (e) => save(k, +e.target.value); }
  click('#pickDir', async () => { st.set = await sid.pickDir(); paint(); }); $('#dir').onchange = (e) => { save('useDir', e.target.value === 'custom'); paint(); };
  click('#stop', () => $('#stopDlg').showModal()); click('#stopNo', () => $('#stopDlg').close()); click('#stopYes', () => sid.cancel());
  click('.savelog', () => { const d = new Date(), z = (n) => String(n).padStart(2, '0'); sid.saveLog(`SID Encoder 로그 ${d.getFullYear()}-${z(d.getMonth() + 1)}-${z(d.getDate())} ${z(d.getHours())}${z(d.getMinutes())}.txt`, st.logs.join('\n')); });
  click('#again', async () => { B.dataset.job = ''; st.finish = null; tab('enc'); await drop([...st.files]); }); click('#openDir', () => sid.openOut(outs()[0]));
  click('#settings', () => view('set')); click('#newver', () => view('set')); click('#setBack', () => view('main')); click('#help', () => $('#helpDlg').showModal()); click('#helpClose', () => $('#helpDlg').close());
  click('#uBtn', () => ({ idle: sid.checkUpdate, latest: sid.checkUpdate, found: sid.installUpdate, done: sid.restart })[st.update.stage]?.());
  $('#optNotify').checked = st.set.notify; $('#optNotify').onchange = (e) => save('notify', e.target.checked); $('#optGpu').checked = st.set.gpu; $('#optGpu').onchange = (e) => save('gpu', e.target.checked); $('#optFps').value = st.set.fps; $('#optFps').onchange = (e) => save('fps', Number(e.target.value));
  const canDrop = () => !running() && B.dataset.view === 'main' && B.dataset.tab === 'enc' && !document.querySelector('dialog[open]');
  sid.on('tauri://drag-enter', (d) => B.classList.toggle('dragover', canDrop() && !!d.paths?.length)); sid.on('tauri://drag-leave', () => B.classList.remove('dragover'));
  sid.on('tauri://drag-drop', (d) => { B.classList.remove('dragover'); if (canDrop() && d.paths?.length) busy(sid.addFiles(d.paths)); });
  addEventListener('contextmenu', (e) => { if (!e.target.closest('#log, #msg')) e.preventDefault(); });
  addEventListener('keydown', (e) => { if (e.key === 'F5' || (e.ctrlKey && 'rRpP'.includes(e.key))) e.preventDefault(); });
  addEventListener('resize', fit);
  sid.on('encode', onEncode); sid.on('update', onUpdate); sid.on('addon', onAddon);
  click('#addonsBtn', () => openAddons()); click('#addClose', () => { ad.need = []; $('#addDlg').close(); });
  loadAddons().catch(() => {});
  tab('enc'); paint(); paintUpdate();
  if (i.selftest) { window.__added = added; B.append(el('script', { src: 'selftest.js' })); }
})();
