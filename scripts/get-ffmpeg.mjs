// 윈도우용 FFmpeg(GPL, 공유 빌드)를 받아 체크섬을 확인하고 풉니다. 고급 코덱 팩으로 씁니다.
// 사용: node scripts/get-ffmpeg.mjs vendor/pack
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { pipeline } from 'node:stream/promises';

const BASE = 'https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/';
const get = async (name) => {
  const res = await fetch(BASE + name);
  if (!res.ok) throw new Error(`${name}: HTTP ${res.status}`);
  return res;
};

const ver = (n) => n.match(/-n(\d+)\.(\d+)-/).slice(1).map(Number);
const list = (await (await get('checksums.sha256')).text()).split('\n')
  .map((l) => l.trim().split(/\s+/))
  .filter(([, n]) => /^ffmpeg-n\d+\.\d+-latest-win64-gpl-shared-/.test(n ?? ''))
  .sort((a, b) => { const x = ver(a[1]), y = ver(b[1]); return x[0] - y[0] || x[1] - y[1]; });
if (!list.length) throw new Error('FFmpeg 안정판을 찾지 못했습니다');
const [sha, name] = list[0]; // 유지보수 중인 안정판 가운데 가장 오래 검증된 쪽

fs.mkdirSync('vendor', { recursive: true });
const zip = path.join('vendor', 'ffmpeg.zip');
await pipeline((await get(name)).body, fs.createWriteStream(zip));
const hash = createHash('sha256');
await pipeline(fs.createReadStream(zip), hash);
if (hash.digest('hex') !== sha) throw new Error('FFmpeg 체크섬이 다릅니다');

const tmp = path.join('vendor', 'unzip'), out = process.argv[2] ?? path.join('vendor', 'pack');
for (const d of [tmp, out]) fs.rmSync(d, { recursive: true, force: true });
fs.mkdirSync(tmp); fs.mkdirSync(out);
if (process.platform === 'win32') execFileSync(path.join(process.env.SystemRoot, 'System32', 'tar.exe'), ['-xf', zip, '-C', tmp]);
else execFileSync('unzip', ['-q', zip, '-d', tmp]);
const root = path.join(tmp, fs.readdirSync(tmp)[0]);
for (const f of fs.readdirSync(path.join(root, 'bin'))) {
  if (f !== 'ffplay.exe') fs.copyFileSync(path.join(root, 'bin', f), path.join(out, f));
}
fs.copyFileSync(path.join(root, 'LICENSE.txt'), path.join(out, 'LICENSE.txt'));
fs.writeFileSync(path.join(out, 'README.txt'), `FFmpeg (GPL v3)\r\nBuild: ${name}\r\nBinaries and build scripts: https://github.com/BtbN/FFmpeg-Builds\r\nSource: https://github.com/FFmpeg/FFmpeg\r\n`);
fs.rmSync(tmp, { recursive: true }); fs.rmSync(zip);
console.log('FFmpeg 준비:', name);
