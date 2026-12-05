pub fn human_bytes(b: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = b as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{b} B")
    } else if v >= 100.0 {
        format!("{v:.0} {}", UNITS[u])
    } else {
        format!("{v:.1} {}", UNITS[u]).replace('.', ",")
    }
}

pub fn now_string() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{}. {}. {} {:02}:{:02}", t.wDay, t.wMonth, t.wYear, t.wHour, t.wMinute)
}

pub fn human_duration(secs: i64) -> String {
    let s = secs.max(0);
    let (h, m, s) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Velikost, kterou soubor zabere na disku (zaokrouhleno na celé sektory 2048 B).
pub fn size_on_disc(len: u64) -> u64 {
    len.div_ceil(2048) * 2048
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bytes() {
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(1536), "1,5 KB");
        assert_eq!(human_bytes(700 * 1024 * 1024), "700 MB");
    }
    #[test]
    fn disc() {
        assert_eq!(size_on_disc(0), 0);
        assert_eq!(size_on_disc(1), 2048);
        assert_eq!(size_on_disc(2048), 2048);
        assert_eq!(size_on_disc(2049), 4096);
    }
    #[test]
    fn dur() {
        assert_eq!(human_duration(65), "1:05");
        assert_eq!(human_duration(3725), "1:02:05");
    }
}

/// Verze aplikace a datum sestavení (nastavuje build.rs).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const BUILD_DATE: &str = env!("BUILD_DATE");
pub const CHANGELOG: &str = include_str!("../CHANGELOG.md");

pub fn version_line() -> String {
    format!("BurnMedia {VERSION} (sestaveno {BUILD_DATE})")
}
