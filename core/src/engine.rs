//! FFmpeg로 영상을 읽고 변환하고 검사합니다.
use crate::presets::{make_plan, Audio as PA, Plan, Video};
use base64::Engine as _;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, OnceLock};
use std::time::{Duration, Instant};

const VIDEO_EXT: &[&str] = &["mp4", "mov", "avi", "mkv", "wmv", "m4v", "webm", "mpg", "mpeg", "mxf", "ts", "mts", "m2ts", "flv"];
const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "tif", "tiff"];
pub fn all_ext() -> Vec<&'static str> { VIDEO_EXT.iter().chain(IMAGE_EXT).copied().collect() }
const VMAF_MIN: f64 = 85.0; // 카톡 속도 우선의 화질 하한
const SSIM_MIN: f64 = 0.93;

static BIN_DIR: OnceLock<PathBuf> = OnceLock::new();
pub fn set_bin_dir(d: PathBuf) { let _ = BIN_DIR.set(d); }
fn exe(name: &str) -> PathBuf {
    match BIN_DIR.get() { Some(d) => d.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)), None => name.into() }
}

#[derive(Debug)]
pub enum Error { Cancelled, Msg(String) }
impl From<String> for Error { fn from(s: String) -> Self { Error::Msg(s) } }
impl From<&str> for Error { fn from(s: &str) -> Self { Error::Msg(s.into()) } }
impl From<std::io::Error> for Error { fn from(e: std::io::Error) -> Self { Error::Msg(e.to_string()) } }
impl Error {
    pub fn friendly(&self) -> String {
        let Error::Msg(s) = self else { return "인코딩을 멈췄습니다".into() };
        let l = s.to_lowercase();
        if l.contains("no space left") || l.contains("os error 112") || l.contains("not enough space") { return "저장할 디스크 공간이 부족합니다".into(); }
        if l.contains("permission denied") || l.contains("os error 5)") || l.contains("os error 32)") { return "폴더에 저장할 권한이 없거나 파일이 사용 중입니다".into(); }
        if l.contains("no such file") || l.contains("os error 2)") || l.contains("os error 3)") { return "파일을 찾을 수 없습니다".into(); }
        s.clone()
    }
}
type R<T> = Result<T, Error>;

#[derive(Clone, Debug)]
pub struct AudioInfo { pub codec: String, pub channels: u64, pub index: u64 }
#[derive(Clone, Debug, Default)]
pub struct Info {
    pub seq: bool, pub path: PathBuf, pub name: String, pub input: Vec<String>, pub size: u64,
    pub w: u32, pub h: u32, pub rotated: bool, pub duration: f64, pub fps: f64, pub frames: u64, pub bitrate: f64, pub v_index: u64,
    pub audio: Option<AudioInfo>, pub codec: String, pub pix_fmt: String, pub rgb: bool, pub alpha: bool, pub bits: u32, pub color_unknown: bool, pub hdr: bool,
}

struct Output { out: String, err: String }

pub fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000 | 0x0000_4000); // 창 숨김, 낮은 우선순위(렌더링을 방해하지 않도록)
    }
    cmd
}

fn run(name: &str, args: &[String], cwd: Option<&Path>, cancel: &AtomicBool, mut on_line: Option<&mut dyn FnMut(&str)>) -> R<Output> {
    if cancel.load(Ordering::Relaxed) { return Err(Error::Cancelled); }
    let mut cmd = Command::new(exe(name));
    hidden(cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()));
    if let Some(d) = cwd { cmd.current_dir(d); }
    let mut child = cmd.spawn().map_err(|e| format!("{name}을 실행하지 못했습니다: {e}"))?;
    let mut stderr = child.stderr.take().unwrap();
    let err_t = std::thread::spawn(move || {
        let (mut all, mut buf) = (Vec::new(), [0u8; 8192]);
        while let Ok(n) = stderr.read(&mut buf) {
            if n == 0 { break; }
            all.extend_from_slice(&buf[..n]);
            if all.len() > 200_000 { all.drain(..100_000); }
        }
        String::from_utf8_lossy(&all).into_owned()
    });
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut r = BufReader::new(stdout);
        let mut line = Vec::new();
        while matches!(r.read_until(b'\n', &mut line), Ok(n) if n > 0) {
            if tx.send(String::from_utf8_lossy(&line).trim_end().to_string()).is_err() { break; }
            line.clear();
        }
    });
    let mut out = String::new();
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(l) => match on_line.as_mut() { Some(f) => f(&l), None => { out.push_str(&l); out.push('\n'); } },
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if cancel.load(Ordering::Relaxed) { let _ = child.kill(); }
    }
    // 출력이 끝난 뒤에도 취소에 반응
    let status = loop {
        if let Some(s) = child.try_wait()? { break s; }
        if cancel.load(Ordering::Relaxed) { let _ = child.kill(); }
        std::thread::sleep(Duration::from_millis(20));
    };
    let err = err_t.join().unwrap_or_default();
    if cancel.load(Ordering::Relaxed) { return Err(Error::Cancelled); }
    if status.success() { return Ok(Output { out, err }); }
    let lines: Vec<&str> = err.trim().lines().collect();
    let tail = lines[lines.len().saturating_sub(3)..].join(" / ");
    Err(Error::Msg(if tail.is_empty() { format!("FFmpeg 오류 {status}") } else { tail }))
}

