// 화면에 쓰는 글꼴(IBM Plex Sans KR)을 ui/fonts 로 복사합니다.
import fs from 'node:fs';
const from = new URL('../node_modules/@fontsource/ibm-plex-sans-kr/', import.meta.url), to = new URL('../ui/fonts/', import.meta.url);
fs.mkdirSync(new URL('files/', to), { recursive: true });
let css = '';
for (const w of [400, 500, 600, 700]) css += fs.readFileSync(new URL(`${w}.css`, from), 'utf8').replace(/,\s*url\([^)]*\.woff\)\s*format\('woff'\)/g, '');
fs.writeFileSync(new URL('fonts.css', to), css);
for (const f of fs.readdirSync(new URL('files/', from))) if (/-(400|500|600|700)-normal\.woff2$/.test(f)) fs.copyFileSync(new URL('files/' + f, from), new URL('files/' + f, to));
