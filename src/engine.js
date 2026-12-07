'use strict';
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const fsp = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const { makePlan } = require('./presets');

const VIDEO_EXT = new Set(['.mp4', '.mov', '.avi', '.mkv', '.wmv', '.m4v', '.webm', '.mpg', '.mpeg', '.mxf', '.ts', '.mts', '.m2ts', '.flv']);
const IMAGE_EXT = new Set(['.png', '.jpg', '.jpeg', '.tif', '.tiff']);
const VMAF_MIN = 85, SSIM_MIN = 0.93; // 카톡 속도 우선의 화질 하한

let bin = { ffmpeg: 'ffmpeg', ffprobe: 'ffprobe' };
function setBinDir(dir) {
  const x = process.platform === 'win32' ? '.exe' : '';
  bin = { ffmpeg: path.join(dir, 'ffmpeg' + x), ffprobe: path.join(dir, 'ffprobe' + x) };
}

class Cancelled extends Error { constructor() { super('인코딩을 멈췄습니다'); this.cancelled = true; } }

function run(exe, args, { onLine, signal, cwd } = {}) {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) return reject(new Cancelled());
    const p = spawn(exe, args, { windowsHide: true, cwd, stdio: ['ignore', 'pipe', 'pipe'] });
    let out = '', err = '', buf = '';
    const kill = () => p.kill('SIGKILL');
    signal?.addEventListener('abort', kill, { once: true });
    // 렌더링 등 다른 작업을 방해하지 않도록 우선순위를 낮춤
    if (p.pid) try { os.setPriority(p.pid, os.constants.priority.PRIORITY_BELOW_NORMAL); } catch { /* 무시 */ }
    p.stdout.setEncoding('utf8').on('data', (d) => {
      if (!onLine) { out += d; return; }
      buf += d;
      const lines = buf.split(/\r?\n/); buf = lines.pop();
      lines.forEach(onLine);
    });
    p.stderr.setEncoding('utf8').on('data', (d) => { err = (err + d).slice(-20000); });
    p.on('error', reject);
    p.on('close', (code) => {
      signal?.removeEventListener('abort', kill);
      if (signal?.aborted) reject(new Cancelled());
      else if (code === 0) resolve({ out, err });
      else {
        const last = err.trim().split(/\r?\n/).slice(-3).join(' / ');
        reject(Object.assign(new Error(last || `FFmpeg 오류 ${code}`), { stderr: err }));
      }
    });
  });
}

const ratio = (s) => { const [a, b] = String(s ?? '').split('/').map(Number); return a && b ? a / b : a || 0; };

async function ffprobe(file) {
  const { out } = await run(bin.ffprobe, ['-v', 'error', '-show_format', '-show_streams', '-of', 'json', file]);
  return JSON.parse(out);
}

function describe(v) {
  const pf = v.pix_fmt ?? '';
  return {
    codec: v.codec_name, pixFmt: pf,
    rgb: /^(rgb|bgr|gbr|argb|abgr|0rgb|0bgr|pal8|gray|ya\d|monob|monow|x2rgb)/.test(pf),
    alpha: /^(yuva|rgba|bgra|argb|abgr|gbrap|ya\d|pal8)/.test(pf),
    bits: /(p?16|48|64)(le|be)$/.test(pf) ? 16 : /1[0-4](le|be)$/.test(pf) ? 10 : 8,
    colorUnknown: !v.color_space || v.color_space === 'unknown',
    hdr: ['smpte2084', 'arib-std-b67'].includes(v.color_transfer),
  };
}

