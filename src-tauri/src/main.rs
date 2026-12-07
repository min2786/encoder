#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use sid_encoder_core::engine::{self, Info};
use sid_encoder_core::{presets, update};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::window::{ProgressBarState, ProgressBarStatus};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_notification::NotificationExt;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct Settings { preset: String, mode: String, dir: String, #[serde(rename = "useDir")] use_dir: bool, notify: bool, fps: u32, gpu: bool }
impl Default for Settings {
    fn default() -> Self { Settings { preset: "kakao".into(), mode: "quality".into(), dir: String::new(), use_dir: false, notify: true, fps: 30, gpu: false } }
}
impl Settings {
    fn fix(mut self) -> Self {
        if !presets::PRESETS.contains(&self.preset.as_str()) { self.preset = "kakao".into(); }
        if self.mode != "speed" { self.mode = "quality".into(); }
        if ![24, 25, 30, 60].contains(&self.fps) { self.fps = 30; }
        self
    }
}

#[derive(Default)]
struct App {
    settings: Mutex<Settings>,
    files: Mutex<BTreeMap<u64, Info>>,
    next: Mutex<u64>,
    job: Mutex<Option<Arc<AtomicBool>>>,
    outputs: Mutex<Vec<PathBuf>>,
    update: Mutex<Value>,
    release: Mutex<Option<update::Release>>,
    installer: Mutex<Option<PathBuf>>,
    told: Mutex<String>,
    selftest: Option<PathBuf>,
}
type S<'a> = State<'a, App>;

fn settings_file(app: &AppHandle) -> Option<PathBuf> { app.path().app_config_dir().ok().map(|d| d.join("settings.json")) }
fn save_settings(app: &AppHandle, s: &Settings) {
    if let Some(f) = settings_file(app) {
        let _ = f.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(f, serde_json::to_string(s).unwrap_or_default());
    }
}
fn notify(app: &AppHandle, title: &str, body: &str) { let _ = app.notification().builder().title(title).body(body).show(); }

#[tauri::command]
fn init(app: AppHandle, st: S) -> Value {
    json!({ "version": app.package_info().version.to_string(), "settings": *st.settings.lock().unwrap(), "update": *st.update.lock().unwrap(), "selftest": st.selftest.is_some() })
}
#[tauri::command]
fn set_setting(app: AppHandle, st: S, key: String, value: Value) {
    let mut g = st.settings.lock().unwrap();
    let mut v = serde_json::to_value(&*g).unwrap();
    v[key] = value;
    if let Ok(n) = serde_json::from_value::<Settings>(v) { *g = n.fix(); save_settings(&app, &g); }
}

fn add(st: &App, paths: &[PathBuf]) -> Value {
    let fps = st.settings.lock().unwrap().fps;
    let (items, errors) = engine::collect(paths, fps);
    let mut added = vec![];
    for i in items {
        let id = {
            let mut files = st.files.lock().unwrap();
            if files.values().any(|f| f.path == i.path) { continue; }
            let mut n = st.next.lock().unwrap();
            *n += 1;
            files.insert(*n, i.clone());
            *n
        };
        added.push(json!({ "id": id, "name": i.name, "size": i.size, "duration": i.duration, "audio": i.audio.is_some(), "thumb": engine::thumbnail(&i) }));
    }
    json!({ "added": added, "errors": errors })
}
#[tauri::command(async)]
fn add_files(st: S, paths: Vec<PathBuf>) -> Value { add(&st, &paths) }
#[tauri::command(async)]
fn pick_files(app: AppHandle, st: S) -> Value {
    let picked = app.dialog().file().add_filter("영상·이미지", &engine::all_ext()).blocking_pick_files().unwrap_or_default();
    add(&st, &picked.into_iter().filter_map(|f| f.into_path().ok()).collect::<Vec<_>>())
}
#[tauri::command]
fn remove_file(st: S, id: u64) { if st.job.lock().unwrap().is_none() { st.files.lock().unwrap().remove(&id); } }
#[tauri::command(async)]
fn pick_dir(app: AppHandle, st: S) -> Settings {
    if let Some(d) = app.dialog().file().blocking_pick_folder().and_then(|f| f.into_path().ok()) {
        let mut g = st.settings.lock().unwrap();
        g.dir = d.display().to_string();
        g.use_dir = true;
        save_settings(&app, &g);
    }
    st.settings.lock().unwrap().clone()
}
#[tauri::command]
fn estimate(st: S, ids: Vec<u64>) -> Value {
    let files = st.files.lock().unwrap();
    let sum = |p: &str, speed: bool| ids.iter().filter_map(|i| files.get(i)).map(|i| presets::estimate(p, speed, i)).sum::<u64>();
    json!({ "kakao": { "quality": sum("kakao", false), "speed": sum("kakao", true) }, "mail": sum("mail", false), "global": sum("global", false), "std": sum("std", false), "master": sum("master", false) })
}

#[tauri::command]
fn start(app: AppHandle, st: S, ids: Vec<u64>, preset: String, mode: String) {
    let list: Vec<(u64, Info)> = { let f = st.files.lock().unwrap(); ids.iter().filter_map(|i| Some((*i, f.get(i)?.clone()))).collect() };
    let mut job = st.job.lock().unwrap();
    if job.is_some() || list.is_empty() || !presets::PRESETS.contains(&preset.as_str()) { return; }
    let cancel = Arc::new(AtomicBool::new(false));
    *job = Some(cancel.clone());
    st.outputs.lock().unwrap().clear();
    let set = st.settings.lock().unwrap().clone();
    std::thread::spawn(move || {
        keep_awake();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&app, &list, &preset, mode == "speed", &set, &cancel)));
        *app.state::<App>().job.lock().unwrap() = None;
        let last = r.unwrap_or_else(|_| json!({ "type": "cancelled" }));
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.set_progress_bar(ProgressBarState { status: Some(ProgressBarStatus::None), progress: None });
            if last["type"] == "done" && !w.is_focused().unwrap_or(true) { notify(&app, "SID Encoder", "인코딩을 마쳤습니다."); }
        }
        let _ = app.emit("encode", last);
    });
}

