// 고급 코덱 팩(codecs.zip)과 목록(addons.json)을 만듭니다.
// 사용: node scripts/addon-pack.mjs vendor/pack dist-addons
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const [src, out] = process.argv.slice(2);
const build = fs.readFileSync(path.join(src, 'README.txt'), 'utf8').match(/Build: (\S+)/)[1];
fs.rmSync(out, { recursive: true, force: true }); fs.mkdirSync(out, { recursive: true });
const zip = path.resolve(out, 'codecs.zip');
const tar = process.platform === 'win32' ? path.join(process.env.SystemRoot, 'System32', 'tar.exe') : 'bsdtar';
execFileSync(tar, ['-a', '-c', '-f', zip, '-C', src, ...fs.readdirSync(src)]);
const data = fs.readFileSync(zip);
const list = [{
  id: 'codecs', name: '고급 코덱 팩', version: build.replace(/\.zip$/, ''),
  desc: 'AV1·VP9 등 기본 기능에 없는 코덱으로 만든 영상까지 읽습니다. 기본 기능으로 열리지 않는 영상이 있을 때만 받으면 됩니다.',
  url: 'https://github.com/min2786/encoder/releases/download/addons/codecs.zip', size: data.length,
  sha256: createHash('sha256').update(data).digest('hex'),
}];
fs.writeFileSync(path.join(out, 'addons.json'), JSON.stringify(list, null, 2));
console.log(JSON.stringify(list, null, 2));
