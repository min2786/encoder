//! 열려 있는 카톡 채팅방을 찾아, 사용자가 고른 방에 파일을 보냅니다.
//! 방을 추측하지 않습니다: 고른 창이 그대로인지 확인하고, 앞에 있는 창이 카톡이 아니면 바로 멈춥니다.
use std::path::PathBuf;

#[derive(serde::Serialize, Clone, Debug)]
pub struct Room { pub id: i64, pub title: String }

#[cfg(windows)]
mod imp {
    use super::*;
    use std::{mem, ptr, thread::sleep, time::{Duration, Instant}};
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::System::Threading::*;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    fn text(h: HWND) -> String {
        let mut b = [0u16; 512];
        let n = unsafe { GetWindowTextW(h, b.as_mut_ptr(), b.len() as i32) };
        String::from_utf16_lossy(&b[..n.max(0) as usize])
    }
    fn class(h: HWND) -> String {
        let mut b = [0u16; 128];
        let n = unsafe { GetClassNameW(h, b.as_mut_ptr(), b.len() as i32) };
        String::from_utf16_lossy(&b[..n.max(0) as usize]).to_lowercase()
    }
    fn pid(h: HWND) -> u32 { let mut p = 0; unsafe { GetWindowThreadProcessId(h, &mut p) }; p }
    fn image(pid: u32) -> Option<PathBuf> {
        unsafe {
            let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if p.is_null() { return None; }
            let (mut b, mut n) = ([0u16; 1024], 1024u32);
            let ok = QueryFullProcessImageNameW(p, 0, b.as_mut_ptr(), &mut n);
            CloseHandle(p);
            (ok != 0).then(|| PathBuf::from(String::from_utf16_lossy(&b[..n as usize])))
        }
    }
    fn is_kakao(h: HWND) -> bool {
        image(pid(h)).and_then(|p| Some(p.file_name()?.to_str()?.eq_ignore_ascii_case("KakaoTalk.exe"))).unwrap_or(false)
    }

    unsafe extern "system" fn collect(h: HWND, l: LPARAM) -> BOOL { (*(l as *mut Vec<HWND>)).push(h); 1 }
    fn top_windows() -> Vec<HWND> { let mut v = vec![]; unsafe { EnumWindows(Some(collect), &mut v as *mut _ as LPARAM) }; v }
    /// 글을 쓰는 칸(RichEdit)
    fn editor(h: HWND) -> Option<HWND> {
        let mut v: Vec<HWND> = vec![];
        unsafe { EnumChildWindows(h, Some(collect), &mut v as *mut _ as LPARAM) };
        v.into_iter().find(|c| class(*c).contains("richedit"))
    }

    pub fn rooms() -> Vec<Room> {
        let mut v: Vec<Room> = top_windows().into_iter().filter(|h| unsafe { IsWindowVisible(*h) } != 0).filter_map(|h| {
            let t = text(h);
            let name = t.trim();
            if name.is_empty() || name == "카카오톡" || name.starts_with("KakaoTalk") { return None; }
            (is_kakao(h) && editor(h).is_some()).then(|| Room { id: h as isize as i64, title: t.clone() })
        }).collect();
        v.sort_by(|a, b| a.title.cmp(&b.title).then(a.id.cmp(&b.id)));
        v
    }