fn work(app: &AppHandle, list: &[(u64, Info)], preset: &str, speed: bool, set: &Settings, cancel: &AtomicBool) -> Value {
    let t0 = Instant::now();
    let emit = |v: Value| { let _ = app.emit("encode", v); };
    let log = |tag: &str, text: &str| emit(json!({ "type": "log", "tag": tag, "text": text }));
    let weight = |i: &Info| i.duration.max(0.1);
    let all: f64 = list.iter().map(|(_, i)| weight(i)).sum();
    let (mut before, mut ok, mut failed, mut total) = (0.0, 0, 0, 0);
    let dir = (set.use_dir && !set.dir.is_empty()).then(|| Path::new(&set.dir));
    let win = app.get_webview_window("main");
    for (id, info) in list {
        emit(json!({ "type": "file", "id": id }));
        let opt = engine::Opt { preset, speed, dir, gpu: set.gpu, limit: None };
        let r = engine::encode(info, &opt, cancel, &log, &|p| {
            let overall = (before + weight(info) * p.p) / all;
            if let Some(w) = &win { let _ = w.set_progress_bar(ProgressBarState { status: Some(ProgressBarStatus::Normal), progress: Some((overall * 100.0) as u64) }); }
            emit(json!({ "type": "progress", "id": id, "p": p.p, "frame": p.frame, "frames": p.frames, "speed": p.speed, "bytes": p.bytes, "overall": overall, "elapsed": t0.elapsed().as_secs_f64() }));
        });
        match r {
            Ok(d) => {
                ok += 1;
                total += d.size;
                let st = app.state::<App>();
                let mut outs = st.outputs.lock().unwrap();
                emit(json!({ "type": "fileDone", "id": id, "name": d.out.file_name().unwrap_or_default().to_string_lossy(), "size": d.size, "out": outs.len() }));
                outs.push(d.out);
            }
            Err(engine::Error::Cancelled) => return json!({ "type": "cancelled" }),
            Err(e) => {
                failed += 1;
                log("오류", &format!("{}: {}", info.name, e.friendly()));
                emit(json!({ "type": "fileFail", "id": id }));
            }
        }
        before += weight(info);
    }
    log("완료", &if failed > 0 { format!("성공 {ok}개, 실패 {failed}개") } else { format!("영상 {ok}개를 모두 저장했습니다") });
    json!({ "type": "done", "ok": ok, "failed": failed, "total": total, "seconds": t0.elapsed().as_secs_f64() })
}
/// 인코딩하는 동안 절전 방지 (이 스레드가 끝나면 풀림)
fn keep_awake() {
    #[cfg(windows)]
    unsafe { use windows_sys::Win32::System::Power::*; SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED); }
}
#[tauri::command]
fn cancel(st: S) { if let Some(c) = &*st.job.lock().unwrap() { c.store(true, Ordering::Relaxed); } }

