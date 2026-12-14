//! 추가 기능: 필요할 때만 내려받는 꾸러미 (예: 고급 코덱 팩)
//! 목록은 GitHub 릴리스 "addons"의 addons.json에 있습니다.
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const LIST: &str = "https://github.com/min2786/encoder/releases/download/addons/addons.json";

#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct Addon { pub id: String, pub name: String, pub desc: String, pub version: String, pub url: String, pub size: u64, pub sha256: String }

fn agent() -> ureq::Agent { ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(15)).timeout_read(Duration::from_secs(60)).build() }

/// url을 바꿔 시험할 수 있게 (자동 점검 때만)
pub fn list(url: Option<&str>) -> Result<Vec<Addon>, String> {
    let t = agent().get(url.unwrap_or(LIST)).call().map_err(|e| e.to_string())?.into_string().map_err(|e| e.to_string())?;
    serde_json::from_str(&t).map_err(|_| "추가 기능 목록을 읽지 못했습니다".into())
}

/// 설치된 버전 (없으면 None)
pub fn installed(root: &Path, id: &str) -> Option<String> { fs::read_to_string(root.join(id).join("version.txt")).ok().map(|v| v.trim().into()) }

pub fn folder_size(d: &Path) -> u64 {
    fs::read_dir(d).map(|r| r.filter_map(|e| e.ok()).map(|e| { let p = e.path(); if p.is_dir() { folder_size(&p) } else { e.metadata().map_or(0, |m| m.len()) } }).sum()).unwrap_or(0)
}

/// 내려받아 확인한 뒤 풀어서 한 번에 바꿔 넣음
pub fn install(a: &Addon, root: &Path, progress: &dyn Fn(u64)) -> Result<PathBuf, String> {
    let e = |e: std::io::Error| e.to_string();
    fs::create_dir_all(root).map_err(e)?;
    let zip = root.join(format!("{}.download", a.id));
    let mut body = agent().get(&a.url).call().map_err(|e| e.to_string())?.into_reader();
    let mut out = fs::File::create(&zip).map_err(e)?;
    let (mut h, mut buf, mut got) = (Sha256::new(), vec![0u8; 1 << 16], 0u64);
    loop {
        let n = body.read(&mut buf).map_err(e)?;
        if n == 0 { break; }
        h.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(e)?;
        got += n as u64;
        progress(got);
    }
    drop(out);
    let hex: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if !hex.eq_ignore_ascii_case(&a.sha256) { let _ = fs::remove_file(&zip); return Err("내려받은 파일이 올바르지 않습니다".into()); }
    let tmp = root.join(format!("{}.new", a.id));
    let _ = fs::remove_dir_all(&tmp);
    let r = unzip(&zip, &tmp);
    let _ = fs::remove_file(&zip);
    r?;
    fs::write(tmp.join("version.txt"), &a.version).map_err(e)?;
    let dest = root.join(&a.id);
    remove(root, &a.id)?;
    fs::rename(&tmp, &dest).map_err(e)?;
    Ok(dest)
}

fn unzip(zip: &Path, to: &Path) -> Result<(), String> {
    let mut z = zip::ZipArchive::new(fs::File::open(zip).map_err(|e| e.to_string())?).map_err(|_| "압축을 풀지 못했습니다".to_string())?;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| e.to_string())?;
        let Some(name) = f.enclosed_name() else { continue };
        let p = to.join(name);
        if f.is_dir() { fs::create_dir_all(&p).map_err(|e| e.to_string())?; continue; }
        if let Some(d) = p.parent() { fs::create_dir_all(d).map_err(|e| e.to_string())?; }
        std::io::copy(&mut f, &mut fs::File::create(&p).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn remove(root: &Path, id: &str) -> Result<(), String> {
    let d = root.join(id);
    if !d.exists() { return Ok(()); }
    // 다른 이름으로 옮긴 뒤 지움: 쓰는 중인 파일이 있어도 설치는 막히지 않게
    let old = root.join(format!("{id}.old{}", std::process::id()));
    fs::rename(&d, &old).map_err(|_| "추가 기능을 쓰는 중이라 지우지 못했습니다. 인코딩이 끝난 뒤 다시 시도해 주세요.".to_string())?;
    let _ = fs::remove_dir_all(&old);
    Ok(())
}
/// 지난번에 못 지운 찌꺼기 정리
pub fn tidy(root: &Path) {
    for e in fs::read_dir(root).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.contains(".old") || n.ends_with(".new") || n.ends_with(".download") { let p = e.path(); let _ = if p.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) }; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn 추가_기능을_설치하고_지운다() {
        let root = std::env::temp_dir().join(format!("sid-addon-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        // 압축 파일을 만들어 file:// 대신 직접 풀기 시험
        let zp = root.join("p.zip");
        let mut w = zip::ZipWriter::new(fs::File::create(&zp).unwrap());
        w.start_file("bin/ffmpeg.exe", zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(b"hello").unwrap();
        w.finish().unwrap();
        unzip(&zp, &root.join("codecs")).unwrap();
        fs::write(root.join("codecs/version.txt"), "1").unwrap();
        assert_eq!(fs::read_to_string(root.join("codecs/bin/ffmpeg.exe")).unwrap(), "hello");
        assert_eq!(installed(&root, "codecs").as_deref(), Some("1"));
        assert!(folder_size(&root.join("codecs")) >= 6);
        remove(&root, "codecs").unwrap();
        assert!(installed(&root, "codecs").is_none());
        let a: Vec<Addon> = serde_json::from_str(r#"[{"id":"codecs","name":"고급 코덱 팩","desc":"x","version":"8.0","url":"u","size":1,"sha256":"ab"}]"#).unwrap();
        assert_eq!(a[0].id, "codecs");
        let _ = fs::remove_dir_all(&root);
    }
}
