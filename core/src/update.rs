//! GitHub 릴리스에서 새 버전을 확인하고 내려받습니다. 설치는 사용자가 누를 때만 합니다.
use base64::Engine as _;
use sha2::{Digest, Sha512};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const BASE: &str = "https://github.com/min2786/encoder/releases";
const FILE: &str = "SID-Encoder-Setup.exe";

#[derive(Clone, Debug, PartialEq)]
pub struct Release { pub version: String, pub sha512: String, pub size: u64, pub notes: Vec<String> }

/// latest.yml (우리 배포 과정이 만드는 단순한 형식)
pub fn parse(y: &str) -> Option<Release> {
    let val = |k: &str| y.lines().find_map(|l| l.trim().trim_start_matches("- ").strip_prefix(k).map(|v| v.trim().trim_matches(['\'', '"']).to_string()));
    let notes = y.split_once("releaseNotes:").map(|(_, n)| n.lines().skip(1).take_while(|l| l.starts_with("  ")).map(|l| l.trim().trim_start_matches("- ").to_string()).filter(|l| !l.is_empty()).take(5).collect()).unwrap_or_default();
    let r = Release { version: val("version:")?, sha512: val("sha512:")?, size: val("size:")?.parse().ok()?, notes };
    (nums(&r.version).len() == 3).then_some(r)
}
fn nums(v: &str) -> Vec<u64> { v.split('.').filter_map(|x| x.parse().ok()).collect() }
pub fn newer(a: &str, b: &str) -> bool { nums(a) > nums(b) }

fn agent() -> ureq::Agent { ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(15)).timeout_read(Duration::from_secs(60)).build() }

pub fn check() -> Result<Release, String> {
    let t = agent().get(&format!("{BASE}/latest/download/latest.yml")).call().map_err(|e| e.to_string())?.into_string().map_err(|e| e.to_string())?;
    parse(&t).ok_or_else(|| "업데이트 정보를 읽지 못했습니다".into())
}

pub fn download(r: &Release, dir: &Path, progress: &dyn Fn(u64)) -> Result<PathBuf, String> {
    let e = |e: std::io::Error| e.to_string();
    std::fs::create_dir_all(dir).map_err(e)?;
    let path = dir.join(FILE);
    let mut body = agent().get(&format!("{BASE}/download/v{}/{FILE}", r.version)).call().map_err(|e| e.to_string())?.into_reader();
    let mut out = std::fs::File::create(&path).map_err(e)?;
    let (mut h, mut buf, mut got) = (Sha512::new(), vec![0u8; 1 << 16], 0u64);
    loop {
        let n = body.read(&mut buf).map_err(e)?;
        if n == 0 { break; }
        h.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(e)?;
        got += n as u64;
        progress(got);
    }
    drop(out);
    if base64::engine::general_purpose::STANDARD.encode(h.finalize()) != r.sha512 {
        let _ = std::fs::remove_file(&path);
        return Err("내려받은 파일이 올바르지 않습니다".into());
    }
    Ok(path)
}

/// 진행 막대만 보이는 설치 후 자동으로 다시 실행
pub fn launch(path: &Path) -> Result<(), String> {
    std::process::Command::new(path).args(["/P", "/R", "/UPDATE"]).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn 배포_정보를_읽는다() {
        let r = parse("version: 1.0.12\nfiles:\n  - url: SID-Encoder-Setup.exe\n    sha512: ab+/==\n    size: 123\npath: SID-Encoder-Setup.exe\nsha512: ab+/==\nreleaseDate: '2026'\nreleaseNotes: |\n  - 첫째\n  - 둘째\n").unwrap();
        assert_eq!(r, Release { version: "1.0.12".into(), sha512: "ab+/==".into(), size: 123, notes: vec!["첫째".into(), "둘째".into()] });
        assert!(newer("1.0.12", "1.0.9") && !newer("1.0.9", "1.0.9") && parse("x").is_none());
    }
}