fn existing(st: &App) -> Vec<PathBuf> { st.outputs.lock().unwrap().iter().filter(|p| p.exists()).cloned().collect() }
#[tauri::command(async)]
fn open_out(st: S) { if let Some(p) = existing(&st).first() { let _ = tauri_plugin_opener::reveal_item_in_dir(p); } }
#[tauri::command]
fn drag_out(app: AppHandle, st: S, index: usize) {
    let Some(p) = st.outputs.lock().unwrap().get(index).filter(|p| p.exists()).cloned() else { return };
    let Some(w) = app.get_webview_window("main") else { return };
    #[cfg(windows)]
    {
        let w2 = w.clone();
        let _ = w.run_on_main_thread(move || {
            let _ = drag::start_drag(&w2, drag::DragItem::Files(vec![p]), drag::Image::Raw(include_bytes!("../icons/drag.png").to_vec()), |_, _| {}, drag::Options::default());
        });
    }
    #[cfg(not(windows))]
    let _ = (p, w);
}

#[tauri::command(async)]
fn kakao(st: S) -> Value {
    let list = existing(&st);
    if list.is_empty() { return json!({ "ok": false, "reason": "보낼 파일이 없습니다" }); }
    if !cfg!(windows) { return json!({ "ok": true, "opened": false, "count": list.len() }); }
    let ps = r#"$ErrorActionPreference='Stop'
Set-Clipboard -LiteralPath ($env:SID_FILES -split '\|')
if ($env:SID_NOOPEN) { 'copied'; exit }
$exe = (Get-Process KakaoTalk -ErrorAction SilentlyContinue | Select-Object -First 1).Path
if (-not $exe) { $exe = @("${env:ProgramFiles(x86)}\Kakao\KakaoTalk\KakaoTalk.exe","$env:ProgramFiles\Kakao\KakaoTalk\KakaoTalk.exe","$env:LOCALAPPDATA\Kakao\KakaoTalk\KakaoTalk.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1 }
if ($exe) { Start-Process -FilePath $exe; 'opened' } else { 'copied' }"#;
    let files = list.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("|");
    let mut c = powershell(ps);
    c.env("SID_FILES", files);
    if st.selftest.is_some() { c.env("SID_NOOPEN", "1"); }
    match c.output() {
        Ok(o) if o.status.success() => json!({ "ok": true, "opened": String::from_utf8_lossy(&o.stdout).contains("opened"), "count": list.len() }),
        _ => json!({ "ok": false, "reason": "파일을 복사하지 못했습니다" }),
    }
}
fn powershell(script: &str) -> std::process::Command {
    use base64::Engine as _;
    let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let mut c = std::process::Command::new(format!("{root}\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"));
    c.args(["-NoProfile", "-NonInteractive", "-STA", "-EncodedCommand", &base64::engine::general_purpose::STANDARD.encode(utf16)]);
    engine::hidden(&mut c);
    c
}
#[tauri::command(async)]
fn save_log(app: AppHandle, name: String, text: String) {
    if let Some(p) = app.dialog().file().set_file_name(name).add_filter("텍스트", &["txt"]).blocking_save_file().and_then(|f| f.into_path().ok()) {
        let _ = std::fs::write(p, format!("\u{feff}{}", text.replace('\n', "\r\n")));
    }
}

/* 업데이트 */
fn set_update(app: &AppHandle, patch: Value) {
    let st = app.state::<App>();
    let mut u = st.update.lock().unwrap();
    for (k, v) in patch.as_object().unwrap() { u[k] = v.clone(); }
    let _ = app.emit("update", u.clone());
}
fn do_check(app: &AppHandle, manual: bool) {
    let st = app.state::<App>();
    if matches!(st.update.lock().unwrap()["stage"].as_str(), Some("install" | "done")) { return; }
    if manual { set_update(app, json!({ "stage": "check", "error": "" })); }
    match update::check() {
        Ok(r) if update::newer(&r.version, &app.package_info().version.to_string()) => {
            set_update(app, json!({ "stage": "found", "version": r.version, "notes": r.notes, "size": r.size, "error": "" }));
            let mut told = st.told.lock().unwrap();
            if st.settings.lock().unwrap().notify && *told != r.version { notify(app, "SID Encoder 업데이트", &format!("새 버전 {}이 나왔습니다.", r.version)); *told = r.version.clone(); }
            *st.release.lock().unwrap() = Some(r);
        }
        Ok(_) => set_update(app, json!({ "stage": "latest", "error": "" })),
        Err(_) if manual => set_update(app, json!({ "stage": "idle", "error": "업데이트를 확인하지 못했습니다. 인터넷 연결을 확인해 주세요." })),
        Err(_) => {}
    }
}
#[tauri::command(async)]
fn check_update(app: AppHandle) { do_check(&app, true) }
#[tauri::command(async)]
fn install_update(app: AppHandle) { let _ = do_download(&app); }
fn do_download(app: &AppHandle) -> Result<(), String> {
    let st = app.state::<App>();
    if st.job.lock().unwrap().is_some() || st.update.lock().unwrap()["stage"] != "found" { return Err("지금은 설치할 수 없습니다".into()); }
    let r = st.release.lock().unwrap().clone().ok_or("새 버전이 없습니다")?;
    set_update(app, json!({ "stage": "install", "percent": 0, "got": 0, "error": "" }));
    let last = Mutex::new(Instant::now());
    let res = update::download(&r, &std::env::temp_dir().join("sid-encoder-update"), &|got| {
        let mut l = last.lock().unwrap();
        if l.elapsed() > Duration::from_millis(120) { *l = Instant::now(); set_update(app, json!({ "percent": got as f64 * 100.0 / r.size.max(1) as f64, "got": got })); }
    });
    match res {
        Ok(p) => { *st.installer.lock().unwrap() = Some(p); set_update(app, json!({ "stage": "done", "percent": 100 })); Ok(()) }
        Err(e) => { set_update(app, json!({ "stage": "found", "error": format!("내려받지 못했습니다. 잠시 뒤 다시 시도해 주세요. ({e})") })); Err(e) }
    }
}
#[tauri::command]
fn restart(app: AppHandle, st: S) {
    if st.job.lock().unwrap().is_some() { return; }
    let Some(p) = st.installer.lock().unwrap().clone() else { return };
    match update::launch(&p) {
        Ok(()) => app.exit(0),
        Err(_) => { *st.installer.lock().unwrap() = None; set_update(&app, json!({ "stage": "found", "error": "설치를 시작하지 못했습니다. 다시 시도해 주세요." })); }
    }
}

/* 설치본 자체 점검 (자동 배포 때만 사용) */
#[tauri::command(async)]
fn selftest_prepare(st: S) -> Result<Value, String> {
    let d = st.selftest.clone().ok_or("")?;
    let f: Vec<String> = ["생활가전_제품영상.mov", "산업장비.mov"].iter().map(|n| d.join(n).display().to_string()).collect();
    let e = |e: engine::Error| e.friendly();
    engine::ffmpeg(&["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=1920x1080:r=30:d=4", "-f", "lavfi", "-i", "sine=d=4", "-c:v", "prores_ks", "-c:a", "pcm_s16le", &f[0]]).map_err(e)?;
    engine::ffmpeg(&["-v", "error", "-y", "-f", "lavfi", "-i", "mandelbrot=s=1920x1080:r=30", "-t", "2", "-c:v", "prores_ks", &f[1]]).map_err(e)?;
    Ok(add(&st, &f.iter().map(PathBuf::from).collect::<Vec<_>>()))
}
#[tauri::command(async)]
fn selftest_shot(app: AppHandle, st: S, name: String) {
    let Some(d) = st.selftest.clone() else { return };
    if let Some(w) = app.get_webview_window("main") { let _ = w.set_focus(); }
    let out = d.join(format!("{}.png", name)).display().to_string();
    if cfg!(windows) {
        let mut c = powershell("Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b=[Windows.Forms.Screen]::PrimaryScreen.Bounds; $i=New-Object Drawing.Bitmap $b.Width,$b.Height; [Drawing.Graphics]::FromImage($i).CopyFromScreen(0,0,0,0,$i.Size); $i.Save($env:SID_SHOT)");
        let _ = c.env("SID_SHOT", out).output();
    } else { let _ = std::process::Command::new("import").args(["-window", "root", &out]).output(); }
}
#[tauri::command(async)]
fn selftest_done(app: AppHandle, st: S, mut result: Value) {
    let Some(d) = st.selftest.clone() else { return };
    result["version"] = json!(app.package_info().version.to_string());
    result["outputs"] = json!(existing(&st).len());
    result["update"] = json!(update::check().map_or_else(|e| e, |r| r.version));
    let _ = std::fs::write(d.join("result.json"), serde_json::to_string_pretty(&result).unwrap());
    app.exit(0);
}

fn main() {
    let arg = |k: &str| std::env::args().find_map(|a| a.strip_prefix(k).map(String::from));
    let selftest = arg("--selftest=").map(PathBuf::from);
    let update_now = std::env::args().any(|a| a == "--update-now");
    let mut b = tauri::Builder::default();
    if selftest.is_none() {
        b = b.plugin(tauri_plugin_single_instance::init(|app, _, _| if let Some(w) = app.get_webview_window("main") { let _ = w.unminimize(); let _ = w.set_focus(); }));
    }
    b.plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .manage(App { update: Mutex::new(json!({ "stage": "idle" })), selftest: selftest.clone(), ..Default::default() })
        .invoke_handler(tauri::generate_handler![init, set_setting, add_files, pick_files, remove_file, pick_dir, estimate, start, cancel, open_out, drag_out, kakao, save_log, check_update, install_update, restart, selftest_prepare, selftest_shot, selftest_done])
        .setup(move |app| {
            let h = app.handle().clone();
            if cfg!(windows) {
                let bundled = app.path().resource_dir()?.join("ffmpeg");
                let dev = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("vendor").join("ffmpeg");
                if let Some(d) = [bundled, dev].into_iter().find(|d| d.exists()) { engine::set_bin_dir(d); }
            }
            if selftest.is_none() {
                if let Some(s) = settings_file(&h).and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str::<Settings>(&t).ok()) { *h.state::<App>().settings.lock().unwrap() = s.fix(); }
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(4));
                    if update_now { // 배포 과정에서 업데이트가 실제로 되는지 확인할 때 사용
                        do_check(&h, true);
                        if do_download(&h).is_ok() { restart(h.clone(), h.state::<App>()); }
                        return;
                    }
                    loop { do_check(&h, false); std::thread::sleep(Duration::from_secs(4 * 3600)); }
                });
            }
            Ok(())
        })
        .on_window_event(|w, e| {
            let WindowEvent::CloseRequested { api, .. } = e else { return };
            let app = w.app_handle().clone();
            if app.state::<App>().job.lock().unwrap().is_none() { return; }
            api.prevent_close();
            std::thread::spawn(move || {
                let yes = app.dialog().message("인코딩 중입니다. 멈추고 닫을까요?\n지금 변환하던 영상은 저장되지 않습니다.").title("SID Encoder").kind(MessageDialogKind::Warning)
                    .buttons(MessageDialogButtons::OkCancelCustom("멈추고 닫기".into(), "계속 인코딩".into())).blocking_show();
                if !yes { return; }
                cancel(app.state::<App>());
                for _ in 0..100 { if app.state::<App>().job.lock().unwrap().is_none() { break; } std::thread::sleep(Duration::from_millis(50)); }
                app.exit(0);
            });
        })
        .run(tauri::generate_context!())
        .expect("SID Encoder를 시작하지 못했습니다");
}