async function probe(file) {
  const [data, st] = await Promise.all([ffprobe(file), fsp.stat(file)]);
  const v = data.streams.find((s) => s.codec_type === 'video' && !s.disposition?.attached_pic);
  if (!v) throw new Error('영상이 들어 있지 않은 파일입니다');
  const a = data.streams.find((s) => s.codec_type === 'audio');
  const rot = Math.abs(Number(v.side_data_list?.find((s) => s.rotation !== undefined)?.rotation ?? 0)) % 180 === 90;
  const duration = Number(data.format.duration) || Number(v.duration) || 0;
  const fps = ratio(v.avg_frame_rate) || ratio(v.r_frame_rate) || 30;
  return {
    kind: 'video', path: file, name: path.basename(file), input: ['-i', file], size: st.size,
    w: rot ? v.height : v.width, h: rot ? v.width : v.height, rotated: v.side_data_list?.some((s) => s.rotation) ?? false,
    duration, fps, frames: Number(v.nb_frames) || 0,
    bitrate: Number(v.bit_rate) || (duration ? (st.size * 8) / duration : 0), vIndex: v.index,
    audio: a ? { codec: a.codec_name, channels: a.channels, index: a.index } : null,
    ...describe(v),
  };
}

/** 폴더 안의 이미지를 "이름####.png" 묶음으로 나눔 */
function groupSequences(names) {
  const groups = new Map();
  for (const n of names) {
    const ext = path.extname(n).toLowerCase();
    const m = IMAGE_EXT.has(ext) && path.basename(n, path.extname(n)).match(/^(.*?)(\d{2,})$/);
    if (!m) continue;
    const key = `${m[1]}|${path.extname(n)}`;
    if (!groups.has(key)) groups.set(key, { prefix: m[1], ext: path.extname(n), items: [] });
    groups.get(key).items.push(m[2]);
  }
  return [...groups.values()].filter((g) => g.items.length >= 2).map((g) => {
    const nums = [...new Set(g.items.map(Number))].sort((a, b) => a - b);
    const width = Math.min(...g.items.map((s) => s.length));
    const missing = [];
    for (let i = 1; i < nums.length && missing.length < 1000; i++) for (let k = nums[i - 1] + 1; k < nums[i] && missing.length < 1000; k++) missing.push(k);
    return { prefix: g.prefix, ext: g.ext, width, start: nums[0], count: nums.length, missing };
  });
}

async function probeSequence(dir, g, fps) {
  const label = `${(g.prefix.replace(/[\s._-]+$/, '') || path.basename(dir))}`;
  if (g.missing.length) {
    const s = g.missing.slice(0, 5).join(', ');
    throw new Error(`${label}: 빠진 프레임이 ${g.missing.length >= 1000 ? '1,000장 이상' : g.missing.length + '장'} 있습니다 (${s}${g.missing.length > 5 ? ' …' : ''})`);
  }
  const file = (n) => path.join(dir, g.prefix + String(n).padStart(g.width, '0') + g.ext);
  const v = (await ffprobe(file(g.start))).streams[0];
  let size = 0;
  for (let i = 0; i < g.count; i += 50) {
    const st = await Promise.all(Array.from({ length: Math.min(50, g.count - i) }, (_, k) => fsp.stat(file(g.start + i + k))));
    size += st.reduce((a, s) => a + s.size, 0);
  }
  const pattern = path.join(dir, g.prefix).replace(/%/g, '%%') + `%0${g.width}d` + g.ext;
  return {
    kind: 'seq', path: file(g.start), name: label + g.ext, input: ['-framerate', String(fps), '-start_number', String(g.start), '-i', pattern],
    size, w: v.width, h: v.height, rotated: false, duration: g.count / fps, fps, frames: g.count, bitrate: 0, vIndex: 0, audio: null,
    ...describe(v), hdr: false,
  };
}

