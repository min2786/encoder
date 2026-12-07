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
    $('#kakao').click();
    const room = (n) => [...document.querySelectorAll('#rooms label')].find((l) => l.textContent === n);
    await until('채팅방 목록', () => room('테스트 거래처') && room('확인 거래처'), 15000);
    result.rooms = [...document.querySelectorAll('#rooms label')].map((l) => l.textContent);
    if (!$('#send').disabled) throw new Error('방을 고르기 전에 보내기가 켜져 있음');
    // 테스트 거래처: 고르면 바로 전송, 확인 거래처: 확인 창이 한 번 더 뜸
    for (const n of ['테스트 거래처', '확인 거래처']) {
      room(n).querySelector('input').click();
      await shot('6-rooms-' + (n === '확인 거래처' ? 'confirm' : 'direct'));
      $('#sendMsg').textContent = '';
      $('#send').click();
      await until('전송 ' + n, () => $('#sendMsg').textContent.includes('보냈습니다') || $('#sendMsg').className === 'bad', 60000);
      if ($('#sendMsg').className === 'bad') await shot('9-kakao-error');
      if ($('#sendMsg').className === 'bad') throw new Error(n + ': ' + $('#sendMsg').textContent);
      await wait(800);
    }
    $('#kkClose').click();
    $('#tabs button[data-tab=his]').click();
    await until('완료 내역', () => document.querySelectorAll('.h').length === 2, 5000);
    await shot('7-history');
    $('#settings').click(); await shot('8-settings');
    if (window.__errors.length) throw new Error(window.__errors.join('; '));
    if (bad.size) throw new Error('잘린 영역: ' + [...bad].join(' | '));
    result.ok = true;
  } catch (e) { result.error = String(e?.message ?? e); }
  invoke('selftest_done', { result });
})();