fn never() -> &'static AtomicBool { static N: AtomicBool = AtomicBool::new(false); &N }
macro_rules! args { ($($x:expr),* $(,)?) => { vec![$($x.to_string()),*] } }

/// 자체 점검과 테스트에서 견본을 만들 때 사용
pub fn ffmpeg(args: &[&str]) -> R<String> {
    run("ffmpeg", &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(), None, never(), None).map(|o| o.out)
}

fn ffprobe(file: &Path) -> R<Value> {
    let o = run("ffprobe", &args!["-v", "error", "-show_format", "-show_streams", "-of", "json", file.display()], None, never(), None)?;
    serde_json::from_str(&o.out).map_err(|e| Error::Msg(e.to_string()))
}
fn s<'a>(v: &'a Value, k: &str) -> &'a str { v[k].as_str().unwrap_or("") }
fn f(v: &Value, k: &str) -> f64 { v[k].as_f64().or_else(|| v[k].as_str()?.parse().ok()).unwrap_or(0.0) }
fn ratio(t: &str) -> f64 {
    let mut p = t.split('/').map(|x| x.parse::<f64>().unwrap_or(0.0));
    let (a, b) = (p.next().unwrap_or(0.0), p.next().unwrap_or(1.0));
    if b > 0.0 { a / b } else { 0.0 }
}

fn describe(i: &mut Info, v: &Value) {
    let pf = s(v, "pix_fmt").to_string();
    let starts = |l: &[&str]| l.iter().any(|x| pf.starts_with(x));
    i.rgb = starts(&["rgb", "bgr", "gbr", "argb", "abgr", "0rgb", "0bgr", "pal8", "gray", "ya8", "ya16", "mono", "x2rgb"]);
    i.alpha = starts(&["yuva", "rgba", "bgra", "argb", "abgr", "gbrap", "ya8", "ya16", "pal8"]);
    let core = pf.trim_end_matches("le").trim_end_matches("be");
    i.bits = if pf.len() == core.len() { 8 } else if core.ends_with("16") || core.ends_with("48") || core.ends_with("64") { 16 } else { 10 };
    i.codec = s(v, "codec_name").into();
    i.color_unknown = matches!(s(v, "color_space"), "" | "unknown");
    i.hdr = matches!(s(v, "color_transfer"), "smpte2084" | "arib-std-b67");
    i.pix_fmt = pf;
}

pub fn probe(file: &Path) -> R<Info> {
    let d = ffprobe(file).map_err(|_| Error::from("읽을 수 없는 영상입니다"))?;
    let size = fs::metadata(file)?.len();
    let empty = vec![];
    let st = d["streams"].as_array().unwrap_or(&empty);
    let v = st.iter().find(|x| x["codec_type"] == "video" && x["disposition"]["attached_pic"] != 1).ok_or("영상이 들어 있지 않은 파일입니다")?;
    let a = st.iter().find(|x| x["codec_type"] == "audio");
    let rot = v["side_data_list"].as_array().and_then(|l| l.iter().find_map(|x| x["rotation"].as_f64())).unwrap_or(0.0).abs();
    let (mut w, mut h) = (f(v, "width") as u32, f(v, "height") as u32);
    if w == 0 || h == 0 { return Err("영상 크기를 읽지 못했습니다".into()); }
    if rot as i64 % 180 == 90 { std::mem::swap(&mut w, &mut h); }
    let mut duration = f(&d["format"], "duration");
    if duration <= 0.0 { duration = f(v, "duration"); }
    let mut fps = ratio(s(v, "avg_frame_rate"));
    if fps <= 0.0 { fps = ratio(s(v, "r_frame_rate")); }
    if fps <= 0.0 { fps = 30.0; }
    let mut bitrate = f(v, "bit_rate");
    if bitrate <= 0.0 && duration > 0.0 { bitrate = size as f64 * 8.0 / duration; }
    let mut i = Info {
        path: file.into(), name: file.file_name().unwrap_or_default().to_string_lossy().into(), input: args!["-i", file.display()], size, w, h,
        rotated: rot != 0.0, duration, fps, frames: f(v, "nb_frames") as u64, bitrate, v_index: f(v, "index") as u64,
        audio: a.map(|a| AudioInfo { codec: s(a, "codec_name").into(), channels: f(a, "channels") as u64, index: f(a, "index") as u64 }),
        ..Default::default()
    };
    describe(&mut i, v);
    Ok(i)
}

#[derive(Debug, Clone)]
pub struct Seq { prefix: String, ext: String, width: usize, start: u64, count: u64, missing: Vec<u64> }

/// "이름0001.png" → ("이름", "0001", ".png")
fn split_number(name: &str) -> Option<(String, String, String)> {
    let p = Path::new(name);
    let ext = p.extension()?.to_str()?;
    if !IMAGE_EXT.contains(&ext.to_lowercase().as_str()) { return None; }
    let stem = p.file_stem()?.to_str()?;
    let digits = stem.chars().rev().take_while(|c| c.is_ascii_digit()).count();
    if !(2..=18).contains(&digits) { return None; }
    let (a, b) = stem.split_at(stem.len() - digits);
    Some((a.into(), b.into(), format!(".{ext}")))
}