/** 끌어다 놓은 파일·폴더를 작업 목록으로 바꿈 */
async function collect(paths, fps = 30) {
  const items = [], errors = [];
  const tryAdd = async (label, fn) => { try { items.push(await fn()); } catch (e) { errors.push(`${label}: ${e.message}`.replace(/^(.*?): \1: /, '$1: ')); } };
  const seen = new Set();
  const addSeqs = async (dir, only) => {
    const names = await fsp.readdir(dir);
    for (const g of groupSequences(names)) {
      const key = path.join(dir, g.prefix + g.ext);
      if (seen.has(key) || (only && !only(g))) continue;
      seen.add(key);
      await tryAdd(g.prefix || path.basename(dir), () => probeSequence(dir, g, fps));
    }
  };
  for (const p of paths) {
    const before = items.length + errors.length;
    let st; try { st = await fsp.stat(p); } catch { errors.push(`${path.basename(p)}: 파일을 찾을 수 없습니다`); continue; }
    const ext = path.extname(p).toLowerCase();
    if (st.isDirectory()) {
      for (const n of (await fsp.readdir(p)).sort()) if (VIDEO_EXT.has(path.extname(n).toLowerCase())) await tryAdd(n, () => probe(path.join(p, n)));
      await addSeqs(p);
      if (items.length + errors.length === before) errors.push(`${path.basename(p)}: 변환할 영상이나 이미지 묶음이 없습니다`);
    } else if (VIDEO_EXT.has(ext)) {
      await tryAdd(path.basename(p), () => probe(p));
    } else if (IMAGE_EXT.has(ext)) {
      const m = path.basename(p, path.extname(p)).match(/^(.*?)(\d{2,})$/);
      const dir = path.dirname(p), key = m && path.join(dir, m[1] + path.extname(p));
      if (m && seen.has(key)) continue;
      if (m) await addSeqs(dir, (g) => g.prefix === m[1] && g.ext === path.extname(p));
      if (items.length + errors.length === before) errors.push(`${path.basename(p)}: 번호가 이어지는 이미지 묶음이 아닙니다`);
    } else errors.push(`${path.basename(p)}: 지원하지 않는 파일입니다`);
  }
  return { items, errors };
}

async function thumbnail(info) {
  const out = path.join(await fsp.mkdtemp(path.join(os.tmpdir(), 'sidenc-')), 't.jpg');
  const at = info.kind === 'video' && info.duration > 1 ? ['-ss', String(Math.min(info.duration * 0.25, 20))] : [];
  try {
    await run(bin.ffmpeg, ['-v', 'error', '-nostdin', '-y', ...at, ...info.input, '-map', `0:${info.vIndex}`, '-frames:v', '1', '-vf', 'scale=960:-2', '-q:v', '4', out]);
    return 'data:image/jpeg;base64,' + (await fsp.readFile(out)).toString('base64');
  } catch { return ''; } finally { fs.rmSync(path.dirname(out), { recursive: true, force: true }); }
}

/** 소리 트랙은 있지만 내내 무음인지 */
async function isSilent(info, signal) {
  const { err } = await run(bin.ffmpeg, ['-hide_banner', '-nostdin', '-i', info.path, '-map', `0:${info.audio.index}`, '-af', 'volumedetect', '-f', 'null', '-'], { signal });
  const m = err.match(/max_volume:\s*(-?[\d.]+|-inf) dB/);
  return !!m && (m[1] === '-inf' || Number(m[1]) <= -90);
}

function filters(plan, info) {
  const f = [];
  if (info.alpha) f.push('format=gbrap', 'premultiply=inplace=1', 'format=gbrp'); // 투명한 곳은 검정으로
  f.push(`scale=${plan.size.w}:${plan.size.h}:flags=lanczos:out_range=tv${info.rgb || info.alpha ? ':out_color_matrix=bt709' : ''}`, 'setsar=1', 'format=yuv420p');
  if (info.rgb || info.alpha || (info.colorUnknown && info.h >= 720)) f.push('setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709');
  return f.join(',');
}

