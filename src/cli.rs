//! Příkazová řádka pro diagnostiku a testování bez GUI.
//!
//!   burnmedia.exe --diag                         vypíše mechaniky a vložená média
//!   burnmedia.exe --make-iso OUT.iso CESTA...    vytvoří ISO z daných souborů/složek
//!   burnmedia.exe --burn ZAŘÍZENÍ CESTA...       vypálí data (ZAŘÍZENÍ = písmeno, např. E:)

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;
use std::sync::Arc;

use crate::imapi;
use crate::jobs::{self, BurnOptions, FsChoice, IsoTarget, Job, JobEvent, JobOutcome, SourceItem, Verification};
use crate::util::human_bytes;

fn attach_console() {
    use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

/// Vrací `Some(exit_code)`, pokud byl spuštěn režim příkazové řádky.
pub fn run() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first()?.as_str();
    if !cmd.starts_with("--") || cmd == "--opengl" {
        return None;
    }
    attach_console();
    println!();
    let code = match cmd {
        "--diag" => diag(),
        "--make-iso" if args.len() >= 3 => make_iso(PathBuf::from(&args[1]), &args[2..]),
        "--burn" if args.len() >= 3 => burn(&args[1], &args[2..]),
        "--import" if args.len() >= 2 => import(&args[1..]),
        "--test-web" => test_web(),
        "--version" | "-v" => {
            println!("{}", crate::util::version_line());
            0
        }
        _ => {
            println!("{}", crate::util::version_line());
            println!("  --version                     vypíše verzi a datum sestavení");
            println!("  --diag                        vypíše mechaniky a média");
            println!("  --make-iso OUT.iso CESTA...   vytvoří ISO obraz");
            println!("  --burn E: CESTA...            vypálí soubory na disk v mechanice E:");
            println!("  --test-web                    ověří spojení s webem Biblio (hledání, detail, přihlášení, stažení)");
            println!("  --import SLOŽKA...            přidá do knihovny již stažené knihy (např. ze staré aplikace)");
            2
        }
    };
    Some(code)
}

