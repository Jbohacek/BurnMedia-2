/// Datum a čas sestavení v místním čase počítače (stejný čas jako v protokolu aplikace).
#[cfg(windows)]
fn build_stamp() -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let t = unsafe { GetLocalTime() };
    format!("{}. {}. {} {:02}:{:02}", t.wDay, t.wMonth, t.wYear, t.wHour, t.wMinute)
}

/// Záloha pro ostatní systémy: UTC bez externích knihoven.
#[cfg(not(windows))]
fn build_stamp() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Převod dnů od 1970-01-01 na datum (algoritmus H. Hinnanta).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{d}. {m}. {y} {:02}:{:02} UTC", rem / 3600, (rem % 3600) / 60)
}

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=assets/burnmedia.manifest");
    println!("cargo:rerun-if-changed=CHANGELOG.md");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rustc-env=BUILD_DATE={}", build_stamp());

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/app.ico")
            .set_manifest_file("assets/burnmedia.manifest")
            .set("FileDescription", "BurnMedia – audioknihy z Biblio na CD")
            .set("ProductName", "BurnMedia")
            .set("ProductVersion", &version)
            .set("FileVersion", &version)
            .set("Comments", &format!("Sestaveno {}", build_stamp()))
            .set("LegalCopyright", "BurnMedia");
        if let Err(e) = res.compile() {
            println!("cargo:warning=Nepodařilo se vložit ikonu/manifest: {e}");
        }
    }
}