function videoArgs(plan, info, gpu) {
  if (plan.video === 'copy') return ['-c:v', 'copy', ...(info.codec === 'hevc' ? ['-tag:v', 'hvc1'] : [])];
  if (plan.video === 'qtrle') return ['-c:v', 'qtrle', '-pix_fmt', info.alpha ? 'argb' : 'rgb24'];
  if (plan.video === 'png') return ['-c:v', 'png', '-pix_fmt', info.alpha ? 'rgba64be' : 'rgb48be'];
  if (plan.video === 'v210') return ['-vf', 'scale=flags=lanczos', '-c:v', 'v210', '-pix_fmt', 'yuv422p10le'];
  const a = ['-vf', filters(plan, info)];
  const rate = plan.maxrate && Number.isFinite(plan.maxrate) ? ['-maxrate', String(Math.floor(plan.maxrate)), '-bufsize', String(Math.floor(plan.maxrate * 2))] : [];
  if (gpu) a.push('-c:v', plan.video === 'hevc' ? 'hevc_nvenc' : 'h264_nvenc', '-preset', 'p6', '-tune', 'hq', '-rc', 'vbr', '-cq', String(plan.crf + 2), '-b:v', '0', ...rate);
  else if (plan.video === 'hevc') a.push('-c:v', 'libx265', '-preset', 'slow', '-crf', String(plan.crf), '-x265-params', 'log-level=error', ...rate);
  else if (plan.twoPass) a.push('-c:v', 'libx264', '-preset', 'slow', '-b:v', String(plan.twoPass));
  else a.push('-c:v', 'libx264', '-preset', 'slow', '-crf', String(plan.crf), ...rate);
  a.push(...(plan.video === 'hevc' ? ['-tag:v', 'hvc1'] : ['-profile:v', 'high']));
  return a;
}

function audioArgs(plan, info, withAudio) {
  if (!withAudio) return ['-an'];
  if (plan.audio === 'copy') return ['-c:a', 'copy'];
  if (plan.audio === 'pcm') return ['-c:a', 'pcm_s24le'];
  return ['-c:a', 'aac', '-b:a', String(plan.audioRate), '-ac', String(Math.min(2, info.audio.channels || 2))];
}

async function countFrames(file) {
  const { out } = await run(bin.ffprobe, ['-v', 'error', '-select_streams', 'v:0', '-count_packets', '-show_entries', 'stream=nb_read_packets', '-of', 'csv=p=0', file]);
  return parseInt(out, 10) || 0;
}

let hasVmaf;
async function qualityScore(out, plan, info, signal) {
  hasVmaf ??= / libvmaf /.test((await run(bin.ffmpeg, ['-hide_banner', '-filters'])).out);
  const n = Math.max(1, Math.min(8, Math.floor(os.cpus().length / 2)));
  const metric = hasVmaf ? `libvmaf=n_subsample=5:n_threads=${n}` : 'ssim';
  const graph = `[0:v:0]setpts=PTS-STARTPTS,format=yuv420p[d];[1:${info.vIndex}]${filters(plan, info)},setpts=PTS-STARTPTS[r];[d][r]${metric}`;
  const { err } = await run(bin.ffmpeg, ['-hide_banner', '-nostdin', '-r', String(info.fps), '-i', out, ...(info.kind === 'video' ? ['-r', String(info.fps)] : []), ...info.input, '-lavfi', graph, '-f', 'null', '-'], { signal });
  const m = err.match(hasVmaf ? /VMAF score:\s*([\d.]+)/ : /SSIM .*All:([\d.]+)/);
  if (!m) return null;
  const score = Number(m[1]);
  return { score, ok: score >= (hasVmaf ? VMAF_MIN : SSIM_MIN), text: hasVmaf ? `화질 점수 ${score.toFixed(0)}점 (기준 ${VMAF_MIN}점)` : `화질 유사도 ${(score * 100).toFixed(1)}% (기준 ${SSIM_MIN * 100}%)` };
}

/** 원본_변환.mp4, 이미 있으면 원본_변환_2.mp4 */
function outputPath(info, dir, ext, exists = fs.existsSync) {
  const stem = path.join(dir || path.dirname(info.path), path.basename(info.name, path.extname(info.name)) + '_변환');
  let out = stem + ext;
  for (let i = 2; exists(out); i++) out = `${stem}_${i}${ext}`;
  return out;
}

const fmtSize = (b) => b >= 999.5e6 ? (b / 1e9).toFixed(1) + 'GB' : b >= 9.95e6 ? Math.round(b / 1e6) + 'MB' : b >= 1e6 ? (b / 1e6).toFixed(1) + 'MB' : Math.max(1, Math.round(b / 1e3)) + 'KB';
const num = (n) => Math.round(n).toLocaleString('ko-KR');

