'use strict';
// 자동 배포 때 설치된 프로그램을 실제로 눌러 보는 점검
(async () => {
  const { invoke } = window.__TAURI__.core, $ = (s) => document.querySelector(s);
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const until = async (name, f, ms) => { for (const t = Date.now(); !f();) { if (Date.now() - t > ms) throw new Error('시간 초과: ' + name); await wait(150); } };
  const bad = new Set();
  const shot = async (name) => {
    await wait(700);
    for (const e of document.querySelectorAll('.page main, .opts > div, .card:not(#hisList):not(#jobFiles), footer, dialog, .seg, .preset')) if (e.clientWidth && (e.scrollHeight > e.clientHeight + 1 || e.scrollWidth > e.clientWidth + 1)) bad.add(`${name}: ${e.id || e.className} ${e.scrollWidth - e.clientWidth},${e.scrollHeight - e.clientHeight}`);
    await invoke('selftest_shot', { name });
  };
  const pick = (key, v) => $(`.seg[data-key=${key}] button[data-v=${v}]`).click();
  const result = { ok: false };
  try {
    await document.fonts.ready; await wait(800);
    await shot('0-empty');
    await window.__added(await invoke('selftest_prepare'));
    await until('영상 2개', () => document.querySelectorAll('.thumb[data-id]').length === 2, 20000);
    result.font = document.fonts.check('16px "Noto Sans KR Variable"', '가');
    await shot('1-ready');
    pick('wm', 'logo'); await until('워터마크 설정', () => !$('#optWm').hidden, 5000);
    pick('spot', 'tr'); await shot('2-watermark');
    const w = $('#wmImg').getBoundingClientRect(), f = $('#frame').getBoundingClientRect();
    if (w.width < 10 || w.right > f.right || w.top < f.top) throw new Error('워터마크 미리보기 위치');
    $('#optWm .back2').click();
    pick('audio', 'none'); await wait(300);
    await shot('3-options');
    $('#start').click();
    await until('로그', () => $('#log').children.length > 5, 60000);
    await until('진행', () => +$('#pct').textContent > 12, 60000);
    await shot('4-run');
    await until('완료', () => document.body.dataset.job === 'done', 300000);
    await shot('5-done');
    const log = $('#log').textContent;
    if (!log.includes('워터마크를 넣습니다') || !log.includes('소리를 제외합니다')) throw new Error('옵션이 적용되지 않음');
    $('#tabs button[data-tab=his]').click();
    await until('완료 내역', () => document.querySelectorAll('.h').length === 2, 5000);
    await shot('6-history');
    // 기본 기능으로 못 읽는 영상 → 고급 코덱 팩을 받고 이어서 추가
    const sample = await invoke('selftest_sample');
    if (sample) {
      $('#tabs button[data-tab=enc]').click();
      await window.__added(await window.sid.addFiles([sample]));
      await until('추가 기능 창', () => $('#addDlg').open && $('#addList .ad button.green'), 30000);
      await shot('7-addon-ask');
      $('#addList .ad button.green').click();
      await until('팩 받는 중', () => $('#addList .pbar') || !$('#addDlg').open, 60000);
      await shot('8-addon-get');
      await until('팩으로 추가', () => document.querySelectorAll('.thumb[data-id]').length === 3, 600000);
      result.pack = true;
      await shot('9-addon-added');
    }
    $('#settings').click(); await shot('10-settings');
    if (sample) { $('#addonsBtn').click(); await until('설치됨', () => $('#addList .tag'), 30000); await shot('11-addons'); $('#addClose').click(); }
    if (window.__errors.length) throw new Error(window.__errors.join('; '));
    if (bad.size) throw new Error('잘린 영역: ' + [...bad].join(' | '));
    result.ok = true;
  } catch (e) { result.error = String(e?.message ?? e); }
  invoke('selftest_done', { result });
})();
