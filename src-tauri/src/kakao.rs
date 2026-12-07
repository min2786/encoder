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
    use windows_sys::Win32::System::DataExchange::*;
    use windows_sys::Win32::System::Memory::*;
    use windows_sys::Win32::System::Threading::*;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const CF_HDROP: u32 = 15;

    fn text(h: HWND) -> String {
        let mut b = [0u16; 512];
        let n = unsafe { GetWindowTextW(h, b.as_mut_ptr(), b.len() as i32) };
        String::from_utf16_lossy(&b[..n.max(0) as usize])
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
        v.into_iter().find(|c| {
            let mut b = [0u16; 128];
            let n = unsafe { GetClassNameW(*c, b.as_mut_ptr(), b.len() as i32) };
            String::from_utf16_lossy(&b[..n.max(0) as usize]).to_lowercase().contains("richedit")
        })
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

    unsafe fn global(bytes: &[u8]) -> Option<HANDLE> {
        let g = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
        if g.is_null() { return None; }
        let p = GlobalLock(g) as *mut u8;
        if p.is_null() { GlobalFree(g); return None; }
        ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        GlobalUnlock(g);
        Some(g as HANDLE)
    }
    /// 탐색기에서 Ctrl+C 한 것과 같은 형식으로 복사
    pub fn copy(owner: isize, files: &[PathBuf]) -> Result<(), String> {
        use std::os::windows::ffi::OsStrExt;
        let mut drop = vec![];
        for x in [20u32, 0, 0, 0, 1] { drop.extend(x.to_le_bytes()); } // DROPFILES { pFiles, pt, fNC, fWide }
        for f in files { for u in f.as_os_str().encode_wide().chain([0]) { drop.extend(u.to_le_bytes()); } }
        drop.extend([0, 0]);
        let err = || "파일을 복사하지 못했습니다".to_string();
        unsafe {
            let t = Instant::now();
            while OpenClipboard(owner as HWND) == 0 {
                if t.elapsed() > Duration::from_secs(2) { return Err("다른 프로그램이 클립보드를 쓰고 있습니다".into()); }
                sleep(Duration::from_millis(50));
            }
            EmptyClipboard();
            let mut ok = false;
            if let Some(g) = global(&drop) { ok = !SetClipboardData(CF_HDROP, g).is_null(); }
            let name: Vec<u16> = "Preferred DropEffect\0".encode_utf16().collect();
            if let (true, Some(g)) = (ok, global(&1u32.to_le_bytes())) { SetClipboardData(RegisterClipboardFormatW(name.as_ptr()), g); }
            CloseClipboard();
            if ok { Ok(()) } else { Err(err()) }
        }
    }

    fn keys(list: &[(u16, bool)]) -> bool {
        let inputs: Vec<INPUT> = list.iter().map(|(vk, up)| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: *vk, wScan: 0, dwFlags: if *up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 } } }).collect();
        unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), mem::size_of::<INPUT>() as i32) == inputs.len() as u32 }
    }
    fn wait(ms: u64, mut f: impl FnMut() -> bool) -> bool {
        let t = Instant::now();
        loop { if f() { return true; } if t.elapsed() > Duration::from_millis(ms) { return false; } sleep(Duration::from_millis(40)); }
    }

    pub fn send(owner: isize, room: &Room, files: &[PathBuf]) -> Result<(), String> {
        let h = room.id as isize as HWND;
        if !rooms().iter().any(|r| r.id == room.id && r.title == room.title) { return Err("고른 채팅방이 닫혔습니다. 다시 골라 주세요".into()); }
        copy(owner, files)?;
        let kakao = pid(h);
        unsafe {
            if IsIconic(h) != 0 { ShowWindow(h, SW_RESTORE); }
            SetForegroundWindow(h);
            if !wait(2500, || { let f = GetForegroundWindow(); if f != h { SetForegroundWindow(h); } f == h }) {
                return Err("채팅방을 앞으로 가져오지 못했습니다. 파일은 복사해 두었으니 채팅방에서 Ctrl+V를 눌러 주세요".into());
            }
            if let Some(e) = editor(h) {
                let (me, them) = (GetCurrentThreadId(), GetWindowThreadProcessId(h, ptr::null_mut()));
                AttachThreadInput(me, them, 1);
                SetFocus(e);
                AttachThreadInput(me, them, 0);
            }
            sleep(Duration::from_millis(250));
            if GetForegroundWindow() != h || text(h) != room.title { return Err("다른 창이 앞으로 나와 보내지 않았습니다".into()); }
            if !keys(&[(VK_CONTROL, false), (0x56, false), (0x56, true), (VK_CONTROL, true)]) {
                return Err("카톡이 키 입력을 받지 않습니다. 카톡이 관리자 권한으로 실행 중인지 확인해 주세요".into());
            }
            // 카톡의 "파일 전송" 확인 창
            let mut popup: HWND = ptr::null_mut();
            let shown = wait(8000, || { popup = GetForegroundWindow(); !popup.is_null() && popup != h && pid(popup) == kakao });
            if !shown { return Err("카톡의 전송 확인 창이 나타나지 않았습니다. 파일은 복사해 두었으니 채팅방에서 Ctrl+V를 눌러 주세요".into()); }
            sleep(Duration::from_millis(500));
            // 확인 창이 고른 채팅방에서 뜬 것이 맞는지 확인
            let (root, owner_w) = (GetAncestor(popup, GA_ROOTOWNER), GetWindow(popup, GW_OWNER));
            let other_room = rooms().iter().any(|r| r.id != room.id && (r.id == popup as isize as i64 || r.id == root as isize as i64 || r.id == owner_w as isize as i64));
            if other_room || GetForegroundWindow() != popup { return Err("다른 창이 앞으로 나와 보내지 않았습니다".into()); }
            keys(&[(VK_RETURN, false), (VK_RETURN, true)]);
            if !wait(6000, || IsWindow(popup) == 0 || IsWindowVisible(popup) == 0) { return Err("전송 확인 창이 닫히지 않았습니다. 카톡에서 확인해 주세요".into()); }
        }
        Ok(())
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
    pub fn rooms() -> Vec<Room> { if std::env::var_os("SID_FAKE_ROOMS").is_some() { ["다른 거래처", "테스트 거래처"].iter().enumerate().map(|(i, t)| Room { id: i as i64 + 1, title: t.to_string() }).collect() } else { vec![] } }
    pub fn send(_: isize, _: &Room, _: &[PathBuf]) -> Result<(), String> { Ok(()) }
    pub fn open() -> bool { false }
}
pub use imp::{open, rooms, send};