async function encode(info, { preset, mode = 'quality', dir, gpu = false }, { log = () => {}, progress = () => {}, signal } = {}) {
  const t0 = Date.now();
  let plan = makePlan(preset, mode, info, { gpu });
  log('분석', `${info.name} 여는 중`);
  if (!info.frames) info.frames = await countFrames(info.path);
  log('분석', `${info.w}×${info.h}, ${+info.fps.toFixed(2)}fps, ${num(info.frames)}프레임, 소리 ${info.audio ? '있음' : '없음'}`);
  if (info.hdr) log('주의', 'HDR 영상이라 색이 원본과 다르게 보일 수 있습니다');
  if (info.alpha && plan.ext === '.mp4') log('설정', '투명한 배경은 검은색으로 채웁니다');

  let withAudio = !!info.audio;
  if (withAudio && await isSilent(info, signal).catch((e) => { if (e.cancelled) throw e; return false; })) { withAudio = false; log('설정', '무음 트랙이라 소리를 뺐습니다'); }
  const label = { h264: 'H.264', hevc: 'H.265', copy: '원본 그대로', qtrle: '무손실', png: '무손실', v210: '무압축' }[plan.video];
  log('설정', `${plan.name}: ${plan.ext.slice(1).toUpperCase()} ${label}, ${plan.size.w}×${plan.size.h}`);
  plan.notes.forEach((n) => log('설정', n));
  log('설정', withAudio ? `소리 포함, ${plan.audio === 'pcm' ? '무압축 PCM' : plan.audio === 'copy' ? '원본 그대로' : 'AAC'}` : '소리 없이 영상만 저장');

  const outDir = dir || path.dirname(info.path);
  await fsp.mkdir(outDir, { recursive: true });
  const tmpDir = await fsp.mkdtemp(path.join(os.tmpdir(), 'sidenc-'));
  const tmp = path.join(outDir, `.sid_${process.pid}_${Date.now()}${plan.ext}`);
  const wide = plan.ext === '.mp4' ? ['-movflags', '+faststart'] : [];
  let written = 0, lastLog = 0;

  const ff = (args, from, to, what) => {
    const s = {};
    let mark = 0.1;
    return run(bin.ffmpeg, ['-hide_banner', '-nostdin', '-y', '-loglevel', 'warning', '-progress', 'pipe:1', '-nostats', ...args], {
      signal, cwd: tmpDir,
      onLine: (l) => {
        const i = l.indexOf('='); if (i < 0) return;
        s[l.slice(0, i)] = l.slice(i + 1).trim();
        if (!l.startsWith('progress=')) return;
        const frame = Number(s.frame) || 0, sec = Number(s.out_time_us) / 1e6 || 0;
        const p = Math.min(1, info.frames ? frame / info.frames : info.duration ? sec / info.duration : 0);
        written = Number(s.total_size) || written;
        const speed = parseFloat(s.speed) || 0;
        progress({ p: from + (to - from) * p, frame: Math.min(frame, info.frames || frame), frames: info.frames, speed, bytes: written });
        if (p >= mark && Date.now() - lastLog > 1500) {
          lastLog = Date.now(); mark = Math.floor(p * 10) / 10 + 0.1;
          log('변환', `${what}${num(frame)} / ${num(info.frames)}프레임, ${speed}배속${written ? `, ${fmtSize(written)} 저장` : ''}`);
        }
      },
    });
  };
  const maps = ['-map', `0:${info.vIndex}`, ...(withAudio ? ['-map', `0:${info.audio.index}`] : []), '-map_metadata', '-1', '-sn', '-dn'];

  const once = async () => {
    const aud = audioArgs(plan, info, withAudio);
    const span = plan.checkQuality ? 0.8 : 0.97;
    if (plan.twoPass) {
      log('변환', '1차 분석 시작 (두 번 나눠 인코딩해 한도 안에서 화질을 높입니다)');
      const v = videoArgs(plan, info, false);
      await ff([...info.input, '-map', `0:${info.vIndex}`, ...v, '-pass', '1', '-passlogfile', 'pass', '-an', '-f', 'null', process.platform === 'win32' ? 'NUL' : '/dev/null'], 0, 0.35, '1차 ');
      log('변환', '2차 인코딩 시작');
      await ff([...info.input, ...maps, ...v, '-pass', '2', '-passlogfile', 'pass', ...aud, ...wide, tmp], 0.35, span, '2차 ');
      return;
    }
    if (plan.gpu) {
      try {
        log('변환', '그래픽카드로 인코딩 시작');
        await ff([...info.input, ...maps, ...videoArgs(plan, info, true), ...aud, ...wide, tmp], 0, span, '');
        return;
      } catch (e) {
        if (e.cancelled) throw e;
        plan = { ...plan, gpu: false };
        log('주의', '그래픽카드를 쓸 수 없어 CPU로 다시 시작합니다');
      }
    }
    log('변환', plan.video === 'copy' ? '원본을 그대로 옮겨 담는 중' : 'CPU로 인코딩 시작');
    await ff([...info.input, ...maps, ...videoArgs(plan, info, false), ...aud, ...wide, tmp], 0, span, '');
  };

  try {
    for (let n = 0; ; n++) {
      await once();
      const size = (await fsp.stat(tmp)).size;
      if (plan.limit && size > plan.limit && n < 3) {
        const k = (plan.limit / size) * 0.95;
        if (plan.video === 'copy') plan = { ...plan, video: 'h264', audio: 'aac', twoPass: Math.floor(info.bitrate * k) };
        else if (plan.twoPass) plan = { ...plan, twoPass: Math.floor(plan.twoPass * k) };
        else plan = { ...plan, crf: undefined, checkQuality: false, twoPass: Math.floor((size * 8 / info.duration) * k) };
        log('검사', `${fmtSize(size)}로 전송 한도를 넘어 다시 인코딩합니다`);
        continue;
      }
      if (plan.checkQuality) {
        log('검사', '원본과 화질을 비교하는 중');
        const q = await qualityScore(tmp, plan, info, signal).catch((e) => { if (e.cancelled) throw e; return null; });
        if (!q) log('주의', '화질을 비교하지 못했습니다');
        else if (!q.ok && plan.crf > 19) {
          plan = { ...plan, crf: plan.crf - 3, maxrate: plan.maxrate };
          log('검사', `${q.text} 미달, 화질을 높여 다시 인코딩합니다`);
          continue;
        } else log(q.ok ? '검사' : '주의', q.ok ? `${q.text} 통과` : q.text);
      }
      break;
    }
    // 결과 검사
    const r = await probe(tmp);
    const frames = r.frames || await countFrames(tmp);
    if (info.duration && Math.abs(r.duration - info.duration) > Math.max(1, info.duration * 0.02)) {
      throw new Error(`길이가 원본과 다릅니다 (원본 ${info.duration.toFixed(1)}초, 결과 ${r.duration.toFixed(1)}초)`);
    }
    if (Math.abs(frames - info.frames) > 2) log('주의', `프레임 수가 다릅니다 (원본 ${num(info.frames)}, 결과 ${num(frames)})`);
    else log('검사', `${num(frames)}프레임, 길이와 프레임 수가 원본과 일치`);
    if (signal?.aborted) throw new Cancelled();
    const out = outputPath(info, dir, plan.ext);
    await fsp.rename(tmp, out);
    progress({ p: 1, frame: frames, frames, speed: 0, bytes: r.size });
    log('완료', `${path.basename(out)}, ${fmtSize(r.size)}`);
    return { out, size: r.size, seconds: (Date.now() - t0) / 1000 };
  } finally {
    fs.rmSync(tmp, { force: true, maxRetries: 10, retryDelay: 200 });
    fs.rmSync(tmpDir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  }
}

module.exports = { setBinDir, collect, probe, thumbnail, encode, outputPath, groupSequences, fmtSize, run, bins: () => bin };