fn diag() -> i32 {
    println!("{}
", crate::util::version_line());
    let _com = match imapi::ComApartment::mta() {
        Ok(c) => c,
        Err(e) => {
            println!("COM: {}", imapi::describe_error(&e));
            return 1;
        }
    };
    crate::log::write("=== Diagnostika (--diag) ===");
    let devs = match imapi::enumerate_devices() {
        Ok(d) => d,
        Err(e) => {
            println!("IMAPI2 není dostupné: {}", imapi::describe_error(&e));
            return 1;
        }
    };
    println!("Nalezeno mechanik: {}", devs.len());
    for d in &devs {
        println!("\n● {}", d.display_name());
        println!("  ID:        {}", d.id);
        println!("  Revize:    {}", d.revision);
        println!("  Zápis:     {}", if d.can_write { "ano" } else { "ne" });
        println!("  Profily:   {}", d.supported_profiles.join(", "));
        match imapi::detect_media(&d.id) {
            Ok(m) if m.present => {
                println!("  Médium:    {} {}", m.media_type, if m.is_blank { "(prázdné)" } else { "" });
                println!("  Stav:      {}", m.status.join(", "));
                println!("  Kapacita:  {} volno z {}", human_bytes(m.free_bytes), human_bytes(m.total_bytes));
                let speeds: Vec<String> = m.write_speeds.iter().map(|s| imapi::speed_label(*s, m.physical_type)).collect();
                println!("  Rychlosti: {}", speeds.join(", "));
                crate::log::write(&format!("{} | {:?}", d.display_name(), m));
            }
            Ok(m) => println!("  Médium:    {}", m.message.unwrap_or_else(|| "není vloženo".into())),
            Err(e) => println!("  Médium:    chyba – {}", imapi::describe_error(&e)),
        }
    }
    println!("\nProtokol: {}", crate::log::log_path().display());
    0
}

fn items(paths: &[String]) -> Result<(Vec<SourceItem>, u64), String> {
    let mut out = Vec::new();
    let mut total = 0;
    for p in paths {
        let path = std::fs::canonicalize(p).map_err(|e| format!("{p}: {e}"))?;
        let path = PathBuf::from(path.to_string_lossy().trim_start_matches(r"\\?\"));
        let meta = std::fs::metadata(&path).map_err(|e| format!("{p}: {e}"))?;
        total += if meta.is_dir() { dir_size(&path) } else { crate::util::size_on_disc(meta.len()) };
        out.push(SourceItem { is_dir: meta.is_dir(), path, contents_only: false });
    }
    Ok((out, total))
}

fn dir_size(p: &std::path::Path) -> u64 {
    let mut s = 0;
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            if let Ok(m) = e.metadata() {
                s += if m.is_dir() { dir_size(&e.path()) + 2048 } else { crate::util::size_on_disc(m.len()) };
            }
        }
    }
    s
}

fn run_job(job: Job) -> i32 {
    let (tx, rx) = channel();
    let ctx = egui::Context::default();
    jobs::spawn(job, tx, ctx, Arc::new(AtomicBool::new(false)));
    let mut last = String::new();
    for ev in rx {
        match ev {
            JobEvent::Progress(p) => {
                let line = format!("[{:>3.0} %] {} – {}", p.overall * 100.0, p.stage.label(), p.detail);
                if line != last {
                    println!("{line}");
                    last = line;
                }
            }
            JobEvent::Finished(o) => {
                return match o {
                    JobOutcome::Success(m) => {
                        println!("OK: {m}");
                        0
                    }
                    JobOutcome::Cancelled => {
                        println!("Zrušeno");
                        1
                    }
                    JobOutcome::Failed(m) => {
                        println!("CHYBA: {m}");
                        1
                    }
                };
            }
        }
    }
    1
}

fn make_iso(dest: PathBuf, paths: &[String]) -> i32 {
    let (items, total) = match items(paths) {
        Ok(x) => x,
        Err(e) => {
            println!("CHYBA: {e}");
            return 1;
        }
    };
    let label = dest.file_stem().map(|s| s.to_string_lossy().chars().take(16).collect()).unwrap_or_default();
    run_job(Job::SaveIso { items, label, fs: FsChoice::Auto, target: IsoTarget::Unlimited, dest, total_bytes: total })
}

fn burn(drive: &str, paths: &[String]) -> i32 {
    let (items, total) = match items(paths) {
        Ok(x) => x,
        Err(e) => {
            println!("CHYBA: {e}");
            return 1;
        }
    };
    let dev = {
        let Ok(_com) = imapi::ComApartment::mta() else { return 1 };
        let want = drive.trim_end_matches('\\').to_uppercase();
        match imapi::enumerate_devices() {
            Ok(d) => d.into_iter().find(|d| d.drive_letters.iter().any(|l| l.trim_end_matches('\\').to_uppercase() == want)),
            Err(e) => {
                println!("CHYBA: {}", imapi::describe_error(&e));
                return 1;
            }
        }
    };
    let Some(dev) = dev else {
        println!("Mechanika {drive} nebyla nalezena (zkuste --diag).");
        return 1;
    };
    let opts = BurnOptions {
        device_id: dev.id,
        verification: Verification::Quick,
        close_media: false,
        eject: false,
        write_speed: None,
    };
    run_job(Job::BurnData { opts, items, label: "BURNMEDIA".into(), fs: FsChoice::Auto, total_bytes: total })
}

fn import(paths: &[String]) -> i32 {
    let settings = crate::library::Settings::load();
    let mut lib = crate::library::Library::load(&settings.library_dir);
    let mut code = 0;
    for p in paths {
        match lib.import_folder(std::path::Path::new(p)) {
            Ok(id) => {
                let b = lib.get(id).unwrap();
                println!("OK: {} – {} ({} CD)", b.title, b.author, b.discs.len());
            }
            Err(e) => {
                println!("CHYBA {p}: {e}");
                code = 1;
            }
        }
    }
    println!("Knihovna: {}", settings.library_dir.display());
    code
}

/// Krok za krokem ověří všechno, co aplikace na webu Biblio používá.
fn test_web() -> i32 {
    println!("{}
", crate::util::version_line());
    crate::log::write(&format!("=== test-web, {} ===", crate::util::version_line()));
    let b = crate::biblio::Biblio::new();
    let mut fails = 0;
    let mut check = |name: &str, ok: bool, info: String| {
        println!("{} {name}: {info}", if ok { "[OK]  " } else { "[CHYBA]" });
        crate::log::write(&format!("test-web {name}: {} {info}", if ok { "OK" } else { "CHYBA" }));
        if !ok {
            fails += 1;
        }
    };

    let cat = b.search("", Some(1), 0, 5);
    match &cat {
        Ok(p) => check(
            "Kategorie Detektivky",
            !p.rows.is_empty(),
            format!("celkem {:?}, první: {}", p.total, p.rows.first().map(|r| format!("{} – {} (id {})", r.title, r.author, r.id)).unwrap_or("-".into())),
        ),
        Err(e) => check("Kategorie Detektivky", false, e.clone()),
    }
    match b.search("kepler", None, 0, 5) {
        Ok(p) => check("Hledání „kepler“", !p.rows.is_empty(), format!("celkem {:?}, nalezeno {}", p.total, p.rows.len())),
        Err(e) => check("Hledání „kepler“", false, e),
    }
    match b.feed() {
        Ok(rows) => check(
            "RSS Nové tituly",
            !rows.is_empty() && rows.iter().all(|r| !r.title.is_empty()),
            format!(
                "{} audioknih MP3, nejnovější: {}",
                rows.len(),
                rows.first().map(|r| format!("{} – {} ({})", r.title, r.author, r.since)).unwrap_or("-".into())
            ),
        ),
        Err(e) => check("RSS Nové tituly", false, e),
    }
    let Some(first) = cat.ok().and_then(|p| p.rows.first().cloned()) else {
        println!("
Bez výsledků hledání nelze pokračovat.");
        return 1;
    };
    match b.detail(first.id) {
        Ok(d) => check(
            "Detail knihy",
            !d.title.is_empty() && d.carriers > 0,
            format!("{} – {}, {} CD, odkazů {} {}", d.title, d.author, d.carriers, d.download_links.len(), if d.links_guessed { "(odvozené)" } else { "(z webu)" }),
        ),
        Err(e) => check("Detail knihy", false, e),
    }

    let settings = crate::library::Settings::load();
    if !settings.has_credentials() {
        println!("
Přihlášení přeskočeno – v Nastavení nejsou uložené přihlašovací údaje.");
        return i32::from(fails > 0);
    }
    match b.login(&settings.username, &settings.password()) {
        Ok(()) => check("Přihlášení", true, "přihlášeno".into()),
        Err(e) => check("Přihlášení", false, e),
    }
    match b.detail(first.id) {
        Ok(d) => {
            check(
                "Detail po přihlášení",
                !d.download_links.is_empty(),
                format!("odkazů {} {}: {}", d.download_links.len(), if d.links_guessed { "(odvozené – web je neukázal!)" } else { "(z webu)" }, d.download_links.join(", ")),
            );
            if let Some(l) = d.download_links.first() {
                let r = b.probe_download(l);
                check("Stažení (1. bajt)", r.contains("HTTP 200") || r.contains("HTTP 206"), r);
            }
        }
        Err(e) => check("Detail po přihlášení", false, e),
    }
    println!("
Protokol: {}", crate::log::log_path().display());
    i32::from(fails > 0)
}
