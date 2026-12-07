'use strict';
// 프리셋 → 인코딩 계획. 순수 함수만 둡니다.
const MB = 1e6;
const KAKAO_LIMIT = 290 * MB;   // 카톡 파일당 300MB, 여유를 둠
const MAIL_LIMIT = 1950 * MB;   // 네이버 대용량 첨부 파일당 2GB, 여유를 둠
const MAX_RATE = 150e6;

const NAMES = {
  kakao: '카톡 전송용', mail: '메일 전송용', global: '해외 전송용', std: '표준', master: '납품용',
};
const MODES = { quality: '화질 우선', speed: '속도 우선' };
// MOV에 그대로 담을 수 있는 코덱: 다시 압축하지 않으므로 화질 손실이 없음
const MOV_COPY = new Set(['h264', 'hevc', 'prores', 'qtrle', 'png', 'mjpeg', 'dnxhd', 'v210', 'mpeg4', 'cfhd']);

const even = (n) => Math.max(2, Math.round(n / 2) * 2);

/** 짧은 변이 short 이하가 되도록 줄인 크기. 키우지는 않음 */
function fit(w, h, short) {
  const s = Math.min(w, h);
  const k = s > short ? short / s : 1;
  return k === 1 ? { w: w - (w % 2), h: h - (h % 2) } : { w: even(w * k), h: even(h * k) };
}

/** 원본이 이미 강하게 압축돼 있으면 그보다 훨씬 큰 파일을 만들지 않음 */
function sourceCap(info) {
  if (!info.bitrate) return Infinity;
  if (info.codec === 'h264') return Math.max(info.bitrate * 1.2, 1e6);
  if (['hevc', 'vp9', 'av1'].includes(info.codec)) return Math.max(info.bitrate * 2, 1e6);
  return Infinity;
}

const playsAnywhere = (info) => info.kind === 'video' && info.codec === 'h264' && info.pixFmt === 'yuv420p'
  && !info.rotated && (!info.audio || info.audio.codec === 'aac');

function makePlan(id, mode, info, { gpu = false } = {}) {
  const name = id === 'kakao' ? `카톡 ${MODES[mode]}` : NAMES[id];
  const full = fit(info.w, info.h, Infinity);
  const base = { id, name, ext: '.mp4', size: full, audio: 'aac', audioRate: 192e3, gpu: false, notes: [] };
  const rateFor = (limit) => info.duration ? (limit * 8 * 0.97) / info.duration - (info.audio ? base.audioRate : 0) : MAX_RATE;
  const cap = (limit) => Math.max(100e3, Math.min(MAX_RATE, sourceCap(info), limit ? rateFor(limit) : Infinity));

  if (id === 'kakao' && mode === 'speed') {
    return { ...base, gpu: false, video: 'h264', crf: 28, maxrate: cap(KAKAO_LIMIT), size: fit(info.w, info.h, 1080), audioRate: 96e3, limit: KAKAO_LIMIT, checkQuality: true };
  }
  if (id === 'kakao' || id === 'mail') {
    const limit = id === 'kakao' ? KAKAO_LIMIT : MAIL_LIMIT;
    if (playsAnywhere(info) && info.size <= limit) {
      return { ...base, video: 'copy', audio: 'copy', limit, notes: ['이미 전송에 알맞은 영상이라 화질 손실 없이 그대로 담습니다'] };
    }
    const rate = rateFor(limit);
    let size = full;
    for (const s of [Infinity, 1440, 1080, 720, 480]) {
      size = fit(info.w, info.h, s);
      if (size.w * size.h * info.fps * 0.04 <= rate) break;
    }
    const notes = size.w !== full.w ? [`길이가 길어 ${size.w}×${size.h}로 줄여 화질을 지킵니다`] : [];
    const px = size.w * size.h * info.fps;
    if (rate < px * 0.12 && rate < sourceCap(info)) {
      return { ...base, video: 'h264', twoPass: Math.floor(rate), size, limit, notes };
    }
    return { ...base, gpu, video: 'h264', crf: id === 'kakao' ? 14 : 19, maxrate: cap(limit), size, limit, notes };
  }
  if (id === 'global') {
    return { ...base, gpu, video: 'hevc', crf: 26, size: fit(info.w, info.h, 1080), audioRate: 96e3, maxrate: cap() };
  }
  if (id === 'std') {
    return { ...base, gpu, video: 'h264', crf: 16, audioRate: 320e3, maxrate: cap() };
  }
  // 납품용: 무손실
  const m = { ...base, ext: '.mov', audio: 'pcm' };
  if (MOV_COPY.has(info.codec)) return { ...m, video: 'copy', notes: ['영상을 다시 압축하지 않고 그대로 MOV에 담습니다'] };
  if (info.rgb && info.bits <= 8) return { ...m, video: 'qtrle', notes: ['무손실 Animation 코덱으로 저장합니다'] };
  if (info.rgb) return { ...m, video: 'png', notes: ['16비트 무손실 PNG 코덱으로 저장합니다'] };
  return { ...m, video: 'v210', notes: ['10비트 무압축으로 저장합니다'] };
}

/** 예상 용량(바이트). 화면 안내용 어림값 */
function estimate(id, mode, info) {
  const p = makePlan(id, mode, info);
  if (p.video === 'copy') return info.size;
  const audio = info.audio ? (p.audio === 'pcm' ? 2.3e6 : p.audioRate) : 0;
  const px = p.size.w * p.size.h * info.fps;
  const bpp = p.video === 'qtrle' ? 14 : p.video === 'png' ? 24 : p.video === 'v210' ? 21.4
    : p.video === 'hevc' ? 0.035 : { 14: 0.22, 16: 0.17, 19: 0.11, 28: 0.04 }[p.crf] ?? 0.1;
  const rate = p.twoPass ?? Math.min(px * bpp, p.maxrate ?? Infinity);
  const bytes = ((rate + audio) * info.duration) / 8;
  return Math.round(p.limit ? Math.min(bytes, p.limit) : bytes);
}

module.exports = { makePlan, estimate, fit, NAMES, MODES, KAKAO_LIMIT, MAIL_LIMIT };