pub fn group_sequences(names: &[String]) -> Vec<Seq> {
    let mut g: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for n in names { if let Some((a, b, e)) = split_number(n) { g.entry((a, e)).or_default().push(b); } }
    g.into_iter().filter(|(_, v)| v.len() >= 2).map(|((prefix, ext), v)| {
        let width = v.iter().map(String::len).min().unwrap();
        let mut n: Vec<u64> = v.iter().filter_map(|x| x.parse().ok()).collect();
        n.sort_unstable(); n.dedup();
        let missing = n.windows(2).flat_map(|w| w[0] + 1..w[1]).take(1000).collect();
        Seq { prefix, ext, width, start: n[0], count: n.len() as u64, missing }
    }).collect()
}

fn probe_sequence(dir: &Path, g: &Seq, fps: u32) -> R<Info> {
    let mut label = g.prefix.trim_end_matches([' ', '.', '_', '-']).to_string();
    if label.is_empty() { label = dir.file_name().unwrap_or_default().to_string_lossy().into(); }
    if !g.missing.is_empty() {
        let first: Vec<String> = g.missing.iter().take(5).map(u64::to_string).collect();
        let n = if g.missing.len() >= 1000 { "1,000장 이상".into() } else { format!("{}장", g.missing.len()) };
        return Err(format!("빠진 프레임이 {n} 있습니다 ({}{})", first.join(", "), if g.missing.len() > 5 { " …" } else { "" }).into());
    }
    let file = |n: u64| dir.join(format!("{}{:0w$}{}", g.prefix, n, g.ext, w = g.width));
    let first = file(g.start);
    let d = ffprobe(&first).map_err(|_| Error::from("이미지를 읽지 못했습니다"))?;
    let v = &d["streams"][0];
    let mut size = 0;
    for n in g.start..g.start + g.count { size += fs::metadata(file(n))?.len(); }
    let pattern = format!("{}%0{}d{}", dir.join(&g.prefix).display().to_string().replace('%', "%%"), g.width, g.ext);
    let mut i = Info {
        seq: true, path: first, name: format!("{label}{}", g.ext), input: args!["-framerate", fps, "-start_number", g.start, "-i", pattern], size,
        w: f(v, "width") as u32, h: f(v, "height") as u32, duration: g.count as f64 / fps as f64, fps: fps as f64, frames: g.count, ..Default::default()
    };
    if i.w == 0 || i.h == 0 { return Err("이미지를 읽지 못했습니다".into()); }
    describe(&mut i, v);
    i.hdr = false;
    Ok(i)
}

fn list(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir).map(|r| r.filter_map(|e| e.ok()?.file_name().into_string().ok()).collect()).unwrap_or_default();
    v.sort();
    v
}
fn ext_of(p: &Path) -> String { p.extension().unwrap_or_default().to_string_lossy().to_lowercase() }

/// 끌어다 놓은 파일·폴더를 작업 목록으로 바꿈
pub fn collect(paths: &[PathBuf], fps: u32) -> (Vec<Info>, Vec<String>) {
    let (mut items, mut errors) = (vec![], vec![]);
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut push = |label: String, r: R<Info>| match r { Ok(i) => items.push(i), Err(e) => errors.push(format!("{label}: {}", e.friendly())) };
    for p in paths {
        let Ok(md) = fs::metadata(p) else { push(name(p), Err("파일을 찾을 수 없습니다".into())); continue };
        let ext = ext_of(p);
        if md.is_dir() {
            let names = list(p);
            let mut any = false;
            for n in names.iter().filter(|n| !n.starts_with('.') && VIDEO_EXT.contains(&ext_of(Path::new(n)).as_str())) { any = true; push(n.clone(), probe(&p.join(n))); }
            for g in group_sequences(&names) {
                any = true;
                if seen.insert(p.join(format!("{}{}", g.prefix, g.ext))) { push(if g.prefix.is_empty() { name(p) } else { g.prefix.clone() }, probe_sequence(p, &g, fps)); }
            }
            if !any { push(name(p), Err("변환할 영상이나 이미지 묶음이 없습니다".into())); }
        } else if VIDEO_EXT.contains(&ext.as_str()) {
            push(name(p), probe(p));
        } else if IMAGE_EXT.contains(&ext.as_str()) {
            let dir = p.parent().unwrap_or(Path::new("."));
            let found = split_number(&name(p)).and_then(|(a, _, e)| {
                let key = dir.join(format!("{a}{e}"));
                if seen.contains(&key) { return Some(None); }
                let g = group_sequences(&list(dir)).into_iter().find(|g| g.prefix == a && g.ext == e)?;
                seen.insert(key);
                Some(Some(g))
            });
            match found {
                Some(None) => {}
                Some(Some(g)) => push(name(p), probe_sequence(dir, &g, fps)),
                None => push(name(p), Err("번호가 이어지는 이미지 묶음이 아닙니다".into())),
            }
        } else { push(name(p), Err("지원하지 않는 파일입니다".into())); }
    }
    (items, errors)
}

