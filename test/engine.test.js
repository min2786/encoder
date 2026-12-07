'use strict';
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { makePlan, estimate, fit, KAKAO_LIMIT } = require('../src/presets');
const E = require('../src/engine');

const vendor = path.join(__dirname, '..', 'vendor', 'ffmpeg');
if (process.platform === 'win32' && fs.existsSync(vendor)) E.setBinDir(vendor);
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'sid 테스트 100% '));
test.after(() => fs.rmSync(dir, { recursive: true, force: true, maxRetries: 5 }));
const ff = (...a) => E.run(E.bins().ffmpeg, ['-v', 'error', '-y', ...a]);
const p = (n) => path.join(dir, n);
const src = (s = '640x360', d = 2) => ['-f', 'lavfi', '-i', `testsrc2=s=${s}:r=30:d=${d}`];
const snd = (d = 2) => ['-f', 'lavfi', '-i', `sine=f=440:d=${d}`];
const base = { kind: 'video', codec: 'prores', pixFmt: 'yuv422p10le', w: 3840, h: 2160, fps: 30, duration: 60, size: 5e9, bitrate: 7e8, audio: { codec: 'pcm_s16le', channels: 2 }, bits: 10 };

test('1080p로 줄이되 키우지 않는다', () => {
  assert.deepEqual(fit(3840, 2160, 1080), { w: 1920, h: 1080 });
  assert.deepEqual(fit(2160, 3840, 1080), { w: 1080, h: 1920 });
  assert.deepEqual(fit(1280, 720, 1080), { w: 1280, h: 720 });
});
test('긴 4K 영상은 카톡 한도에 맞춰 해상도를 낮춘다', () => {
  const pl = makePlan('kakao', 'quality', { ...base, duration: 1200 });
  assert.ok(pl.twoPass && Math.min(pl.size.w, pl.size.h) <= 1080);
  assert.ok((pl.twoPass + pl.audioRate) * 1200 / 8 <= KAKAO_LIMIT);
  assert.equal(makePlan('kakao', 'quality', base).size.w, 3840);
});
test('예상 용량은 한도를 넘지 않는다', () => {
  for (const d of [5, 60, 3600]) assert.ok(estimate('kakao', 'quality', { ...base, duration: d }) <= KAKAO_LIMIT);
});
test('이름이 겹치면 번호를 붙인다', () => {
  const used = new Set([p('a_변환.mp4')]);
  assert.equal(E.outputPath({ path: p('a.mov'), name: 'a.mov' }, null, '.mp4', (f) => used.has(f)), p('a_변환_2.mp4'));
});
test('빠진 프레임을 찾는다', () => {
  const [g] = E.groupSequences(['s_0001.png', 's_0002.png', 's_0004.png']);
  assert.deepEqual(g.missing, [3]);
});

