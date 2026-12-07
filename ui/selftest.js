'use strict';
// 자동 배포 때 설치된 프로그램을 실제로 눌러 보는 점검
(async () => {
  const { invoke } = window.__TAURI__.core, $ = (s) => document.querySelector(s);
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const until = async (name, f, ms) => { for (const t = Date.now(); !f();) { if (Date.now() - t > ms) throw new Error('시간 초과: ' + name); await wait(150); } };
  const shot = async (name) => { await wait(700); await invoke('selftest_shot', { name }); };
  const result = { ok: false };
  try {
    await document.fonts.ready;
    await shot('0-empty');
    await window.__added(await invoke('selftest_prepare'));
    await until('영상 2개', () => document.querySelectorAll('.thumb[data-id]').length === 2, 20000);
    result.font = document.fonts.check('16px "IBM Plex Sans KR"', '가');
    result.overflow = [...document.querySelectorAll('.panel, .left')].filter((e) => e.clientWidth && e.scrollHeight > e.clientHeight + 1).map((e) => e.className);
    await shot('1-ready');
    $('#start').click();
    await until('로그', () => $('#log').children.length > 4, 60000);
    await shot('2-run');
    await until('완료', () => document.body.dataset.stage === 'done', 300000);
    await shot('3-done');
    $('#kakao').click();
    const room = () => [...document.querySelectorAll('#rooms label')].find((l) => l.textContent === '테스트 거래처');
    await until('채팅방 목록', room, 15000);
    result.rooms = [...document.querySelectorAll('#rooms label')].map((l) => l.textContent);
    if (!$('#send').disabled) throw new Error('방을 고르기 전에 보내기가 켜져 있음');
    room().querySelector('input').click();
    await shot('4-rooms');
    $('#send').click();
    await until('전송', () => $('#sendMsg').textContent.includes('보냈습니다') || $('#sendMsg').className === 'bad', 40000);
    await shot('5-sent');
    if ($('#sendMsg').className === 'bad') throw new Error($('#sendMsg').textContent);
    $('#settings').click();
    await shot('6-settings');
    if (window.__errors.length) throw new Error(window.__errors.join('; '));
    if (result.overflow.length) throw new Error('잘린 영역: ' + result.overflow);
    result.ok = true;
  } catch (e) { result.error = String(e?.message ?? e); }
  invoke('selftest_done', { result });
})();
