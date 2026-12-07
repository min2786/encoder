// 설치 파일 정보(latest.yml)를 만듭니다. 사용: node scripts/latest.mjs <버전> <설치 파일> <변경 사항 파일>
// 1.0.1(Electron)의 업데이트도 이 파일을 읽으므로 형식을 맞춥니다.
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
const [version, exe, notesFile] = process.argv.slice(2);
const data = fs.readFileSync(exe), sha = createHash('sha512').update(data).digest('base64'), name = path.basename(exe);
const notes = fs.readFileSync(notesFile, 'utf8').split('\n').map((l) => l.trim()).filter(Boolean).slice(0, 5);
process.stdout.write(`version: ${version}
files:
  - url: ${name}
    sha512: ${sha}
    size: ${data.length}
path: ${name}
sha512: ${sha}
releaseDate: '${new Date().toISOString()}'
releaseNotes: |
${notes.map((n) => '  ' + n).join('\n') || '  - 업데이트'}
`);
