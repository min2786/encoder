//! 프리셋 → 인코딩 계획. 순수 함수만 둡니다.
use crate::engine::Info;

pub const KAKAO_LIMIT: u64 = 290_000_000; // 카톡 파일당 300MB, 여유를 둠
pub const MAIL_LIMIT: u64 = 1_950_000_000; // 네이버 대용량 첨부 파일당 2GB, 여유를 둠
const MAX_RATE: f64 = 150e6;
// MOV에 그대로 담을 수 있는 코덱: 다시 압축하지 않으므로 화질 손실이 없음
const MOV_COPY: &[&str] = &["h264", "hevc", "prores", "qtrle", "png", "mjpeg", "dnxhd", "v210", "mpeg4", "cfhd"];

pub const PRESETS: &[&str] = &["kakao", "mail", "global", "std", "master"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Video { Copy, H264, Hevc, Qtrle, Png, V210 }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Audio { Copy, Aac, Pcm }

#[derive(Clone, Debug)]
pub struct Plan {
    pub name: &'static str,
    pub ext: &'static str,
    pub w: u32,
    pub h: u32,
    pub video: Video,
    pub audio: Audio,
    pub audio_rate: f64,
    pub crf: u32,
    pub maxrate: Option<f64>,
    pub two_pass: Option<u64>,
    pub limit: Option<u64>,
    pub check_quality: bool,
    pub gpu: bool,
    pub notes: Vec<String>,
}

/// 짧은 변이 short 이하가 되도록 줄인 크기. 키우지는 않음
pub fn fit(w: u32, h: u32, short: u32) -> (u32, u32) {
    let s = w.min(h);
    if s <= short { return ((w & !1).max(2), (h & !1).max(2)); }
    let k = short as f64 / s as f64;
    let even = |n: u32| (((n as f64 * k / 2.0).round() as u32) * 2).max(2);
    (even(w), even(h))
}

/// 원본이 이미 강하게 압축돼 있으면 그보다 훨씬 큰 파일을 만들지 않음
fn source_cap(i: &Info) -> f64 {
    if i.bitrate <= 0.0 { return f64::INFINITY; }
    match i.codec.as_str() {
        "h264" => (i.bitrate * 1.2).max(1e6),
        "hevc" | "vp9" | "av1" => (i.bitrate * 2.0).max(1e6),
        _ => f64::INFINITY,
    }
}

/// force: 워터마크처럼 화면을 바꾸는 작업이 있어 원본을 그대로 담을 수 없음
pub fn make_plan(id: &str, speed: bool, i: &Info, gpu: bool, force: bool) -> Plan {
    let full = fit(i.w, i.h, u32::MAX);
    let base = Plan {
        name: match (id, speed) { ("kakao", true) => "카톡 속도 우선", ("kakao", _) => "카톡 화질 우선", ("mail", _) => "메일 전송용", ("global", _) => "해외 전송용", ("std", _) => "표준", _ => "납품용" },
        ext: ".mp4", w: full.0, h: full.1, video: Video::H264, audio: Audio::Aac, audio_rate: 192e3,
        crf: 0, maxrate: None, two_pass: None, limit: None, check_quality: false, gpu: false, notes: vec![],
    };
    let rate_for = |limit: u64| if i.duration > 0.0 { limit as f64 * 8.0 * 0.97 / i.duration - if i.audio.is_some() { 192e3 } else { 0.0 } } else { MAX_RATE };
    let cap = |limit: Option<u64>| Some(MAX_RATE.min(source_cap(i)).min(limit.map_or(f64::INFINITY, rate_for)).max(100e3));
    let hd = fit(i.w, i.h, 1080);

    match id {
        "kakao" if speed => Plan { crf: 28, maxrate: cap(Some(KAKAO_LIMIT)), w: hd.0, h: hd.1, audio_rate: 96e3, limit: Some(KAKAO_LIMIT), check_quality: true, ..base },
        "kakao" | "mail" => {
            let limit = if id == "kakao" { KAKAO_LIMIT } else { MAIL_LIMIT };
            let plays = !force && !i.seq && i.codec == "h264" && i.pix_fmt == "yuv420p" && !i.rotated && i.audio.as_ref().map_or(true, |a| a.codec == "aac");
            if plays && i.size <= limit {
                return Plan { video: Video::Copy, audio: Audio::Copy, limit: Some(limit), notes: vec!["이미 전송에 알맞은 영상이라 화질 손실 없이 그대로 담습니다".into()], ..base };
            }
            let rate = rate_for(limit).max(50e3);
            let mut size = full;
            for s in [u32::MAX, 1440, 1080, 720, 480] {
                size = fit(i.w, i.h, s);
                if size.0 as f64 * size.1 as f64 * i.fps * 0.04 <= rate { break; }
            }
            let notes = if size.0 != full.0 { vec![format!("길이가 길어 {}×{}로 줄여 화질을 지킵니다", size.0, size.1)] } else { vec![] };
            let px = size.0 as f64 * size.1 as f64 * i.fps;
            let p = Plan { w: size.0, h: size.1, limit: Some(limit), notes, ..base };
            if rate < px * 0.12 && rate < source_cap(i) { Plan { two_pass: Some(rate as u64), ..p } }
            else { Plan { crf: if id == "kakao" { 14 } else { 19 }, maxrate: cap(Some(limit)), gpu, ..p } }
        }
        "global" => Plan { video: Video::Hevc, crf: 26, w: hd.0, h: hd.1, audio_rate: 96e3, maxrate: cap(None), gpu, ..base },
        "std" => Plan { crf: 16, audio_rate: 320e3, maxrate: cap(None), gpu, ..base },
        _ => {
            let (video, note) = if !force && MOV_COPY.contains(&i.codec.as_str()) { (Video::Copy, "영상을 다시 압축하지 않고 그대로 MOV에 담습니다") }
                else if i.rgb && i.bits <= 8 { (Video::Qtrle, "무손실 Animation 코덱으로 저장합니다") }
                else if i.rgb { (Video::Png, "16비트 무손실 PNG 코덱으로 저장합니다") }
                else { (Video::V210, "10비트 무압축으로 저장합니다") };
            Plan { ext: ".mov", audio: Audio::Pcm, video, notes: vec![note.into()], ..base }
        }
    }
}

/// 예상 용량(바이트). 화면 안내용 어림값
pub fn estimate(id: &str, speed: bool, i: &Info, force: bool) -> u64 {
    let p = make_plan(id, speed, i, false, force);
    if p.video == Video::Copy { return i.size; }
    let audio = match (&i.audio, p.audio) { (None, _) => 0.0, (_, Audio::Pcm) => 2.3e6, _ => p.audio_rate };
    let bpp = match p.video {
        Video::Qtrle => 14.0, Video::Png => 24.0, Video::V210 => 21.4, Video::Hevc => 0.035,
        _ => match p.crf { 14 => 0.22, 16 => 0.17, 19 => 0.11, _ => 0.04 },
    };
    let rate = p.two_pass.map(|r| r as f64).unwrap_or_else(|| (p.w as f64 * p.h as f64 * i.fps * bpp).min(p.maxrate.unwrap_or(f64::INFINITY)));
    let bytes = ((rate + audio) * i.duration / 8.0) as u64;
    p.limit.map_or(bytes, |l| bytes.min(l))
}
