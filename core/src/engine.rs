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
/// 추가 기능 "고급 코덱 팩"의 FFmpeg 폴더. 기본 FFmpeg가 못 읽는 파일에 씀
static PACK: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
pub fn set_pack_dir(d: Option<PathBuf>) { *PACK.lock().unwrap() = d; }
pub fn pack_dir() -> Option<PathBuf> { PACK.lock().unwrap().clone() }
fn tool(dir: Option<&Path>, name: &str) -> String {
    match dir { Some(d) => d.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)).display().to_string(), None => name.into() }
}
/// name이 경로이면 그대로, 아니면 기본 FFmpeg 폴더에서 찾음
fn exe(name: &str) -> PathBuf {
    if name.contains(['/', '\\']) { return name.into(); }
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

impl Info {
    fn ff(&self) -> String { tool(self.tools.as_deref(), "ffmpeg") }
    fn fp(&self) -> String { tool(self.tools.as_deref(), "ffprobe") }
}

#[derive(Clone, Debug)]
pub struct AudioInfo { pub codec: String, pub channels: u64, pub index: u64 }
#[derive(Clone, Debug, Default)]
pub struct Info {
    pub seq: bool, pub path: PathBuf, pub name: String, pub input: Vec<String>, pub size: u64,
    pub w: u32, pub h: u32, pub rotated: bool, pub duration: f64, pub fps: f64, pub frames: u64, pub bitrate: f64, pub v_index: u64,
    pub audio: Option<AudioInfo>, pub codec: String,
    /// 이 파일을 읽을 FFmpeg 폴더 (고급 코덱 팩일 때)
    pub tools: Option<PathBuf>, pub pix_fmt: String, pub rgb: bool, pub alpha: bool, pub bits: u32, pub color_unknown: bool, pub hdr: bool,
}

#[derive(Clone, Debug)]
pub struct AddAudio { pub path: PathBuf, pub mix: bool, pub volume: f64 }
#[derive(Clone, Debug)]
pub struct Mark { pub path: PathBuf, pub spot: String, pub size: u32, pub opacity: f64 }
/// 소리와 워터마크 옵션
#[derive(Clone, Debug, Default)]
pub struct Extra { pub no_audio: bool, pub audio: Option<AddAudio>, pub mark: Option<Mark> }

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

fn ffprobe(file: &Path) -> R<Value> { ffprobe_with(None, file) }
fn ffprobe_with(dir: Option<&Path>, file: &Path) -> R<Value> {
    let o = run(&tool(dir, "ffprobe"), &args!["-v", "error", "-show_format", "-show_streams", "-of", "json", file.display()], None, never(), None)?;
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

pub fn probe(file: &Path) -> R<Info> { probe_with(None, file) }
fn probe_with(dir: Option<&Path>, file: &Path) -> R<Info> {
    let d = ffprobe_with(dir, file).map_err(|_| Error::from("읽을 수 없는 영상입니다"))?;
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
        tools: dir.map(Path::to_path_buf), ..Default::default()
    };
    describe(&mut i, v);
    Ok(i)
}

/// 앞부분을 실제로 풀어 봄. 정보는 읽혀도 풀 수 없는 코덱(AV1 등)을 걸러냄
fn decodable(i: &Info) -> bool {
    let mut a = args!["-v", "error", "-nostdin"];
    a.extend(i.input.clone());
    a.extend(args!["-map", format!("0:{}", i.v_index)]);
    if let Some(x) = &i.audio { a.extend(args!["-map", format!("0:{}", x.index)]); }
    a.extend(args!["-t", "0.5", "-f", "framecrc", "-"]);
    let Ok(o) = run(&i.ff(), &a, None, never(), None) else { return false };
    let has = |k: usize| o.out.lines().any(|l| !l.starts_with('#') && l.trim_start().split(',').next().and_then(|x| x.trim().parse::<usize>().ok()) == Some(k));
    has(0) && (i.audio.is_none() || has(1))
}
/// 기본 FFmpeg로 읽어 보고, 안 되면 고급 코덱 팩으로. Err(true)면 팩이 있으면 읽을 수도 있음
fn open(file: &Path) -> Result<Info, (Error, bool)> {
    let base = probe(file);
    if let Ok(i) = &base { if decodable(i) { return Ok(i.clone()); } }
    let Some(pack) = pack_dir() else {
        return Err(match base { Ok(_) => (Error::from("기본 기능으로는 풀 수 없는 코덱입니다"), true), Err(e) => (e, true) });
    };
    match probe_with(Some(&pack), file) {
        Ok(i) if decodable(&i) => Ok(i),
        Ok(_) => Err(("이 영상의 코덱을 풀 수 없습니다".into(), false)),
        Err(e) => Err((e, false)),
    }
}

/// 첨부할 소리 파일의 길이(초)
pub fn probe_audio(file: &Path) -> R<f64> {
    let d = ffprobe(file).map_err(|_| Error::from("읽을 수 없는 소리 파일입니다"))?;
    if !d["streams"].as_array().is_some_and(|l| l.iter().any(|x| x["codec_type"] == "audio")) { return Err("소리가 들어 있지 않은 파일입니다".into()); }
    Ok(f(&d["format"], "duration"))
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
pub fn collect(paths: &[PathBuf], fps: u32) -> (Vec<Info>, Vec<String>) { let (a, b, _) = collect_all(paths, fps); (a, b) }
/// 세 번째 값: 고급 코덱 팩을 받으면 읽을 수도 있는 파일
pub fn collect_all(paths: &[PathBuf], fps: u32) -> (Vec<Info>, Vec<String>, Vec<PathBuf>) {
    let (mut items, mut errors, mut need) = (vec![], vec![], vec![]);
    let mut video = |p: &Path, items: &mut Vec<Info>, errors: &mut Vec<String>| match open(p) {
        Ok(i) => items.push(i),
        Err((e, maybe)) => { if maybe { need.push(p.to_path_buf()); } errors.push(format!("{}: {}", p.file_name().unwrap_or_default().to_string_lossy(), e.friendly())); }
    };
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let push = |items: &mut Vec<Info>, errors: &mut Vec<String>, label: String, r: R<Info>| match r { Ok(i) => items.push(i), Err(e) => errors.push(format!("{label}: {}", e.friendly())) };
    for p in paths {
        let Ok(md) = fs::metadata(p) else { push(&mut items, &mut errors, name(p), Err("파일을 찾을 수 없습니다".into())); continue };
        let ext = ext_of(p);
        if md.is_dir() {
            let names = list(p);
            let mut any = false;
            for n in names.iter().filter(|n| !n.starts_with('.') && VIDEO_EXT.contains(&ext_of(Path::new(n)).as_str())) { any = true; video(&p.join(n), &mut items, &mut errors); }
            for g in group_sequences(&names) {
                any = true;
                if seen.insert(p.join(format!("{}{}", g.prefix, g.ext))) { push(&mut items, &mut errors, if g.prefix.is_empty() { name(p) } else { g.prefix.clone() }, probe_sequence(p, &g, fps)); }
            }
            if !any { push(&mut items, &mut errors, name(p), Err("변환할 영상이나 이미지 묶음이 없습니다".into())); }
        } else if VIDEO_EXT.contains(&ext.as_str()) {
            video(p, &mut items, &mut errors);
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
                Some(Some(g)) => push(&mut items, &mut errors, name(p), probe_sequence(dir, &g, fps)),
                None => push(&mut items, &mut errors, name(p), Err("번호가 이어지는 이미지 묶음이 아닙니다".into())),
            }
        } else { push(&mut items, &mut errors, name(p), Err("지원하지 않는 파일입니다".into())); }
    }
    (items, errors, need)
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

/// 작은 미리보기 그림
pub fn picture(file: &Path, width: u32, png: bool) -> String {
    let go = || -> R<String> {
        let t = Temp::new()?;
        let out = t.0.join(if png { "t.png" } else { "t.jpg" });
        run("ffmpeg", &args!["-v", "error", "-nostdin", "-y", "-i", file.display(), "-map", "0:v:0", "-frames:v", "1", "-vf", format!("scale='min({width},iw)':-1"), out.display()], None, never(), None)?;
        Ok(format!("data:image/{};base64,{}", if png { "png" } else { "jpeg" }, base64::engine::general_purpose::STANDARD.encode(fs::read(out)?)))
    };
    go().unwrap_or_default()
}

pub fn thumbnail(i: &Info, width: u32) -> String {
    let go = || -> R<String> {
        let t = Temp::new()?;
        let out = t.0.join("t.jpg");
        let mut a = args!["-v", "error", "-nostdin", "-y"];
        if !i.seq && i.duration > 1.0 { a.extend(args!["-ss", (i.duration * 0.25).min(20.0)]); }
        a.extend(i.input.clone());
        a.extend(args!["-map", format!("0:{}", i.v_index), "-frames:v", "1", "-vf", format!("scale={width}:-2"), "-q:v", "4", out.display()]);
        run(&i.ff(), &a, None, never(), None)?;
        Ok(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(fs::read(out)?)))
    };
    go().unwrap_or_default()
}

/// 소리 트랙은 있지만 내내 무음인지
fn is_silent(i: &Info, a: &AudioInfo, cancel: &AtomicBool) -> R<bool> {
    let o = run(&i.ff(), &args!["-hide_banner", "-nostdin", "-i", i.path.display(), "-map", format!("0:{}", a.index), "-af", "volumedetect", "-f", "null", "-"], None, cancel, None)?;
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
    if rgb || (i.color_unknown && i.h >= 720) { v.push(TAG709.into()); }
    v.join(",")
}

const TAG709: &str = "setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709";

/// 워터마크를 얹는 필터. k번째 입력이 워터마크 그림
fn mark_graph(p: &Plan, i: &Info, src: &str, k: usize, m: &Mark, out: &str) -> String {
    let (base, of, pf, yuv) = match p.video {
        Video::V210 => (format!("scale={}:{}:flags=lanczos,format=yuv422p10le", p.w, p.h), "yuv422p10", "yuva422p10le", true),
        Video::H264 | Video::Hevc => (filters(p, i), "yuv420", "yuva420p", true),
        _ => (format!("format={}", if i.alpha { "rgba" } else { "rgb24" }), "rgb", "rgba", false),
    };
    let w = (p.w * m.size / 100).max(2);
    let g = p.w * 3 / 100;
    let x = match m.spot.as_str() { "tl" | "bl" => g.to_string(), "c" => "(W-w)/2".into(), _ => format!("W-w-{g}") };
    let y = match m.spot.as_str() { "tl" | "tr" => g.to_string(), "c" => "(H-h)/2".into(), _ => format!("H-h-{g}") };
    let color = if yuv { ":out_color_matrix=bt709:out_range=tv" } else { "" };
    let tail = if filters(p, i).contains("setparams") && matches!(p.video, Video::H264 | Video::Hevc) { format!(",{TAG709}") } else { String::new() };
    format!("{src}{base}[b];[{k}:v]format=rgba,colorchannelmixer=aa={:.3},scale={w}:-1:flags=lanczos{color},format={pf}[w];[b][w]overlay=x={x}:y={y}:format={of}{tail}{out}", m.opacity)
}

/// vf: 필터를 여기에 붙일지 (워터마크가 있으면 따로 만든 필터를 씀)
fn video_args(p: &Plan, i: &Info, gpu: bool, vf: bool) -> Vec<String> {
    match p.video {
        Video::Copy => { let mut a = args!["-c:v", "copy"]; if i.codec == "hevc" { a.extend(args!["-tag:v", "hvc1"]); } a }
        Video::Qtrle => args!["-c:v", "qtrle", "-pix_fmt", if i.alpha { "argb" } else { "rgb24" }],
        Video::Png => args!["-c:v", "png", "-pix_fmt", if i.alpha { "rgba64be" } else { "rgb48be" }],
        Video::V210 => args!["-c:v", "v210", "-pix_fmt", "yuv422p10le"],
        Video::H264 | Video::Hevc => {
            let hevc = p.video == Video::Hevc;
            let mut a = if vf { args!["-vf", filters(p, i)] } else { vec![] };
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

fn audio_args(p: &Plan, channels: Option<u64>) -> Vec<String> {
    match (channels, p.audio) {
        (None, _) => args!["-an"],
        (_, PA::Copy) => args!["-c:a", "copy"],
        (_, PA::Pcm) => args!["-c:a", "pcm_s24le"],
        (Some(n), PA::Aac) => args!["-c:a", "aac", "-b:a", p.audio_rate as u64, "-ac", if n == 1 { 1 } else { 2 }],
    }
}

fn count_frames(file: &Path) -> R<u64> { count_frames_with("ffprobe", file) }
fn count_frames_with(probe: &str, file: &Path) -> R<u64> {
    let o = run(probe, &args!["-v", "error", "-select_streams", "v:0", "-count_packets", "-show_entries", "stream=nb_read_packets", "-of", "csv=p=0", file.display()], None, never(), None)?;
    Ok(number(o.out.trim()).unwrap_or(0.0) as u64)
}

fn quality(out: &Path, p: &Plan, i: &Info, mark: Option<&Mark>, cancel: &AtomicBool) -> R<(bool, String)> {
    static VMAF: OnceLock<bool> = OnceLock::new();
    let vmaf = match VMAF.get() { Some(v) => *v, None => { let v = run("ffmpeg", &args!["-hide_banner", "-filters"], None, never(), None)?.out.contains(" libvmaf "); *VMAF.get_or_init(|| v) } };
    let n = (std::thread::available_parallelism().map_or(2, |x| x.get()) / 2).clamp(1, 8);
    let metric = if vmaf { format!("libvmaf=n_subsample=5:n_threads={n}") } else { "ssim".into() };
    let src = format!("[1:{}]", i.v_index);
    let reference = match mark { Some(m) => mark_graph(p, i, &src, 2, m, "[q];[q]setpts=PTS-STARTPTS[r]"), None => format!("{src}{},setpts=PTS-STARTPTS[r]", filters(p, i)) };
    let graph = format!("[0:v:0]setpts=PTS-STARTPTS,format=yuv420p[d];{reference};[d][r]{metric}");
    let mut a = args!["-hide_banner", "-nostdin", "-r", i.fps, "-i", out.display()];
    if !i.seq { a.extend(args!["-r", i.fps]); }
    a.extend(i.input.clone());
    if let Some(m) = mark { a.extend(args!["-i", m.path.display()]); }
    a.extend(args!["-lavfi", graph, "-f", "null", "-"]);
    let o = run(&i.ff(), &a, None, cancel, None)?;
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
pub struct Opt<'a> { pub preset: &'a str, pub speed: bool, pub dir: Option<&'a Path>, pub gpu: bool, pub limit: Option<u64>, pub extra: &'a Extra }

pub fn encode(info: &Info, o: &Opt, cancel: &AtomicBool, log: &dyn Fn(&str, &str), progress: &dyn Fn(Progress)) -> R<Done> {
    let mark = o.extra.mark.as_ref();
    let added = o.extra.audio.as_ref().filter(|_| !o.extra.no_audio);
    let mut plan = make_plan(o.preset, o.speed, info, o.gpu, mark.is_some());
    if added.is_some() && plan.audio == PA::Copy { plan.audio = PA::Aac; }
    if o.limit.is_some() { plan.limit = o.limit; }
    log("분석", &format!("{} 여는 중", info.name));
    let frames = if info.frames > 0 { info.frames } else { count_frames_with(&info.fp(), &info.path)? };
    log("분석", &format!("{}×{}, {}fps, {}프레임, 소리 {}", info.w, info.h, (info.fps * 100.0).round() / 100.0, num(frames), if info.audio.is_some() { "있음" } else { "없음" }));
    if info.hdr { log("주의", "HDR 영상이라 색이 원본과 다르게 보일 수 있습니다"); }
    if info.alpha && plan.ext == ".mp4" { log("설정", "투명한 배경은 검은색으로 채웁니다"); }
    let mut audio = info.audio.as_ref().filter(|_| !o.extra.no_audio && added.map_or(true, |a| a.mix));
    if let Some(a) = audio {
        match is_silent(info, a, cancel) { Ok(true) => { audio = None; log("설정", "무음 트랙이라 소리를 뺐습니다"); } Err(Error::Cancelled) => return Err(Error::Cancelled), _ => {} }
    }
    let label = match plan.video { Video::H264 => "H.264", Video::Hevc => "H.265", Video::Copy => "원본 그대로", Video::V210 => "무압축", _ => "무손실" };
    log("설정", &format!("{}: {} {label}, {}×{}", plan.name, plan.ext[1..].to_uppercase(), plan.w, plan.h));
    for n in &plan.notes { log("설정", n); }
    if mark.is_some() { log("설정", "워터마크를 넣습니다"); }
    if let Some(a) = added {
        log("설정", &format!("{} {}", a.path.file_name().unwrap_or_default().to_string_lossy(), if audio.is_some() { "소리를 원본 소리와 함께 넣습니다" } else { "소리를 넣습니다" }));
    } else if o.extra.no_audio { log("설정", "소리를 제외합니다"); } else { log("설정", match (audio, plan.audio) { (None, _) => "소리 없이 영상만 저장", (_, PA::Pcm) => "소리 포함, 무압축 PCM", (_, PA::Copy) => "소리 포함, 원본 그대로", _ => "소리 포함, AAC" }); }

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
        run(&info.ff(), &a, Some(&tmp_dir.0), cancel, Some(&mut on)).map(|_| ())
    };
    // 입력: 0 원본, 그다음 워터마크와 첨부한 소리
    let mut inputs = info.input.clone();
    let mut next = 1;
    let mut input = |p: &Path| { inputs.extend(args!["-i", p.display()]); next += 1; next - 1 };
    let mark_at = mark.map(|m| input(&m.path));
    let sound_at = added.map(|a| input(&a.path));
    let a_graph = added.zip(sound_at).map(|(a, k)| {
        let d = info.duration;
        let x = |out: &str| format!("[{k}:a:0]volume={:.3},aresample=48000,apad,atrim=0:{d}{out}", a.volume);
        match audio { Some(s) => format!("{};[0:{}]aresample=48000,apad,atrim=0:{d}[m];[m][x]amix=inputs=2:duration=longest:normalize=0[a]", x("[x]"), s.index), None => x("[a]") }
    });
    let v_map = if mark.is_some() { "[v]".to_string() } else { format!("0:{}", info.v_index) };
    let mut maps = args!["-map", v_map];
    if a_graph.is_some() { maps.extend(args!["-map", "[a]"]); } else if let Some(a) = audio { maps.extend(args!["-map", format!("0:{}", a.index)]); }
    maps.extend(args!["-map_metadata", "-1", "-sn", "-dn"]);
    let channels = if added.is_some() { Some(2) } else { audio.map(|a| a.channels) };
    let graph = |p: &Plan, sound: bool| -> Vec<String> {
        let v = mark.zip(mark_at).map(|(m, k)| mark_graph(p, info, &format!("[0:{}]", info.v_index), k, m, "[v]"));
        let g: Vec<String> = v.into_iter().chain(a_graph.clone().filter(|_| sound)).collect();
        if g.is_empty() { vec![] } else { args!["-filter_complex", g.join(";")] }
    };
    let cmd = |parts: &[&[String]]| parts.concat();
    let fast = if plan.ext == ".mp4" { args!["-movflags", "+faststart"] } else { vec![] };
    let out_arg = vec![tmp_s.clone()];

    for n in 0.. {
        let aud = audio_args(&plan, channels);
        let (g, no_mark) = (graph(&plan, true), mark.is_none());
        let span = if plan.check_quality { 0.8 } else { 0.97 };
        let mut done = false;
        if plan.two_pass.is_some() {
            log("변환", "1차 분석 시작 (두 번 나눠 인코딩해 한도 안에서 화질을 높입니다)");
            let v = video_args(&plan, info, false, no_mark);
            ff(cmd(&[&inputs, &graph(&plan, false), &args!["-map", v_map], &v, &args!["-pass", "1", "-passlogfile", "pass", "-an", "-f", "null", "-"]]), 0.0, 0.35, "1차 ")?;
            log("변환", "2차 인코딩 시작");
            ff(cmd(&[&inputs, &g, &maps, &v, &args!["-pass", "2", "-passlogfile", "pass"], &aud, &fast, &out_arg]), 0.35, span, "2차 ")?;
            done = true;
        } else if plan.gpu {
            log("변환", "그래픽카드로 인코딩 시작");
            match ff(cmd(&[&inputs, &g, &maps, &video_args(&plan, info, true, no_mark), &aud, &fast, &out_arg]), 0.0, span, "") {
                Ok(()) => done = true,
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(_) => { plan.gpu = false; log("주의", "그래픽카드를 쓸 수 없어 CPU로 다시 시작합니다"); }
            }
        }
        if !done {
            log("변환", if plan.video == Video::Copy { "원본을 그대로 옮겨 담는 중" } else { "CPU로 인코딩 시작" });
            ff(cmd(&[&inputs, &g, &maps, &video_args(&plan, info, false, no_mark), &aud, &fast, &out_arg]), 0.0, span, "")?;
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
            match quality(&tmp.0, &plan, info, mark, cancel) {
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
    fn go(i: &Info, preset: &str, speed: bool, limit: Option<u64>) -> (Done, String) { gox(i, preset, speed, limit, &Extra::default()) }
    fn gox(i: &Info, preset: &str, speed: bool, limit: Option<u64>, extra: &Extra) -> (Done, String) {
        let logs = Mutex::new(String::new());
        let last = Mutex::new(0.0);
        let d = encode(i, &Opt { preset, speed, dir: None, gpu: false, limit, extra }, never(), &|t, x| logs.lock().unwrap().push_str(&format!("{t} {x}\n")), &|p| { assert!((0.0..=1.0).contains(&p.p)); *last.lock().unwrap() = p.p; }).unwrap_or_else(|e| panic!("{e:?}\n{}", logs.lock().unwrap()));
        assert_eq!(*last.lock().unwrap(), 1.0);
        (d, logs.into_inner().unwrap())
    }
    fn base() -> Info { Info { codec: "prores".into(), pix_fmt: "yuv422p10le".into(), w: 3840, h: 2160, fps: 30.0, duration: 60.0, size: 5_000_000_000, bitrate: 7e8, bits: 10, audio: Some(AudioInfo { codec: "pcm_s16le".into(), channels: 2, index: 1 }), ..Default::default() } }

    #[test] fn 크기는_줄이기만_한다() {
        assert_eq!(fit(3840, 2160, 1080), (1920, 1080)); assert_eq!(fit(2160, 3840, 1080), (1080, 1920)); assert_eq!(fit(1280, 720, 1080), (1280, 720)); assert_eq!(fit(641, 361, 1080), (640, 360));
    }
    #[test] fn 긴_영상은_카톡_한도에_맞춘다() {
        let p = make_plan("kakao", false, &Info { duration: 1200.0, ..base() }, false, false);
        assert!(p.w.min(p.h) <= 1080 && (p.two_pass.unwrap() as f64 + p.audio_rate) * 150.0 <= KAKAO_LIMIT as f64);
        assert_eq!(make_plan("kakao", false, &base(), false, false).w, 3840);
        for d in [5.0, 60.0, 3600.0] { assert!(estimate("kakao", false, &Info { duration: d, ..base() }, false) <= KAKAO_LIMIT); }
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
        assert_eq!(make_plan("kakao", false, &i, false, false).video, Video::Copy);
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
    fn luma(file: &Path, crop: &str) -> f64 {
        let o = run("ffmpeg", &args!["-v", "error", "-ss", "1", "-i", file.display(), "-frames:v", "1", "-vf", format!("crop={crop},format=gray,signalstats,metadata=print:key=lavfi.signalstats.YAVG:file=-"), "-f", "null", "-"], None, never(), None).unwrap();
        after(&o.out, "YAVG=").and_then(number).unwrap()
    }
    #[test] fn 워터마크() {
        let d = dir("워터마크");
        make(&["-f", "lavfi", "-i", "color=c=black:s=1280x720:r=30:d=2", "-pix_fmt", "yuv420p"], &d.s("a.mp4"));
        make(&["-f", "lavfi", "-i", "color=c=black:s=1280x720:r=30:d=2", "-c:v", "prores_ks"], &d.s("b.mov"));
        make(&["-f", "lavfi", "-i", "color=c=white:s=200x100,format=rgba", "-frames:v", "1"], &d.s("흰 로고.png"));
        let x = |spot: &str, opacity| Extra { mark: Some(Mark { path: d.p("흰 로고.png"), spot: spot.into(), size: 20, opacity }), ..Default::default() };
        // 1280의 20% = 256×128, 여백 38
        let (a, b) = (one(d.p("a.mp4")), one(d.p("b.mov")));
        for (i, id, speed) in [(&a, "kakao", false), (&a, "kakao", true), (&b, "global", false), (&b, "std", false), (&b, "master", false)] {
            let (r, l) = gox(i, id, speed, None, &x("br", 1.0));
            assert!(luma(&r.out, "200:100:1010:570") > 200.0, "{id} {l}");
            assert!(luma(&r.out, "200:100:60:60") < 30.0, "{id}");
            if speed { assert!(l.contains(" 통과"), "{l}"); }
        }
        let (r, _) = gox(&a, "mail", false, None, &x("tl", 0.5));
        let v = luma(&r.out, "200:100:60:60");
        assert!((90.0..170.0).contains(&v), "{v}");
        let (r, l) = gox(&a, "mail", false, Some(60_000), &x("c", 1.0));
        assert!(r.size <= 60_000 && luma(&r.out, "100:60:590:330") > 150.0, "{l}");
    }
    #[test] fn 소리_제외와_첨부() {
        let d = dir("소리 첨부");
        make(&[SRC, &["-f", "lavfi", "-i", "sine=f=440:d=2", "-pix_fmt", "yuv420p", "-c:a", "aac"]].concat(), &d.s("있음.mp4"));
        make(&[SRC, &["-pix_fmt", "yuv420p"]].concat(), &d.s("없음.mp4"));
        make(&["-f", "lavfi", "-i", "sine=f=880:d=1"], &d.s("짧은 음악.wav"));
        make(&["-f", "lavfi", "-i", "sine=f=880:d=9"], &d.s("긴 음악.m4a"));
        assert!((probe_audio(&d.p("긴 음악.m4a")).unwrap() - 9.0).abs() < 0.2 && probe_audio(&d.p("없음.mp4")).is_err());
        let (yes, no) = (one(d.p("있음.mp4")), one(d.p("없음.mp4")));
        for id in ["kakao", "std", "master"] {
            assert!(probe(&gox(&yes, id, false, None, &Extra { no_audio: true, ..Default::default() }).0.out).unwrap().audio.is_none());
            for (i, f, mix) in [(&yes, "짧은 음악.wav", false), (&yes, "긴 음악.m4a", true), (&no, "긴 음악.m4a", true), (&no, "짧은 음악.wav", false)] {
                let (r, l) = gox(i, id, false, None, &Extra { audio: Some(AddAudio { path: d.p(f), mix, volume: 0.8 }), ..Default::default() });
                let o = probe(&r.out).unwrap();
                assert!((o.duration - 2.0).abs() < 0.15, "{id} {f} {} {l}", o.duration);
                assert!(!is_silent(&o, o.audio.as_ref().unwrap(), never()).unwrap());
            }
        }
    }
    #[test] fn 취소하면_남기지_않는다() {
        let d = dir("취소");
        make(&["-f", "lavfi", "-i", "testsrc2=s=1280x720:r=30:d=20", "-c:v", "mpeg4"], &d.s("long.avi"));
        let c = AtomicBool::new(false);
        let r = encode(&one(d.p("long.avi")), &Opt { preset: "global", speed: false, dir: None, gpu: false, limit: None, extra: &Extra::default() }, &c, &|_, _| {}, &|_| c.store(true, Ordering::Relaxed));
        assert!(matches!(r, Err(Error::Cancelled)));
        assert_eq!(list(&d.0), vec!["long.avi"]);
    }
    /// 배포 과정에서 SID_TEST_PACK(고급 코덱 팩 폴더)을 주면 실행
    #[test] fn 기본으로_못_읽는_코덱은_팩으로_읽는다() {
        let Ok(pack) = std::env::var("SID_TEST_PACK") else { return };
        let pack = PathBuf::from(pack).canonicalize().unwrap();
        let d = dir("코덱 팩");
        let av1 = d.s("새 코덱.webm");
        let mut a = args!["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=2", "-f", "lavfi", "-i", "sine=d=2", "-c:v", "libsvtav1", "-c:a", "libopus"];
        a.push(av1.clone());
        run(&tool(Some(&pack), "ffmpeg"), &a, None, never(), None).unwrap();
        set_pack_dir(None);
        let (i, e, need) = collect_all(&[d.p("새 코덱.webm")], 30);
        assert!(i.is_empty() && e.len() == 1 && need.len() == 1, "{e:?}");
        set_pack_dir(Some(pack));
        let i = one(d.p("새 코덱.webm"));
        assert!(i.tools.is_some());
        let (r, l) = go(&i, "kakao", false, None);
        let o = probe(&r.out).unwrap();
        assert_eq!(o.codec, "h264"); assert!(o.audio.is_some(), "{l}");
        set_pack_dir(None);
    }
    #[test] fn 잘못된_파일은_이유를_알린다() {
        let d = dir("오류");
        fs::write(d.p("bad.mp4"), "x").unwrap(); fs::write(d.p("a.txt"), "x").unwrap();
        let (i, e) = collect(&[d.p("bad.mp4"), d.p("a.txt")], 30);
        assert!(i.is_empty() && e.len() == 2, "{e:?}");
    }
}
