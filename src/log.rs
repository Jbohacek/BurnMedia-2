//! Jednoduchý log: zapisuje do %LOCALAPPDATA%\BurnMedia\burnmedia.log
//! a drží posledních N řádků v paměti pro zobrazení v aplikaci.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());
const MAX_LINES: usize = 2000;

pub fn log_path() -> PathBuf {
    if let Some(d) = std::env::var_os("BURNMEDIA_DATA") {
        return PathBuf::from(d).join("burnmedia.log");
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("BurnMedia").join("burnmedia.log")
}

fn timestamp() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    )
}

/// Vlákna pojmenovaná „tag:XYZ“ dostanou v protokolu prefix [XYZ].
pub const TAG_PREFIX: &str = "tag:";

pub fn write(msg: &str) {
    let tag = std::thread::current().name().and_then(|n| n.strip_prefix(TAG_PREFIX)).map(|t| format!("[{t}] ")).unwrap_or_default();
    let line = format!("{} {tag}{}", timestamp(), msg);
    {
        let mut l = LINES.lock().unwrap_or_else(|e| e.into_inner());
        l.push(line.clone());
        if l.len() > MAX_LINES {
            let drop = l.len() - MAX_LINES;
            l.drain(..drop);
        }
    }
    let path = log_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{line}");
    }
}

pub fn snapshot() -> Vec<String> {
    LINES.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn all_text() -> String {
    snapshot().join("\r\n")
}