    fn keys(list: &[(u16, bool)]) -> bool {
        let inputs: Vec<INPUT> = list.iter().map(|(vk, up)| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: *vk, wScan: 0, dwFlags: if *up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 } } }).collect();
        unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), mem::size_of::<INPUT>() as i32) == inputs.len() as u32 }
    }
    fn wait(ms: u64, mut f: impl FnMut() -> bool) -> bool {
        let t = Instant::now();
        loop { if f() { return true; } if t.elapsed() > Duration::from_millis(ms) { return false; } sleep(Duration::from_millis(40)); }
    }

    fn front(h: HWND) -> bool {
        unsafe {
            if IsIconic(h) != 0 { ShowWindow(h, SW_RESTORE); }
            SetForegroundWindow(h);
            wait(2500, || { let f = GetForegroundWindow(); if f != h { SetForegroundWindow(h); } f == h })
        }
    }
    fn focus_editor(h: HWND) {
        if let Some(e) = editor(h) {
            unsafe {
                let (me, them) = (GetCurrentThreadId(), GetWindowThreadProcessId(h, ptr::null_mut()));
                AttachThreadInput(me, them, 1);
                SetFocus(e);
                AttachThreadInput(me, them, 0);
            }
        }
    }
    /// w가 고른 방이 아닌 다른 채팅방에 딸린 창인지
    fn of_other_room(w: HWND, room: &Room) -> bool {
        let (root, own) = unsafe { (GetAncestor(w, GA_ROOTOWNER), GetWindow(w, GW_OWNER)) };
        rooms().iter().any(|r| r.id != room.id && [w, root, own].iter().any(|x| *x as isize as i64 == r.id))
    }
    fn dialogs(p: u32) -> Vec<HWND> { top_windows().into_iter().filter(|w| unsafe { IsWindowVisible(*w) } != 0 && pid(*w) == p && class(*w) == "#32770").collect() }

    /// 카톡이 "전송할까요?" 창을 띄우면 Enter. 띄우지 않으면 바로 보낸 것
    fn confirm(h: HWND, room: &Room, ms: u64) -> Result<bool, String> {
        let p = pid(h);
        let mut w: HWND = ptr::null_mut();
        let shown = wait(ms, || { w = unsafe { GetForegroundWindow() }; !w.is_null() && w != h && pid(w) == p });
        if !shown { return Ok(false); }
        sleep(Duration::from_millis(500));
        if unsafe { GetForegroundWindow() } != w || of_other_room(w, room) { return Err("다른 창이 앞으로 나와 멈췄습니다. 카톡 화면을 확인해 주세요".into()); }
        keys(&[(VK_RETURN, false), (VK_RETURN, true)]);
        if !wait(6000, || unsafe { IsWindow(w) == 0 || IsWindowVisible(w) == 0 }) { return Err("전송 확인 창이 닫히지 않았습니다. 카톡에서 확인해 주세요".into()); }
        Ok(true)
    }

    /// 카톡의 파일 전송 단축키(Ctrl+T)로 열리는 파일 선택 창에 경로를 넣음. 창이 안 열리면 Ok(false)
    fn by_dialog(h: HWND, room: &Room, files: &[PathBuf]) -> Result<bool, String> {
        let p = pid(h);
        let before = dialogs(p);
        if !front(h) { return Err("채팅방을 앞으로 가져오지 못했습니다. 채팅방을 한 번 클릭한 뒤 다시 시도해 주세요".into()); }
        focus_editor(h);
        sleep(Duration::from_millis(250));
        if unsafe { GetForegroundWindow() } != h || text(h) != room.title { return Err("다른 창이 앞으로 나와 보내지 않았습니다".into()); }
        if !keys(&[(VK_CONTROL, false), (0x54, false), (0x54, true), (VK_CONTROL, true)]) { return Err("카톡이 키 입력을 받지 않습니다. 카톡이 관리자 권한으로 실행 중인지 확인해 주세요".into()); }
        let mut d: HWND = ptr::null_mut();
        let mut edit: HWND = ptr::null_mut();
        let found = wait(12000, || {
            for w in dialogs(p).into_iter().filter(|w| !before.contains(w)) {
                let mut kids: Vec<HWND> = vec![];
                unsafe { EnumChildWindows(w, Some(collect), &mut kids as *mut _ as LPARAM) };
                if let Some(e) = kids.into_iter().find(|c| class(*c) == "edit" && class(unsafe { GetParent(*c) }) == "combobox") { d = w; edit = e; return true; }
            }
            false
        });
        if !found { return Ok(false); }
        let close = || { unsafe { PostMessageW(d, WM_COMMAND, 2, 0) }; };
        if of_other_room(d, room) { close(); return Err("다른 채팅방의 창이라 보내지 않았습니다".into()); }
        sleep(Duration::from_millis(600));
        let put = |t: &str| {
            let w: Vec<u16> = t.encode_utf16().chain([0]).collect();
            unsafe { SendMessageW(edit, WM_SETTEXT, 0, w.as_ptr() as LPARAM); }
            sleep(Duration::from_millis(250));
            unsafe { PostMessageW(d, WM_COMMAND, 1, 0); }
        };
        let gone = || unsafe { IsWindow(d) == 0 || IsWindowVisible(d) == 0 };
        if let [one] = files { put(&one.display().to_string()); } else {
            // 여러 개: 폴더로 이동한 뒤 이름을 한꺼번에
            put(&files[0].parent().unwrap_or(&files[0]).display().to_string());
            sleep(Duration::from_millis(1200));
            if gone() { return Err("파일 선택 창이 닫혔습니다. 다시 시도해 주세요".into()); }
            put(&files.iter().map(|f| format!("\"{}\"", f.file_name().unwrap_or_default().to_string_lossy())).collect::<Vec<_>>().join(" "));
        }
        if !wait(6000, gone) { close(); return Err("카톡의 파일 선택 창에 파일을 넣지 못했습니다".into()); }
        confirm(h, room, 2500)?;
        Ok(true)
    }

    pub fn send(room: &Room, files: &[PathBuf]) -> Result<(), String> {
        let h = room.id as isize as HWND;
        if !rooms().iter().any(|r| r.id == room.id && r.title == room.title) { return Err("고른 채팅방이 닫혔습니다. 다시 골라 주세요".into()); }
        if by_dialog(h, room, &same_folder(files)?)? { return Ok(()); }
        Err("카톡의 파일전송 창이 열리지 않았습니다. 작업 목록에서 영상을 채팅방으로 직접 끌어다 놓아 주세요".into())
    }
    /// 파일 선택 창은 한 폴더씩만 고를 수 있음
    fn same_folder(files: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
        if files.iter().any(|f| f.parent() != files[0].parent()) { return Err("서로 다른 폴더에 있는 영상은 완료 내역에서 하나씩 보내 주세요".into()); }
        Ok(files.to_vec())
    }

    pub fn open() -> bool {
        let running = top_windows().into_iter().find(|h| is_kakao(*h)).and_then(|h| image(pid(h)));
        let dirs = ["ProgramFiles(x86)", "ProgramFiles", "ProgramW6432", "LOCALAPPDATA"];
        let exe = running.or_else(|| dirs.iter().filter_map(|k| std::env::var_os(k)).map(|d| PathBuf::from(d).join("Kakao\\KakaoTalk\\KakaoTalk.exe")).find(|p| p.exists()));
        exe.is_some_and(|e| tauri_plugin_opener::open_path(e, None::<&str>).is_ok())
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    pub fn rooms() -> Vec<Room> { if std::env::var_os("SID_FAKE_ROOMS").is_some() { ["다른 거래처", "확인 거래처", "테스트 거래처"].iter().enumerate().map(|(i, t)| Room { id: i as i64 + 1, title: t.to_string() }).collect() } else { vec![] } }
    pub fn send(_: &Room, _: &[PathBuf]) -> Result<(), String> { Ok(()) }
    pub fn open() -> bool { false }
}
pub use imp::{open, rooms, send};