for (const [id, mode] of [['kakao', 'quality'], ['kakao', 'speed'], ['mail'], ['global'], ['std'], ['master']]) {
  test(`인코딩: ${id} ${mode ?? ''}`, { timeout: 180000 }, async () => {
    const f = p(`제품 영상 ${id}${mode ?? ''}.mov`);
    await ff(...src('2560x1440'), ...snd(), '-c:v', 'prores_ks', '-c:a', 'pcm_s16le', '-shortest', f);
    const { items: [info] } = await E.collect([f]);
    const logs = [], prog = [];
    const r = await E.encode(info, { preset: id, mode }, { log: (t, x) => logs.push(`${t} ${x}`), progress: (x) => prog.push(x.p) });
    assert.ok(r.out.endsWith(id === 'master' ? '_변환.mov' : '_변환.mp4'));
    const o = await E.probe(r.out);
    assert.equal(o.audio.codec, id === 'master' ? 'pcm_s24le' : 'aac');
    assert.equal(o.codec, { global: 'hevc', master: 'prores' }[id] ?? 'h264');
    assert.equal(o.h, id === 'global' || mode === 'speed' ? 1080 : 1440);
    assert.ok(prog.every((x, i) => x >= 0 && x <= 1) && prog.at(-1) === 1);
    assert.ok(logs.some((l) => l.startsWith('검사') && l.includes('일치')), logs.join('\n'));
    if (mode === 'speed') assert.ok(logs.some((l) => /화질 (점수|유사도).*통과/.test(l)), logs.join('\n'));
    assert.deepEqual(fs.readdirSync(dir).filter((n) => n.startsWith('.sid_')), []);
  });
}
test('소리 없는 영상과 무음 트랙은 소리를 뺀다', async () => {
  await ff(...src(), p('mute.mov'));
  await ff(...src(), '-f', 'lavfi', '-i', 'anullsrc=d=2', '-shortest', p('silent.mov'));
  for (const n of ['mute.mov', 'silent.mov']) {
    const { items: [i] } = await E.collect([p(n)]);
    const r = await E.encode(i, { preset: 'std' });
    assert.equal((await E.probe(r.out)).audio, null);
  }
});
test('한도를 넘으면 두 번 나눠 인코딩해 맞춘다', { timeout: 120000 }, async () => {
  await ff('-f', 'lavfi', '-i', 'testsrc2=s=1280x720:r=30:d=4,noise=alls=40:allf=t', '-c:v', 'mpeg4', '-q:v', '1', p('noise.avi'));
  const { items: [i] } = await E.collect([p('noise.avi')]);
  const pm = require('../src/presets'), keep = pm.makePlan;
  const logs = [];
  const f = require.resolve('../src/engine');
  pm.makePlan = (...a) => ({ ...keep(...a), limit: 1.5e6 });
  delete require.cache[f];
  const E2 = require('../src/engine'); if (process.platform === 'win32' && fs.existsSync(vendor)) E2.setBinDir(vendor);
  const r = await E2.encode(i, { preset: 'mail' }, { log: (t, x) => logs.push(t + ' ' + x) });
  pm.makePlan = keep; delete require.cache[f];
  assert.ok(r.size <= 1.5e6, `${r.size}\n${logs.join('\n')}`);
});
test('이미 알맞은 MP4는 카톡 화질 우선에서 그대로 담는다', async () => {
  await ff(...src(), ...snd(), '-pix_fmt', 'yuv420p', '-c:a', 'aac', '-shortest', p('ok.mp4'));
  const { items: [i] } = await E.collect([p('ok.mp4')]);
  assert.equal(makePlan('kakao', 'quality', i).video, 'copy');
  await E.encode(i, { preset: 'kakao' });
});
test('투명 PNG 시퀀스: MP4 색상 정보와 무손실 납품', { timeout: 60000 }, async () => {
  const d = p('렌더'); fs.mkdirSync(d);
  await ff('-f', 'lavfi', '-i', 'color=c=red@0.5:s=320x180:r=30:d=1,format=rgba', path.join(d.replace(/%/g, '%%'), 'shot_%04d.png'));
  const { items, errors } = await E.collect([d], 24);
  assert.deepEqual(errors, []); assert.equal(items[0].frames, 30); assert.equal(items[0].fps, 24);
  const a = await E.encode(items[0], { preset: 'std' });
  const c = await E.run(E.bins().ffprobe, ['-v', 'error', '-show_entries', 'stream=color_space,pix_fmt', '-of', 'csv=p=0', a.out]);
  assert.match(c.out, /yuv420p/); assert.match(c.out, /bt709/);
  const b = await E.encode(items[0], { preset: 'master' });
  const md5 = async (...i) => (await E.run(E.bins().ffmpeg, ['-v', 'error', ...i, '-pix_fmt', 'rgba', '-f', 'rawvideo', '-f', 'md5', '-'])).out;
  assert.equal(await md5(...items[0].input), await md5('-i', b.out));
});
test('취소하면 파일을 남기지 않는다', async () => {
  await ff(...src('1280x720', 20), '-c:v', 'mpeg4', p('long.avi'));
  const { items: [i] } = await E.collect([p('long.avi')]);
  const ac = new AbortController();
  await assert.rejects(E.encode(i, { preset: 'global' }, { signal: ac.signal, progress: () => ac.abort() }), (e) => e.cancelled);
  assert.ok(!fs.readdirSync(dir).some((n) => n.startsWith('.sid_') || n.startsWith('long_변환')));
});
test('잘못된 파일은 이유를 알려 준다', async () => {
  fs.writeFileSync(p('bad.mp4'), 'x'); fs.writeFileSync(p('a.txt'), 'x');
  const { items, errors } = await E.collect([p('bad.mp4'), p('a.txt')]);
  assert.equal(items.length, 0); assert.equal(errors.length, 2);
});