/// 지워지는 임시 폴더
struct Temp(PathBuf);
impl Temp {
    fn new() -> R<Temp> {
        static N: AtomicU64 = AtomicU64::new(0);
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let d = std::env::temp_dir().join(format!("sidenc-{}-{t}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir_all(&d)?;
        Ok(Temp(d))
    }
}
impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
struct TempFile(PathBuf);
impl Drop for TempFile {
    fn drop(&mut self) {
        for _ in 0..20 {
            if !self.0.exists() || fs::remove_file(&self.0).is_ok() { return; }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

pub fn thumbnail(i: &Info) -> String {
    let go = || -> R<String> {
        let t = Temp::new()?;
        let out = t.0.join("t.jpg");
        let mut a = args!["-v", "error", "-nostdin", "-y"];
        if !i.seq && i.duration > 1.0 { a.extend(args!["-ss", (i.duration * 0.25).min(20.0)]); }
        a.extend(i.input.clone());
        a.extend(args!["-map", format!("0:{}", i.v_index), "-frames:v", "1", "-vf", "scale=960:-2", "-q:v", "4", out.display()]);
        run("ffmpeg", &a, None, never(), None)?;
        Ok(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(fs::read(out)?)))
    };
    go().unwrap_or_default()
}

/// 소리 트랙은 있지만 내내 무음인지
fn is_silent(i: &Info, a: &AudioInfo, cancel: &AtomicBool) -> R<bool> {
    let o = run("ffmpeg", &args!["-hide_banner", "-nostdin", "-i", i.path.display(), "-map", format!("0:{}", a.index), "-af", "volumedetect", "-f", "null", "-"], None, cancel, None)?;
    Ok(after(&o.err, "max_volume:").map_or(false, |v| v.starts_with("-inf") || number(v).map_or(false, |x| x <= -90.0)))
}
fn after<'a>(t: &'a str, key: &str) -> Option<&'a str> { t.rfind(key).map(|p| t[p + key.len()..].trim_start()) }
fn number(t: &str) -> Option<f64> { t.chars().take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-').collect::<String>().parse().ok() }

fn filters(p: &Plan, i: &Info) -> String {
    let mut v: Vec<String> = vec![];
    if i.alpha { v.extend(args!["format=gbrap", "premultiply=inplace=1", "format=gbrp"]); } // 투명한 곳은 검정으로
    let rgb = i.rgb || i.alpha;
    v.push(format!("scale={}:{}:flags=lanczos:out_range=tv{}", p.w, p.h, if rgb { ":out_color_matrix=bt709" } else { "" }));
    v.extend(args!["setsar=1", "format=yuv420p"]);
    if rgb || (i.color_unknown && i.h >= 720) { v.push("setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709".into()); }
    v.join(",")
}

fn video_args(p: &Plan, i: &Info, gpu: bool) -> Vec<String> {
    match p.video {
        Video::Copy => { let mut a = args!["-c:v", "copy"]; if i.codec == "hevc" { a.extend(args!["-tag:v", "hvc1"]); } a }
        Video::Qtrle => args!["-c:v", "qtrle", "-pix_fmt", if i.alpha { "argb" } else { "rgb24" }],
        Video::Png => args!["-c:v", "png", "-pix_fmt", if i.alpha { "rgba64be" } else { "rgb48be" }],
        Video::V210 => args!["-vf", "scale=flags=lanczos", "-c:v", "v210", "-pix_fmt", "yuv422p10le"],
        Video::H264 | Video::Hevc => {
            let hevc = p.video == Video::Hevc;
            let mut a = args!["-vf", filters(p, i)];
            if gpu { a.extend(args!["-c:v", if hevc { "hevc_nvenc" } else { "h264_nvenc" }, "-preset", "p6", "-tune", "hq", "-rc", "vbr", "-cq", p.crf + 2, "-b:v", "0"]); }
            else if hevc { a.extend(args!["-c:v", "libx265", "-preset", "slow", "-crf", p.crf, "-x265-params", "log-level=error"]); }
            else if let Some(r) = p.two_pass { a.extend(args!["-c:v", "libx264", "-preset", "slow", "-b:v", r]); }
            else { a.extend(args!["-c:v", "libx264", "-preset", "slow", "-crf", p.crf]); }
            if let (Some(m), None) = (p.maxrate, p.two_pass) { a.extend(args!["-maxrate", m as u64, "-bufsize", (m * 2.0) as u64]); }
            if hevc { a.extend(args!["-tag:v", "hvc1"]); } else { a.extend(args!["-profile:v", "high"]); }
            a
        }
    }
}

fn audio_args(p: &Plan, a: Option<&AudioInfo>) -> Vec<String> {
    match (a, p.audio) {
        (None, _) => args!["-an"],
        (_, PA::Copy) => args!["-c:a", "copy"],
        (_, PA::Pcm) => args!["-c:a", "pcm_s24le"],
        (Some(a), PA::Aac) => args!["-c:a", "aac", "-b:a", p.audio_rate as u64, "-ac", if a.channels == 1 { 1 } else { 2 }],
    }
}

fn count_frames(file: &Path) -> R<u64> {
    let o = run("ffprobe", &args!["-v", "error", "-select_streams", "v:0", "-count_packets", "-show_entries", "stream=nb_read_packets", "-of", "csv=p=0", file.display()], None, never(), None)?;
    Ok(number(o.out.trim()).unwrap_or(0.0) as u64)
}

fn quality(out: &Path, p: &Plan, i: &Info, cancel: &AtomicBool) -> R<(bool, String)> {
    static VMAF: OnceLock<bool> = OnceLock::new();
    let vmaf = match VMAF.get() { Some(v) => *v, None => { let v = run("ffmpeg", &args!["-hide_banner", "-filters"], None, never(), None)?.out.contains(" libvmaf "); *VMAF.get_or_init(|| v) } };
    let n = (std::thread::available_parallelism().map_or(2, |x| x.get()) / 2).clamp(1, 8);
    let metric = if vmaf { format!("libvmaf=n_subsample=5:n_threads={n}") } else { "ssim".into() };
    let graph = format!("[0:v:0]setpts=PTS-STARTPTS,format=yuv420p[d];[1:{}]{},setpts=PTS-STARTPTS[r];[d][r]{metric}", i.v_index, filters(p, i));
    let mut a = args!["-hide_banner", "-nostdin", "-r", i.fps, "-i", out.display()];
    if !i.seq { a.extend(args!["-r", i.fps]); }
    a.extend(i.input.clone());
    a.extend(args!["-lavfi", graph, "-f", "null", "-"]);
    let o = run("ffmpeg", &a, None, cancel, None)?;
    let score = if vmaf { after(&o.err, "VMAF score:") } else { after(&o.err, "All:") }.and_then(number).ok_or("화질을 읽지 못했습니다")?;
    Ok(if vmaf { (score >= VMAF_MIN, format!("화질 점수 {score:.0}점 (기준 {VMAF_MIN:.0}점)")) } else { (score >= SSIM_MIN, format!("화질 유사도 {:.1}% (기준 {:.0}%)", score * 100.0, SSIM_MIN * 100.0)) })
}

/// 원본_변환.mp4, 이미 있으면 원본_변환_2.mp4
pub fn output_path(i: &Info, dir: &Path, ext: &str) -> PathBuf {
    let stem = Path::new(&i.name).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    (1..).map(|n| dir.join(if n == 1 { format!("{stem}_변환{ext}") } else { format!("{stem}_변환_{n}{ext}") })).find(|p| !p.exists()).unwrap()
}

pub fn fmt_size(b: u64) -> String {
    let x = b as f64;
    if x >= 999.5e6 { format!("{:.1}GB", x / 1e9) } else if x >= 9.95e6 { format!("{:.0}MB", x / 1e6) } else if x >= 1e6 { format!("{:.1}MB", x / 1e6) } else { format!("{:.0}KB", (x / 1e3).max(1.0)) }
}
fn num(n: u64) -> String {
    let t = n.to_string();
    t.chars().enumerate().flat_map(|(k, c)| (k > 0 && (t.len() - k) % 3 == 0).then_some(',').into_iter().chain([c])).collect()
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Progress { pub p: f64, pub frame: u64, pub frames: u64, pub speed: f64, pub bytes: u64 }
pub struct Done { pub out: PathBuf, pub size: u64 }
pub struct Opt<'a> { pub preset: &'a str, pub speed: bool, pub dir: Option<&'a Path>, pub gpu: bool, pub limit: Option<u64> }

pub fn encode(info: &Info, o: &Opt, cancel: &AtomicBool, log: &dyn Fn(&str, &str), progress: &dyn Fn(Progress)) -> R<Done> {
    let mut plan = make_plan(o.preset, o.speed, info, o.gpu);
    if o.limit.is_some() { plan.limit = o.limit; }
    log("분석", &format!("{} 여는 중", info.name));
    let frames = if info.frames > 0 { info.frames } else { count_frames(&info.path)? };
    log("분석", &format!("{}×{}, {}fps, {}프레임, 소리 {}", info.w, info.h, (info.fps * 100.0).round() / 100.0, num(frames), if info.audio.is_some() { "있음" } else { "없음" }));
    if info.hdr { log("주의", "HDR 영상이라 색이 원본과 다르게 보일 수 있습니다"); }
    if info.alpha && plan.ext == ".mp4" { log("설정", "투명한 배경은 검은색으로 채웁니다"); }
    let mut audio = info.audio.as_ref();
    if let Some(a) = audio {
        match is_silent(info, a, cancel) { Ok(true) => { audio = None; log("설정", "무음 트랙이라 소리를 뺐습니다"); } Err(Error::Cancelled) => return Err(Error::Cancelled), _ => {} }
    }
    let label = match plan.video { Video::H264 => "H.264", Video::Hevc => "H.265", Video::Copy => "원본 그대로", Video::V210 => "무압축", _ => "무손실" };
    log("설정", &format!("{}: {} {label}, {}×{}", plan.name, plan.ext[1..].to_uppercase(), plan.w, plan.h));
    for n in &plan.notes { log("설정", n); }
    log("설정", match (audio, plan.audio) { (None, _) => "소리 없이 영상만 저장", (_, PA::Pcm) => "소리 포함, 무압축 PCM", (_, PA::Copy) => "소리 포함, 원본 그대로", _ => "소리 포함, AAC" });

    let dir = o.dir.or(info.path.parent()).unwrap_or(Path::new(".")).to_path_buf();
    fs::create_dir_all(&dir)?;
    let tmp_dir = Temp::new()?;
    let tag = tmp_dir.0.file_name().unwrap().to_string_lossy().into_owned();
    let tmp = TempFile(dir.join(format!(".{tag}{}", plan.ext)));
    let tmp_s = tmp.0.display().to_string();

    let ff = |args: Vec<String>, from: f64, to: f64, what: &str| -> R<()> {
        let mut a = args!["-hide_banner", "-nostdin", "-y", "-loglevel", "warning", "-progress", "pipe:1", "-nostats"];
        a.extend(args);
        let (mut frame, mut us, mut bytes, mut speed, mut mark) = (0u64, 0f64, 0u64, 0f64, 0.1f64);
        let mut last = Instant::now() - Duration::from_secs(9);
        let mut on = |l: &str| {
            let Some((k, v)) = l.split_once('=') else { return };
            let v = v.trim();
            match k {
                "frame" => frame = v.parse().unwrap_or(frame),
                "out_time_us" => us = v.parse().unwrap_or(us),
                "total_size" => bytes = v.parse().unwrap_or(bytes),
                "speed" => speed = number(v).map_or(speed, |x| (x * 100.0).round() / 100.0),
                "progress" => {
                    let p = if frames > 0 { frame as f64 / frames as f64 } else if info.duration > 0.0 { us / 1e6 / info.duration } else { 0.0 }.clamp(0.0, 1.0);
                    let p = p.clamp(0.0, 1.0);
                    progress(Progress { p: from + (to - from) * p, frame: if frames > 0 { frame.min(frames) } else { frame }, frames, speed, bytes });
                    if p >= mark && last.elapsed() > Duration::from_millis(1500) {
                        last = Instant::now();
                        mark = (p * 10.0).floor() / 10.0 + 0.1;
                        let saved = if bytes > 0 { format!(", {} 저장", fmt_size(bytes)) } else { String::new() };
                        log("변환", &format!("{what}{} / {}프레임, {speed}배속{saved}", num(frame), num(frames)));
                    }
                }
                _ => {}
            }
        };
        run("ffmpeg", &a, Some(&tmp_dir.0), cancel, Some(&mut on)).map(|_| ())
    };
    let mut maps = args!["-map", format!("0:{}", info.v_index)];
    if let Some(a) = audio { maps.extend(args!["-map", format!("0:{}", a.index)]); }
    maps.extend(args!["-map_metadata", "-1", "-sn", "-dn"]);
    let cmd = |parts: &[&[String]]| parts.concat();
    let fast = if plan.ext == ".mp4" { args!["-movflags", "+faststart"] } else { vec![] };
    let out_arg = vec![tmp_s.clone()];

    for n in 0.. {
        let aud = audio_args(&plan, audio);
        let span = if plan.check_quality { 0.8 } else { 0.97 };
        let mut done = false;
        if plan.two_pass.is_some() {
            log("변환", "1차 분석 시작 (두 번 나눠 인코딩해 한도 안에서 화질을 높입니다)");
            let v = video_args(&plan, info, false);
            ff(cmd(&[&info.input, &args!["-map", format!("0:{}", info.v_index)], &v, &args!["-pass", "1", "-passlogfile", "pass", "-an", "-f", "null", "-"]]), 0.0, 0.35, "1차 ")?;
            log("변환", "2차 인코딩 시작");
            ff(cmd(&[&info.input, &maps, &v, &args!["-pass", "2", "-passlogfile", "pass"], &aud, &fast, &out_arg]), 0.35, span, "2차 ")?;
            done = true;
        } else if plan.gpu {
            log("변환", "그래픽카드로 인코딩 시작");
            match ff(cmd(&[&info.input, &maps, &video_args(&plan, info, true), &aud, &fast, &out_arg]), 0.0, span, "") {
                Ok(()) => done = true,
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(_) => { plan.gpu = false; log("주의", "그래픽카드를 쓸 수 없어 CPU로 다시 시작합니다"); }
            }
        }
        if !done {
            log("변환", if plan.video == Video::Copy { "원본을 그대로 옮겨 담는 중" } else { "CPU로 인코딩 시작" });
            ff(cmd(&[&info.input, &maps, &video_args(&plan, info, false), &aud, &fast, &out_arg]), 0.0, span, "")?;
        }
        let size = fs::metadata(&tmp.0)?.len();
        if let Some(limit) = plan.limit.filter(|l| size > *l) {
            if n >= 4 { return Err(format!("{}로 전송 한도를 넘습니다", fmt_size(size)).into()); }
            let k = limit as f64 / size as f64 * 0.95;
            let rate = plan.two_pass.map_or(size as f64 * 8.0 / info.duration.max(0.1), |r| r as f64);
            if plan.video == Video::Copy { plan.video = Video::H264; plan.audio = PA::Aac; }
            plan.two_pass = Some(((rate * k) as u64).max(20_000));
            plan.check_quality = false; plan.gpu = false;
            log("검사", &format!("{}로 전송 한도를 넘어 다시 인코딩합니다", fmt_size(size)));
            continue;
        }
        if plan.check_quality {
            log("검사", "원본과 화질을 비교하는 중");
            match quality(&tmp.0, &plan, info, cancel) {
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(_) => log("주의", "화질을 비교하지 못했습니다"),
                Ok((true, t)) => log("검사", &format!("{t} 통과")),
                Ok((false, t)) if plan.crf > 19 => { plan.crf -= 3; log("검사", &format!("{t} 미달, 화질을 높여 다시 인코딩합니다")); continue; }
                Ok((false, t)) => log("주의", &t),
            }
        }
        break;
    }
    // 결과 검사
    let r = probe(&tmp.0)?;
    let got = if r.frames > 0 { r.frames } else { count_frames(&tmp.0)? };
    if info.duration > 0.0 && (r.duration - info.duration).abs() > (info.duration * 0.02).max(1.0) {
        return Err(format!("길이가 원본과 다릅니다 (원본 {:.1}초, 결과 {:.1}초)", info.duration, r.duration).into());
    }
    if got.abs_diff(frames) > 2 { log("주의", &format!("프레임 수가 다릅니다 (원본 {}, 결과 {})", num(frames), num(got))); }
    else { log("검사", &format!("{}프레임, 길이와 프레임 수가 원본과 일치", num(got))); }
    if cancel.load(Ordering::Relaxed) { return Err(Error::Cancelled); }
    let out = output_path(info, &dir, plan.ext);
    fs::rename(&tmp.0, &out)?;
    progress(Progress { p: 1.0, frame: got, frames: got, speed: 0.0, bytes: r.size });
    log("완료", &format!("{}, {}", out.file_name().unwrap_or_default().to_string_lossy(), fmt_size(r.size)));
    Ok(Done { out, size: r.size })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::*;
    use std::sync::Mutex;

    struct Dir(PathBuf);
    impl Drop for Dir { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
    fn dir(n: &str) -> Dir {
        let v = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vendor/ffmpeg");
        if cfg!(windows) { set_bin_dir(v.canonicalize().unwrap()); }
        let d = std::env::temp_dir().join(format!("sid 테스트 100% {n} {}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    impl Dir { fn p(&self, n: &str) -> PathBuf { self.0.join(n) } fn s(&self, n: &str) -> String { self.p(n).display().to_string() } }
    fn make(args: &[&str], out: &str) { let mut a = vec!["-v", "error", "-y"]; a.extend(args); a.push(out); ffmpeg(&a).unwrap(); }
    const SRC: &[&str] = &["-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=2"];
    fn one(p: PathBuf) -> Info { let (mut i, e) = collect(&[p], 30); assert!(e.is_empty(), "{e:?}"); i.remove(0) }
    fn go(i: &Info, preset: &str, speed: bool, limit: Option<u64>) -> (Done, String) {
        let logs = Mutex::new(String::new());
        let last = Mutex::new(0.0);
        let d = encode(i, &Opt { preset, speed, dir: None, gpu: false, limit }, never(), &|t, x| logs.lock().unwrap().push_str(&format!("{t} {x}\n")), &|p| { assert!((0.0..=1.0).contains(&p.p)); *last.lock().unwrap() = p.p; }).unwrap_or_else(|e| panic!("{e:?}\n{}", logs.lock().unwrap()));
        assert_eq!(*last.lock().unwrap(), 1.0);
        (d, logs.into_inner().unwrap())
    }
    fn base() -> Info { Info { codec: "prores".into(), pix_fmt: "yuv422p10le".into(), w: 3840, h: 2160, fps: 30.0, duration: 60.0, size: 5_000_000_000, bitrate: 7e8, bits: 10, audio: Some(AudioInfo { codec: "pcm_s16le".into(), channels: 2, index: 1 }), ..Default::default() } }

    #[test] fn 크기는_줄이기만_한다() {
        assert_eq!(fit(3840, 2160, 1080), (1920, 1080)); assert_eq!(fit(2160, 3840, 1080), (1080, 1920)); assert_eq!(fit(1280, 720, 1080), (1280, 720)); assert_eq!(fit(641, 361, 1080), (640, 360));
    }
    #[test] fn 긴_영상은_카톡_한도에_맞춘다() {
        let p = make_plan("kakao", false, &Info { duration: 1200.0, ..base() }, false);
        assert!(p.w.min(p.h) <= 1080 && (p.two_pass.unwrap() as f64 + p.audio_rate) * 150.0 <= KAKAO_LIMIT as f64);
        assert_eq!(make_plan("kakao", false, &base(), false).w, 3840);
        for d in [5.0, 60.0, 3600.0] { assert!(estimate("kakao", false, &Info { duration: d, ..base() }) <= KAKAO_LIMIT); }
    }
    #[test] fn 빠진_프레임을_찾는다() {
        let g = group_sequences(&["s_0001.png", "s_0002.png", "s_0004.png"].map(String::from));
        assert_eq!(g[0].missing, vec![3]);
    }
    #[test] fn 숫자와_용량_표기() { assert_eq!(num(1234567), "1,234,567"); assert_eq!(num(12), "12"); assert_eq!(fmt_size(5_250_000), "5.2MB"); }
    #[test] fn 모든_프리셋() {
        let d = dir("프리셋");
        make(&["-f", "lavfi", "-i", "testsrc2=s=2560x1440:r=30:d=2", "-f", "lavfi", "-i", "sine=f=440:d=2", "-c:v", "prores_ks", "-c:a", "pcm_s16le"], &d.s("제품 영상.mov"));
        let i = one(d.p("제품 영상.mov"));
        for (id, speed) in [("kakao", false), ("kakao", true), ("mail", false), ("global", false), ("std", false), ("master", false)] {
            let (r, l) = go(&i, id, speed, None);
            let o = probe(&r.out).unwrap();
            assert_eq!(o.codec, match id { "global" => "hevc", "master" => "prores", _ => "h264" });
            assert_eq!(o.audio.unwrap().codec, if id == "master" { "pcm_s24le" } else { "aac" });
            assert_eq!(o.h, if id == "global" || speed { 1080 } else { 1440 });
            assert!(l.contains("일치"), "{l}");
            if speed { assert!(l.contains(" 통과"), "{l}"); if cfg!(windows) { assert!(l.contains("화질 점수"), "{l}"); } }
        }
        assert!(d.p("제품 영상_변환.mp4").exists() && d.p("제품 영상_변환_5.mp4").exists() && d.p("제품 영상_변환.mov").exists());
        assert!(!list(&d.0).iter().any(|n| n.starts_with('.')));
    }
    #[test] fn 소리가_없거나_무음이면_뺀다() {
        let d = dir("소리");
        make(SRC, &d.s("mute.mov"));
        make(&[SRC, &["-f", "lavfi", "-i", "anullsrc", "-shortest"]].concat(), &d.s("silent.mov"));
        for n in ["mute.mov", "silent.mov"] { assert!(probe(&go(&one(d.p(n)), "std", false, None).0.out).unwrap().audio.is_none()); }
    }
    #[test] fn 한도를_넘으면_다시_맞춘다() {
        let d = dir("한도");
        make(&["-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=4,noise=alls=40:allf=t", "-c:v", "mpeg4", "-q:v", "1"], &d.s("noise.avi"));
        let (r, l) = go(&one(d.p("noise.avi")), "mail", false, Some(900_000));
        assert!(r.size <= 900_000 && l.contains("한도를 넘어"), "{} {l}", r.size);
    }
    #[test] fn 알맞은_mp4는_그대로_담는다() {
        let d = dir("복사");
        make(&[SRC, &["-f", "lavfi", "-i", "sine=d=2", "-pix_fmt", "yuv420p", "-c:a", "aac"]].concat(), &d.s("ok.mp4"));
        let i = one(d.p("ok.mp4"));
        assert_eq!(make_plan("kakao", false, &i, false).video, Video::Copy);
        go(&i, "kakao", false, None);
    }
    #[test] fn 투명_이미지_묶음() {
        let d = dir("묶음");
        let r = d.p("렌더"); fs::create_dir_all(&r).unwrap();
        make(&["-f", "lavfi", "-i", "color=c=red@0.5:s=320x180:r=30:d=1,format=rgba"], &r.join("shot_%04d.png").display().to_string().replace("100%", "100%%"));
        let (items, e) = collect(&[r.clone()], 24);
        assert!(e.is_empty(), "{e:?}");
        let i = &items[0];
        assert_eq!((i.frames, i.fps), (30, 24.0));
        let (a, _) = go(i, "std", false, None);
        let v = ffprobe(&a.out).unwrap();
        assert_eq!((s(&v["streams"][0], "pix_fmt"), s(&v["streams"][0], "color_space")), ("yuv420p", "bt709"));
        let (b, _) = go(i, "master", false, None);
        let md5 = |x: Vec<String>| { let mut q = args!["-v", "error"]; q.extend(x); q.extend(args!["-pix_fmt", "rgba", "-f", "md5", "-c:v", "rawvideo", "-"]); run("ffmpeg", &q, None, never(), None).unwrap().out };
        assert_eq!(md5(i.input.clone()), md5(args!["-i", b.out.display()]));
        fs::remove_file(r.join("shot_0010.png")).unwrap();
        assert!(collect(&[r], 24).1[0].contains("빠진 프레임이 1장"));
    }
    #[test] fn 취소하면_남기지_않는다() {
        let d = dir("취소");
        make(&["-f", "lavfi", "-i", "testsrc2=s=1280x720:r=30:d=20", "-c:v", "mpeg4"], &d.s("long.avi"));
        let c = AtomicBool::new(false);
        let r = encode(&one(d.p("long.avi")), &Opt { preset: "global", speed: false, dir: None, gpu: false, limit: None }, &c, &|_, _| {}, &|_| c.store(true, Ordering::Relaxed));
        assert!(matches!(r, Err(Error::Cancelled)));
        assert_eq!(list(&d.0), vec!["long.avi"]);
    }
    #[test] fn 잘못된_파일은_이유를_알린다() {
        let d = dir("오류");
        fs::write(d.p("bad.mp4"), "x").unwrap(); fs::write(d.p("a.txt"), "x").unwrap();
        let (i, e) = collect(&[d.p("bad.mp4"), d.p("a.txt")], 30);
        assert!(i.is_empty() && e.len() == 2, "{e:?}");
    }
}
