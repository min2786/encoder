// 화면에 쓰는 글꼴(Noto Sans KR, 로고 옆 Outfit)을 ui/fonts 로 복사합니다.
import fs from 'node:fs';
const root = new URL('../node_modules/', import.meta.url), to = new URL('../ui/fonts/', import.meta.url);
fs.rmSync(to, { recursive: true, force: true });
fs.mkdirSync(new URL('files/', to), { recursive: true });
let css = '';
for (const f of ['@fontsource-variable/noto-sans-kr/index.css', '@fontsource/outfit/latin-400.css']) css += fs.readFileSync(new URL(f, root), 'utf8').replace(/,\s*url\([^)]*\.woff\)\s*format\(['"]woff['"]\)/g, '') + '\n';
fs.writeFileSync(new URL('fonts.css', to), css);
for (const d of ['@fontsource-variable/noto-sans-kr/files/', '@fontsource/outfit/files/']) for (const f of fs.readdirSync(new URL(d, root))) if (css.includes('/' + f)) fs.copyFileSync(new URL(d + f, root), new URL('files/' + f, to));
