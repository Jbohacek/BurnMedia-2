//! Příkazová řádka pro diagnostiku a testování bez GUI.
//!
//!   burnmedia.exe --diag                         vypíše mechaniky a vložená média
//!   burnmedia.exe --make-iso OUT.iso CESTA...    vytvoří ISO z daných souborů/složek
//!   burnmedia.exe --burn ZAŘÍZENÍ CESTA...       vypálí data (ZAŘÍZENÍ = písmeno, např. E:)
//!   burnmedia.exe --dump-biblio SLOŽKA [ID|JMÉNO...] uloží detaily knih a popíše práci se značkami
//!   burnmedia.exe --dump-camelot SLOŽKA [JMÉNO...] uloží anonymizované vzorky stránek Camelotu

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
        "--test-tag" if args.len() >= 2 => test_tag(&args[1..]),
        "--dump-camelot" if args.len() >= 2 => dump_camelot(PathBuf::from(&args[1]), &args[2..]),
        "--dump-biblio" if args.len() >= 2 => dump_biblio(PathBuf::from(&args[1]), &args[2..]),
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
            println!("  --test-tag ID_KNIHY           zkouška zápisu: přidá knize značku, ověří ji a hned odebere");
            println!("  --import SLOŽKA...            přidá do knihovny již stažené knihy (např. ze staré aplikace)");
            println!("  --dump-biblio SLOŽKA [ID|JMÉNO...]  uloží anonymizované detaily knih a vypíše, jak web zobrazuje a ukládá značky");
            println!("  --dump-camelot SLOŽKA [JMÉNO...]  uloží anonymizované vzorky stránek Camelotu (JMÉNO = jméno, které web ukazuje po přihlášení)");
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
    // Značky (jen čtení): ovládání značek musí být na stránce a musí se dát přečíst.
    match b.detail_html(first.id) {
        Ok(html) => match (html.contains("biblio.TagControl("), crate::biblio::parse_tag_control(&html)) {
            (true, Some((assigned, user))) => check(
                "Značky (čtení)",
                true,
                format!("uživatel má definovaných značek {}, této knize přiřazeno {}", user.len(), assigned.len()),
            ),
            (true, None) => check(
                "Značky (čtení)",
                false,
                "stránka ovládání značek obsahuje, ale nešlo ho přečíst – web nejspíš změnil tvar volání biblio.TagControl".into(),
            ),
            (false, _) => check("Značky (čtení)", false, "stránka po přihlášení neobsahuje ovládání značek (biblio.TagControl)".into()),
        },
        Err(e) => check("Značky (čtení)", false, e),
    }
    println!("
Protokol: {}", crate::log::log_path().display());
    i32::from(fails > 0)
}

// ---------------------------------------------------------------------------
// Camelot: vzorky stránek pro psaní parserů (--dump-camelot)
//
// Spouští ho člověk na přihlášeném počítači. Stahuje jen seznam titulů, jeden
// titul, jeho aktuální vydání a záložky Články, Rubriky a Jiná vydání. Nikdy
// nestahuje EPUB ani texty článků a nic neukládá mimo zadanou složku (ani do
// protokolu aplikace nepíše adresy ani obsah stránek).

const ANON_NAME: &str = "ANONYM";
const ANON_EMAIL: &str = "anonym@example.invalid";
const ANON_PARAM: &str = "REDACTED";

/// Parametry podepsaných adres, jejichž hodnoty se ze vzorků mažou.
const SIGNED_PARAMS: [&str; 4] = ["sig", "se", "sv", "uid"];
/// Co smí stát před názvem parametru, aby šlo opravdu o parametr adresy (ne o `close=`, `guid=`…).
const PARAM_PREFIXES: [&str; 6] = ["?", "&", "&amp;", "\\u0026", "%26", "%3f"];
/// Podoby zavináče v HTML a v adresách.
const AT_FORMS: [&str; 4] = ["@", "&#64;", "&#x40;", "%40"];

/// Záložky vydání a soubory, do kterých se uloží, pokud mají vlastní adresu.
const CAMELOT_TABS: [(&str, &str); 3] =
    [("Články", "04-clanky.html"), ("Rubriky", "05-rubriky.html"), ("Jiná vydání", "06-jina-vydani.html")];

/// Odstraní ze stránky jména a údaje přihlášeného uživatele, e-maily a hodnoty
/// podepsaných parametrů adres (`sig`, `se`, `sv`, `uid`).
/// `secrets` jsou přihlašovací jméno, zobrazované jméno a hodnoty cookies.
pub fn anonymize(html: &str, secrets: &[String]) -> String {
    let mut secrets: Vec<&str> = secrets.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    // Delší dřív, aby se celé jméno nahradilo vcelku a ne po částech.
    secrets.sort_by_key(|s| std::cmp::Reverse(s.chars().count()));
    let mut out = html.to_string();
    for s in secrets {
        out = replace_ci(&out, s, ANON_NAME);
    }
    redact_params(&redact_emails(&out))
}

/// Nahradí všechny výskyty `needle` bez ohledu na velikost písmen (i s diakritikou).
fn replace_ci(hay: &str, needle: &str, with: &str) -> String {
    let needle: Vec<char> = needle.chars().collect();
    if needle.is_empty() {
        return hay.to_string();
    }
    let matches_at = |rest: &str| -> Option<usize> {
        let mut chars = rest.char_indices();
        for n in &needle {
            let (_, c) = chars.next()?;
            if !c.to_lowercase().eq(n.to_lowercase()) {
                return None;
            }
        }
        Some(chars.next().map_or(rest.len(), |(i, _)| i))
    };
    let mut out = String::with_capacity(hay.len());
    let mut rest = hay;
    while let Some(c) = rest.chars().next() {
        if let Some(len) = matches_at(rest) {
            out.push_str(with);
            rest = &rest[len..];
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

fn starts_with_ci(b: &[u8], at: usize, what: &str) -> bool {
    b.len() >= at + what.len() && b[at..at + what.len()].eq_ignore_ascii_case(what.as_bytes())
}

fn redact_emails(s: &str) -> String {
    let is_local = |c: u8| c.is_ascii_alphanumeric() || b"._%+-".contains(&c);
    let is_domain = |c: u8| c.is_ascii_alphanumeric() || c == b'.' || c == b'-';
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let (mut last, mut i) = (0, 0);
    while i < b.len() {
        let Some(at) = AT_FORMS.iter().find(|f| starts_with_ci(b, i, f)) else {
            i += 1;
            continue;
        };
        let mut start = i;
        while start > last && is_local(b[start - 1]) {
            start -= 1;
        }
        let mut end = i + at.len();
        while end < b.len() && is_domain(b[end]) {
            end += 1;
        }
        while end > i + at.len() && matches!(b[end - 1], b'.' | b'-') {
            end -= 1;
        }
        let domain = &s[i + at.len()..end];
        if start < i && domain.contains('.') && !domain.starts_with('.') {
            out.push_str(&s[last..start]);
            out.push_str(ANON_EMAIL);
            last = end;
            i = end;
        } else {
            i += at.len();
        }
    }
    out.push_str(&s[last..]);
    out
}

fn redact_params(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let (mut last, mut i) = (0, 0);
    while i < b.len() {
        let hit = SIGNED_PARAMS.iter().find(|p| {
            starts_with_ci(b, i, p)
                && b.get(i + p.len()) == Some(&b'=')
                && PARAM_PREFIXES.iter().any(|f| i >= f.len() && b[i - f.len()..i].eq_ignore_ascii_case(f.as_bytes()))
        });
        let Some(p) = hit else {
            i += 1;
            continue;
        };
        let start = i + p.len() + 1;
        let mut end = start;
        while end < b.len() && !b"&\"'<> \t\r\n#\\".contains(&b[end]) {
            end += 1;
        }
        if end > start {
            out.push_str(&s[last..start]);
            out.push_str(ANON_PARAM);
            last = end;
        }
        i = end.max(i + 1);
    }
    out.push_str(&s[last..]);
    out
}

/// Co se ze vzorků maže: přihlašovací jméno (i jeho část před @) a jména zadaná na příkazové řádce.
fn secrets_for(login: &str, names: &[String]) -> Vec<String> {
    let mut v = vec![login.trim().to_string()];
    if let Some((local, _)) = login.trim().split_once('@')
        && local.chars().count() >= 3 {
            v.push(local.to_string());
        }
    for n in names {
        v.push(n.trim().to_string());
        v.extend(n.split_whitespace().filter(|p| p.chars().count() >= 3).map(String::from));
    }
    v.retain(|s| s.chars().count() >= 2);
    v.sort();
    v.dedup();
    v
}

/// Odkazy stránky jako (text, absolutní adresa, původní href).
fn page_links(page_url: &str, html: &str) -> Vec<(String, Option<reqwest::Url>, String)> {
    let base = reqwest::Url::parse(page_url).ok();
    let doc = scraper::Html::parse_document(html);
    let a = scraper::Selector::parse("a").unwrap();
    doc.select(&a)
        .map(|e| {
            let text = e.text().collect::<Vec<_>>().join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
            let href = e.value().attr("href").unwrap_or("").trim().to_string();
            let url = base.as_ref().filter(|_| !href.is_empty()).and_then(|b| b.join(&href).ok());
            (text, url, href)
        })
        .collect()
}

/// Je to cesta `/camelot/<číslo>` (titul)?
fn is_title_path(url: &reqwest::Url) -> bool {
    let path = url.path().trim_end_matches('/');
    path.strip_prefix("/camelot/").is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
}

/// První odkaz na titul ze seznamu /camelot.
fn find_title_link(page_url: &str, html: &str) -> Option<String> {
    page_links(page_url, html).into_iter().filter_map(|(_, u, _)| u).find(is_title_path).map(String::from)
}

fn is_epub(text: &str, url: &str) -> bool {
    text.to_lowercase().contains("epub") || url.to_lowercase().contains("epub")
}

fn is_tab_label(text: &str) -> bool {
    let t = text.to_lowercase();
    CAMELOT_TABS.iter().any(|(l, _)| t.starts_with(&l.to_lowercase()))
}

/// Stejná stránka bez ohledu na kotvu (#…) a koncové lomítko.
fn same_page(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        reqwest::Url::parse(s).ok().map(|mut u| {
            u.set_fragment(None);
            u.to_string().trim_end_matches('/').to_string()
        })
    };
    matches!((norm(a), norm(b)), (Some(x), Some(y)) if x == y)
}

/// Cesta pod adresou `url` (s lomítkem na konci), např. `/camelot/17/`.
fn sub_path(url: &str) -> Option<String> {
    Some(reqwest::Url::parse(url).ok()?.path().trim_end_matches('/').to_string() + "/")
}

/// Odkazy pod cestou titulu, které nejsou EPUB ani záložka, jako (text, adresa).
/// Mohou to být vydání, ale i články – proto se nestahují bez dalšího sítka.
fn title_subpage_links(title_url: &str, html: &str) -> Vec<(String, String)> {
    let Some(prefix) = sub_path(title_url) else { return Vec::new() };
    page_links(title_url, html)
        .into_iter()
        .filter_map(|(text, u, _)| u.map(|u| (text, u)))
        .filter(|(text, u)| u.path().starts_with(&prefix) && !is_epub(text, u.as_str()) && !is_tab_label(text))
        .map(|(text, u)| (text, u.to_string()))
        .collect()
}

/// Obsahuje text datum („26. 11. 2026“, „24.09.2026“ nebo „2026-11-26“)?
fn has_date(text: &str) -> bool {
    let s: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    let run = |i: usize| s.iter().skip(i).take_while(|c| c.is_ascii_digit()).count();
    (0..s.len()).any(|i| {
        let a = run(i);
        let dmy = (1..=2).contains(&a) && s.get(i + a) == Some(&'.') && {
            let j = i + a + 1;
            let b = run(j);
            (1..=2).contains(&b) && s.get(j + b) == Some(&'.') && run(j + b + 1) == 4
        };
        let iso = a == 4 && s.get(i + 4) == Some(&'-') && run(i + 5) == 2 && s.get(i + 7) == Some(&'-') && run(i + 8) == 2;
        dmy || iso
    })
}

/// Odkaz na vydání ze stránky titulu: odkaz pod cestou titulu, jehož text je datum nebo obsahuje „vydání“.
fn find_issue_link(title_url: &str, html: &str) -> Option<String> {
    title_subpage_links(title_url, html)
        .into_iter()
        .find(|(text, _)| has_date(text) || text.to_lowercase().contains("vydání"))
        .map(|(_, u)| u)
}

/// HTML prvku s daným `id` (obsah záložky na téže stránce, např. `binding-issues`).
fn element_html(html: &str, id: &str) -> Option<String> {
    let doc = scraper::Html::parse_document(html);
    let with_id = scraper::Selector::parse("[id]").unwrap();
    doc.select(&with_id).find(|e| e.value().id() == Some(id)).map(|e| e.html())
}

/// Odkazy `/camelot/<číslo>` s jiným číslem, než má stránka `own_url` (odkazy se řeší vůči `base_url`).
fn other_issue_links(base_url: &str, html: &str, own_url: &str) -> Vec<String> {
    let own = reqwest::Url::parse(own_url).ok().map(|u| u.path().trim_end_matches('/').to_string());
    let mut v: Vec<String> = page_links(base_url, html)
        .into_iter()
        .filter_map(|(_, u, _)| u)
        .filter(|u| is_title_path(u) && Some(u.path().trim_end_matches('/').to_string()) != own)
        .map(String::from)
        .collect();
    v.dedup();
    v
}

/// Odpověď na otázku 1: vede `/camelot/<číslo>` na stálý titul, nebo na nejnovější vydání?
/// `other_issues` jsou odkazy ze záložky Jiná vydání na jiná čísla `/camelot/<číslo>`.
fn title_verdict(requested: &str, final_url: &str, status: u16, issue_url: Option<&str>, other_issues: &[String]) -> String {
    if !(200..300).contains(&status) {
        return format!("NELZE URČIT – titul vrátil HTTP {status} ({final_url}). Platí přihlášení i pro Camelot?");
    }
    if !same_page(requested, final_url) {
        let under_title = sub_path(requested).zip(reqwest::Url::parse(final_url).ok()).is_some_and(|(p, u)| u.path().starts_with(&p));
        return if under_title {
            format!("/camelot/<číslo> PŘESMĚRUJE pod adresu titulu → vede na nejnovější vydání ({final_url}).")
        } else {
            format!("NELZE URČIT – přesměrováno mimo titul na {final_url} (přihlašovací nebo chybová stránka?).")
        };
    }
    if let Some(first) = other_issues.first() {
        return format!(
            "/camelot/<číslo> je adresa JEDNOHO VYDÁNÍ, ne titulu: Jiná vydání vedou na jiná čísla \
             ({first} a dalších {}). Seznam /camelot tedy odkazuje na nejnovější vydání titulů.",
            other_issues.len() - 1
        );
    }
    match issue_url {
        Some(u) => format!("/camelot/<číslo> je STÁLÁ stránka titulu; aktuální vydání má vlastní adresu {u}."),
        None => "/camelot/<číslo> se nepřesměrovává a nemá odkaz na vydání → stálá adresa titulu, \
                 která ukazuje rovnou nejnovější vydání (ověřte v 02-titul.html)."
            .to_string(),
    }
}

#[derive(Debug, PartialEq)]
enum Tab {
    /// Na stránce není odkaz s tímto textem (možná přepínač bez odkazu).
    Missing,
    /// Odkaz vede na tutéž stránku (kotva, javascript:, stejná adresa).
    SamePage(String),
    /// Samostatná adresa.
    Separate(String),
}

fn find_tab(page_url: &str, html: &str, label: &str) -> Tab {
    let label = label.to_lowercase();
    let found = page_links(page_url, html).into_iter().find(|(t, _, _)| t.to_lowercase().starts_with(&label));
    let Some((_, url, href)) = found else { return Tab::Missing };
    let lower = href.to_lowercase();
    match url {
        Some(u) if !lower.starts_with('#') && !lower.starts_with("javascript:") && !same_page(u.as_str(), page_url) => {
            Tab::Separate(u.to_string())
        }
        _ => Tab::SamePage(href),
    }
}

/// Odkazy na EPUB jako (text, adresa) – jen k vypsání, nikdy se nestahují.
fn epub_links(page_url: &str, html: &str) -> Vec<(String, String)> {
    page_links(page_url, html)
        .into_iter()
        .filter(|(t, u, h)| is_epub(t, u.as_ref().map_or(h.as_str(), |u| u.as_str())))
        .map(|(t, u, h)| (t, u.map_or(h, String::from)))
        .collect()
}

struct DumpPage {
    url: String,
    status: u16,
    html: String,
}

struct Dumper {
    biblio: crate::biblio::Biblio,
    dir: PathBuf,
    secrets: Vec<String>,
    report: Vec<String>,
}

impl Dumper {
    fn anon(&self, s: &str) -> String {
        let mut secrets = self.secrets.clone();
        secrets.extend(self.biblio.cookie_values().into_iter().filter(|v| v.chars().count() >= 4));
        anonymize(s, &secrets)
    }

    /// Řádek souhrnu – vypíše se a uloží do souhrn.txt (anonymizovaný).
    fn say(&mut self, line: &str) {
        let line = self.anon(line);
        println!("{line}");
        self.report.push(line);
    }

    fn fetch(&mut self, url: &str) -> Option<DumpPage> {
        let host = |s: &str| reqwest::Url::parse(s).ok().and_then(|u| u.host_str().map(String::from));
        if host(url).is_none() || host(url) != host(crate::biblio::BASE) || is_epub("", url) {
            self.say(&format!("[PŘESKOČENO] {url} – mimo Biblio nebo EPUB, nestahuji"));
            return None;
        }
        match self.biblio.fetch_page(url) {
            Ok((url, status, html)) => Some(DumpPage { url, status, html }),
            Err(e) => {
                self.say(&format!("[CHYBA] {url}: {e}"));
                None
            }
        }
    }

    fn save(&mut self, file: &str, page: &DumpPage) {
        let html = self.anon(&page.html);
        match std::fs::write(self.dir.join(file), html.as_bytes()) {
            Ok(()) => self.say(&format!("Uloženo {file}: HTTP {}, {} kB, {}", page.status, html.len() / 1024, page.url)),
            Err(e) => self.say(&format!("[CHYBA] {file}: {e}")),
        }
        if !(200..300).contains(&page.status) {
            self.say(&format!("  Pozor: stránka vrátila HTTP {} – vzorek nejspíš není to, co hledáme.", page.status));
        }
    }

    fn finish(&self, code: i32) -> i32 {
        if let Err(e) = std::fs::write(self.dir.join("souhrn.txt"), self.report.join("\n") + "\n") {
            println!("CHYBA: souhrn.txt: {e}");
        }
        println!("\nVzorky jsou ve složce {}.", self.dir.display());
        println!("Před commitem je zkontrolujte podle tests/fixtures/camelot/README.md (jméno, sig=, @).");
        crate::log::write(&format!("dump-camelot: konec, kód {code}"));
        code
    }
}

/// Popis formulářů a prvků kolem značek na stránce (pro --dump-biblio).
/// Vrací řádky souhrnu; nic z toho není tajné, ale prochází se anonymizací.
fn tag_report(html: &str) -> Vec<String> {
    let doc = scraper::Html::parse_document(html);
    let mut out = Vec::new();
    let one_line = |s: String| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let tags = scraper::Selector::parse(".tags").unwrap();
    for e in doc.select(&tags) {
        out.push(format!("  .tags: {}", one_line(e.html())));
    }
    let forms = scraper::Selector::parse("form").unwrap();
    let inputs = scraper::Selector::parse("input, select, textarea, button").unwrap();
    for f in doc.select(&forms) {
        let form_html = f.html().to_lowercase();
        if !(form_html.contains("tag") || form_html.contains("znač") || form_html.contains("znac")) {
            continue;
        }
        let v = f.value();
        out.push(format!("  FORMULÁŘ method={} action={}", v.attr("method").unwrap_or("get"), v.attr("action").unwrap_or("")));
        for i in f.select(&inputs) {
            let a = i.value();
            let type_ = a.attr("type").unwrap_or("");
            // Hodnoty skrytých polí (tokeny) se neukazují, jen jejich názvy.
            let val = if type_ == "hidden" { "…" } else { a.attr("value").unwrap_or("") };
            out.push(format!("    <{} name={} type={} value={}>", a.name(), a.attr("name").unwrap_or(""), type_, val));
        }
    }
    let any = scraper::Selector::parse("a[href], [class], [id]").unwrap();
    for e in doc.select(&any).take(5000) {
        let v = e.value();
        let key = format!("{} {} {}", v.attr("class").unwrap_or(""), v.attr("id").unwrap_or(""), v.attr("href").unwrap_or("")).to_lowercase();
        if key.contains("tag") && v.name() != "form" && !v.classes().any(|c| c == "tags") {
            out.push(format!("  prvek <{} class={:?} id={:?} href={:?}>: {}", v.name(), v.attr("class"), v.attr("id"), v.attr("href"), one_line(e.text().collect::<String>())));
        }
    }
    out
}

fn dump_biblio(dir: PathBuf, rest: &[String]) -> i32 {
    println!("{}
", crate::util::version_line());
    crate::log::write("=== dump-biblio ===");
    let settings = crate::library::Settings::load();
    if !settings.has_credentials() {
        println!("CHYBA: v Nastavení nejsou uložené přihlašovací údaje.");
        return 1;
    }
    if let Err(e) = std::fs::create_dir_all(&dir) {
        println!("CHYBA: složku {} nelze vytvořit: {e}", dir.display());
        return 1;
    }
    let biblio = crate::biblio::Biblio::new();
    if let Err(e) = biblio.login(&settings.username, &settings.password()) {
        println!("CHYBA: {e}");
        return 1;
    }
    let (ids, names): (Vec<&String>, Vec<&String>) = rest.iter().partition(|a| a.parse::<u32>().is_ok());
    let names: Vec<String> = names.into_iter().cloned().collect();
    let mut ids: Vec<u32> = ids.iter().filter_map(|a| a.parse().ok()).collect();
    let secrets = secrets_for(&settings.username, &names);
    let mut d = Dumper { biblio, dir, secrets, report: Vec::new() };
    if names.is_empty() {
        d.say("Pozor: nezadali jste JMÉNO, které web ukazuje po přihlášení. Maže se jen přihlašovací e-mail.");
    }
    if ids.is_empty() {
        match d.biblio.feed() {
            Ok(rows) => ids = rows.iter().take(2).map(|r| r.id).collect(),
            Err(e) => {
                d.say(&format!("CHYBA: nelze vybrat knihu z RSS ({e}); zadejte ID knihy jako argument."));
                return d.finish(1);
            }
        }
    }
    d.say("Tip: pro zajímavý vzorek zadejte ID knihy, která už nějakou značku (např. Přečteno) má.");
    for id in ids {
        let url = format!("{}/biblio/catalog/{id}", crate::biblio::BASE);
        let Some(page) = d.fetch(&url) else { continue };
        d.save(&format!("kniha-{id}.html"), &page);
        d.say(&format!("=== Značky na knize {id} ==="));
        let lines = tag_report(&page.html);
        if lines.is_empty() {
            d.say("  nic, co by připomínalo značky (třída .tags, formulář nebo prvek s „tag“ ve jménu)");
        }
        for l in lines {
            d.say(&l);
        }
    }
    d.finish(0)
}

fn dump_camelot(dir: PathBuf, names: &[String]) -> i32 {
    println!("{}\n", crate::util::version_line());
    crate::log::write("=== dump-camelot ===");
    let settings = crate::library::Settings::load();
    if !settings.has_credentials() {
        println!("CHYBA: v Nastavení nejsou uložené přihlašovací údaje. Camelot bez přihlášení nejde.");
        return 1;
    }
    if let Err(e) = std::fs::create_dir_all(&dir) {
        println!("CHYBA: složku {} nelze vytvořit: {e}", dir.display());
        return 1;
    }
    let biblio = crate::biblio::Biblio::new();
    if let Err(e) = biblio.login(&settings.username, &settings.password()) {
        println!("CHYBA: {e}");
        return 1;
    }
    let secrets = secrets_for(&settings.username, names);
    let mut d = Dumper { biblio, dir, secrets, report: Vec::new() };
    if names.is_empty() {
        d.say("Pozor: nezadali jste JMÉNO, které web ukazuje po přihlášení. Maže se jen přihlašovací e-mail.");
    }

    let list_url = format!("{}/camelot", crate::biblio::BASE);
    let Some(list) = d.fetch(&list_url) else { return d.finish(1) };
    d.save("01-camelot.html", &list);
    let Some(title_url) = find_title_link(&list.url, &list.html) else {
        d.say("CHYBA: na stránce /camelot není odkaz /camelot/<číslo>. Zkontrolujte 01-camelot.html.");
        return d.finish(1);
    };

    let Some(title) = d.fetch(&title_url) else { return d.finish(1) };
    d.save("02-titul.html", &title);
    let title_ok = (200..300).contains(&title.status) && same_page(&title_url, &title.url);
    let issue_url = if title_ok { find_issue_link(&title.url, &title.html) } else { None };
    let issue = issue_url.as_deref().and_then(|u| d.fetch(u));
    if let Some(i) = &issue {
        d.save("03-vydani.html", i);
    }
    let issue_page = issue.as_ref().unwrap_or(&title);

    let mut tabs = Vec::new();
    let mut tab_pages = Vec::new();
    for (label, file) in CAMELOT_TABS {
        let tab = find_tab(&issue_page.url, &issue_page.html, label);
        if let Tab::Separate(u) = &tab
            && let Some(p) = d.fetch(u) {
                d.save(file, &p);
                tab_pages.push((file, p));
            }
        tabs.push((label, tab));
    }

    d.say("");
    d.say("=== Souhrn ===");
    d.say(&format!("Titul: požadováno {title_url}"));
    d.say(&format!("       skončilo na {} (HTTP {})", title.url, title.status));
    let other_issues = match tabs.iter().find(|(l, _)| *l == "Jiná vydání").map(|(_, t)| t) {
        Some(Tab::SamePage(h)) => h
            .strip_prefix('#')
            .and_then(|id| element_html(&issue_page.html, id))
            .map(|part| other_issue_links(&issue_page.url, &part, &issue_page.url))
            .unwrap_or_default(),
        Some(Tab::Separate(_)) => tab_pages
            .iter()
            .find(|(f, _)| *f == "06-jina-vydani.html")
            .map(|(_, p)| other_issue_links(&p.url, &p.html, &issue_page.url))
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let verdict = title_verdict(&title_url, &title.url, title.status, issue_url.as_deref(), &other_issues);
    d.say(&format!("Otázka 1: {verdict}"));
    if title_ok && issue_url.is_none() && other_issues.is_empty() {
        let other = title_subpage_links(&title.url, &title.html);
        if !other.is_empty() {
            d.say("  Odkazy pod adresou titulu, které nevypadají jako vydání (nestaženo):");
        }
        for (text, u) in other.iter().take(10) {
            d.say(&format!("    {text} → {u}"));
        }
    }
    d.say(&format!("Záložky hledány na: {}", issue_page.url));
    for (label, tab) in &tabs {
        let line = match tab {
            Tab::Separate(u) => format!("SAMOSTATNÁ adresa {u}"),
            Tab::SamePage(h) => format!("část téže stránky (odkaz „{h}“)"),
            Tab::Missing => "odkaz nenalezen – nejspíš přepínač na téže stránce, ověřte ručně".to_string(),
        };
        d.say(&format!("Otázka 2 – {label}: {line}"));
    }

    let mut pages = vec![("02-titul.html", &title)];
    if let Some(i) = &issue {
        pages.push(("03-vydani.html", i));
    }
    pages.extend(tab_pages.iter().map(|(f, p)| (*f, p)));
    let mut epubs: Vec<(String, String, &str)> = Vec::new();
    for (file, p) in pages {
        for (text, link) in epub_links(&p.url, &p.html) {
            if !epubs.iter().any(|(_, l, _)| *l == link) {
                epubs.push((text, link, file));
            }
        }
    }
    d.say("");
    d.say("Odkazy na EPUB (nestaženo):");
    if epubs.is_empty() {
        d.say("  žádné");
    }
    for (text, link, file) in epubs {
        d.say(&format!("  {text} → {link} ({file})"));
    }
    d.finish(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_report_finds_tags_and_form_without_hidden_values() {
        let html = r#"<div class="tags">Přečteno [ 2 ]</div>
        <form method="post" action="/biblio/catalog/1/tag"><input type="hidden" name="csrf" value="TAJNE"><input type="text" name="tag"><button name="add">Přidat značku</button></form>
        <form action="/x"><input name="q"></form>"#;
        let r = tag_report(html).join("
");
        assert!(r.contains("Přečteno [ 2 ]"));
        assert!(r.contains("method=post action=/biblio/catalog/1/tag"));
        assert!(r.contains("name=csrf type=hidden value=…"));
        assert!(!r.contains("TAJNE"));
        assert!(!r.contains("action=/x"));
    }

    #[test]
    fn anonymize_removes_user_data() {
        let html = r#"<div class="user">Přihlášen: Jan Novák (jan.novak@seznam.cz)</div>
<p>JAN NOVÁK, novák</p>
<a href="mailto:jan.novak&#64;seznam.cz">napsat</a> <span>kontakt: x.y%40example.org</span>
<a href="/camelot/12/epub?sv=2024-01-01&amp;se=2026-12-07T10%3A00Z&amp;sig=abc%2Fdef%3D&amp;uid=4711">Celé vydání (EPUB)</a>
<a href="https://cdn.example.com/f.epub?Sig=XYZ&uid=99#x">Svodka</a>
<script>var s = "a.epub?x=1\u0026sig=Q1W2\u0026se=2026";</script>
<input type="hidden" name="token" value="cookie-tajne-1234">"#;
        let secrets = secrets_for("jan.novak@seznam.cz", &["Jan Novák".to_string()]);
        let mut secrets = secrets;
        secrets.push("cookie-tajne-1234".into());
        let out = anonymize(html, &secrets);
        for leaked in ["Novák", "NOVÁK", "novák", "jan.novak", "seznam.cz", "x.y", "abc", "4711", "XYZ", "99#", "Q1W2", "2026-12-07", "tajne"] {
            assert!(!out.contains(leaked), "zůstalo „{leaked}“ v:\n{out}");
        }
        assert!(!out.contains("sv=2024"));
        assert!(out.contains("Přihlášen: ANONYM (ANONYM)"));
        assert!(out.contains("sig=REDACTED&amp;uid=REDACTED\">Celé vydání (EPUB)"));
        assert!(out.contains("Sig=REDACTED&uid=REDACTED#x"));
        assert!(out.contains(r"\u0026sig=REDACTED\u0026se=REDACTED"));
        assert!(out.contains(r#"value="ANONYM""#));
    }

    #[test]
    fn anonymize_keeps_similar_words() {
        let html = r#"<a href="/x?close=1&guid=7&design=3&response=ok&case=2">x</a>
<style>@media (max-width: 600px) { a { color: red } }</style>
<p>Janáček, sigma=1, svatý, user @ home</p>"#;
        let out = anonymize(html, &secrets_for("jn@a.cz", &[]));
        let expected = html.replace("jn@a.cz", ANON_EMAIL);
        assert_eq!(out, expected);
    }

    #[test]
    fn secrets_include_login_local_part_and_name_parts() {
        let s = secrets_for(" jan.novak@seznam.cz ", &["Jan Novák".into()]);
        assert!(s.contains(&"jan.novak@seznam.cz".to_string()));
        assert!(s.contains(&"jan.novak".to_string()));
        assert!(s.contains(&"Jan Novák".to_string()));
        assert!(s.contains(&"Novák".to_string()));
        assert!(s.contains(&"Jan".to_string()));
    }

    const LIST: &str = r#"<a href="/camelot">Camelot</a><a href="/camelot/about">O službě</a>
<a href="/camelot/17">Deník N</a><a href="https://biblio.oui.technology/camelot/18/">Computer</a>"#;

    #[test]
    fn title_link_from_list() {
        let base = "https://biblio.oui.technology/camelot";
        assert_eq!(find_title_link(base, LIST).as_deref(), Some("https://biblio.oui.technology/camelot/17"));
        assert_eq!(find_title_link(base, "<a href='/camelot/x1'>x</a>"), None);
    }

    #[test]
    fn issue_link_and_tabs() {
        let title = "https://biblio.oui.technology/camelot/17";
        let html = r#"<a href="/camelot/17/clanky">Články</a>
<a href="/camelot/17/2026-12-05/epub">Celé vydání (EPUB)</a>
<a href="/camelot/17/2026-12-05">5. 12. 2026</a>"#;
        assert_eq!(find_issue_link(title, html).as_deref(), Some("https://biblio.oui.technology/camelot/17/2026-12-05"));
        assert_eq!(find_issue_link(title, LIST), None);

        let page = r##"<ul><li><a href="#clanky">Články (25)</a></li><li><a href="javascript:void(0)">Rubriky</a></li>
<li><a href="?tab=jina">Jiná vydání</a></li></ul><a href="/x.epub">Svodka (EPUB)</a>"##;
        assert_eq!(find_tab(title, page, "Články"), Tab::SamePage("#clanky".into()));
        assert_eq!(find_tab(title, page, "Rubriky"), Tab::SamePage("javascript:void(0)".into()));
        assert_eq!(find_tab(title, page, "Jiná vydání"), Tab::Separate(format!("{title}?tab=jina")));
        assert_eq!(find_tab(title, "<p>Články</p>", "Články"), Tab::Missing);
        assert_eq!(find_tab(title, r#"<a href="/camelot/17/">Rubriky</a>"#, "Rubriky"), Tab::SamePage("/camelot/17/".into()));

        let epubs = epub_links(title, page);
        assert_eq!(epubs, vec![("Svodka (EPUB)".to_string(), "https://biblio.oui.technology/x.epub".to_string())]);
    }

    #[test]
    fn issue_link_skips_articles() {
        let title = "https://biblio.oui.technology/camelot/17";
        let html = r#"<a href="/camelot/17/clanek/991">Vláda schválila rozpočet</a>
<a href="/camelot/17/rubrika/3">Domácí</a>
<a href="/camelot/17/v/2026-11-26">26. 11. 2026</a>"#;
        assert_eq!(find_issue_link(title, html).as_deref(), Some("https://biblio.oui.technology/camelot/17/v/2026-11-26"));
        assert_eq!(find_issue_link(title, r#"<a href="/camelot/17/clanek/991">Vláda schválila rozpočet</a>"#), None);
        let html = r#"<a href="/camelot/17/x">Aktuální vydání</a>"#;
        assert_eq!(find_issue_link(title, html).as_deref(), Some("https://biblio.oui.technology/camelot/17/x"));
        assert_eq!(title_subpage_links(title, html).len(), 1);
    }

    #[test]
    fn dates_in_link_text() {
        for yes in ["26. 11. 2026", "24.09.2026", "vydání z 2026-11-26", "Pá 5. 12. 2026"] {
            assert!(has_date(yes), "{yes}");
        }
        for no in ["Vláda schválila rozpočet", "Strana 12", "1. 2. 26", "2026"] {
            assert!(!has_date(no), "{no}");
        }
    }

    #[test]
    fn verdict_for_title_address() {
        let t = "https://biblio.oui.technology/camelot/17";
        assert!(title_verdict(t, t, 401, None, &[]).starts_with("NELZE URČIT"));
        assert!(title_verdict(t, "https://biblio.oui.technology/biblio/login", 200, None, &[]).starts_with("NELZE URČIT"));
        assert!(title_verdict(t, "https://biblio.oui.technology/camelot/170", 200, None, &[]).starts_with("NELZE URČIT"));
        assert!(title_verdict(t, &format!("{t}/2026-12-05"), 200, None, &[]).contains("nejnovější vydání"));
        assert!(title_verdict(t, &format!("{t}/"), 200, Some("x"), &[]).contains("STÁLÁ"));
        assert!(title_verdict(t, t, 200, None, &[]).contains("stálá adresa titulu"));
        let others = vec!["https://biblio.oui.technology/camelot/16".to_string()];
        assert!(title_verdict(t, t, 200, Some("x"), &others).contains("JEDNOHO VYDÁNÍ"));
        assert!(title_verdict(t, t, 401, None, &others).starts_with("NELZE URČIT"));
    }

    #[test]
    fn other_issues_only_from_issues_tab() {
        let t = "https://biblio.oui.technology/camelot/17";
        let html = r#"<a href="/camelot/18">Jiný titul v menu</a>
<div id="binding-issues"><a href="/camelot/17">toto vydání</a><a href="/camelot/16?set_binding_id=articles">28. 11. 2026</a></div>"#;
        let part = element_html(html, "binding-issues").unwrap();
        assert_eq!(other_issue_links(t, &part, t), vec!["https://biblio.oui.technology/camelot/16?set_binding_id=articles".to_string()]);
        assert_eq!(element_html(html, "binding-articles"), None);
    }

    /// Skutečný vzorek z --dump-camelot (tests/fixtures/camelot/02-titul.html).
    #[test]
    fn real_sample_answers_both_questions() {
        let t = "https://biblio.oui.technology/camelot/71285";
        let html = include_str!("../tests/fixtures/camelot/02-titul.html");
        assert_eq!(find_tab(t, html, "Články"), Tab::SamePage("#binding-articles".into()));
        assert_eq!(find_tab(t, html, "Rubriky"), Tab::SamePage("#binding-sections".into()));
        assert_eq!(find_tab(t, html, "Jiná vydání"), Tab::SamePage("#binding-issues".into()));
        let others = other_issue_links(t, &element_html(html, "binding-issues").unwrap(), t);
        assert!(others.len() >= 5, "{others:?}");
        assert!(others.iter().all(|u| !u.contains("/camelot/71285")));
        let verdict = title_verdict(t, t, 200, find_issue_link(t, html).as_deref(), &others);
        assert!(verdict.contains("JEDNOHO VYDÁNÍ"), "{verdict}");
        assert_eq!(find_issue_link(t, html), None);
        let epubs: Vec<String> = epub_links(t, html).into_iter().map(|(_, u)| u).collect();
        assert!(epubs.contains(&format!("{t}?action=download_full")) && epubs.contains(&format!("{t}?action=download_digest")));
    }

    #[test]
    fn same_page_ignores_fragment_and_slash() {
        assert!(same_page("https://biblio.oui.technology/camelot/17", "https://biblio.oui.technology/camelot/17/#a"));
        assert!(!same_page("https://biblio.oui.technology/camelot/17", "https://biblio.oui.technology/camelot/17/2026-12-05"));
    }
}

/// Zkouška zápisu značky na živém webu. MĚNÍ DATA NA ÚČTU, proto je potřeba zadat ID knihy.
/// Značku, kterou kniha ještě nemá, přidá, ověří na stránce, VŽDY odebere a ověří původní stav.
fn test_tag(args: &[String]) -> i32 {
    use crate::biblio::{parse_tag_control, Biblio, READ_TAG};
    println!("{}
", crate::util::version_line());
    let Some(id) = args.first().and_then(|a| a.parse::<u32>().ok()) else {
        println!("Použití: burnmedia.exe --test-tag ID_KNIHY");
        return 2;
    };
    let settings = crate::library::Settings::load();
    if !settings.has_credentials() {
        println!("CHYBA: v Nastavení nejsou uložené přihlašovací údaje.");
        return 1;
    }
    let b = Biblio::new();
    if let Err(e) = b.login(&settings.username, &settings.password()) {
        println!("CHYBA: {e}");
        return 1;
    }
    let read = |b: &Biblio| -> Result<(Vec<u32>, Vec<crate::biblio::Tag>), String> {
        let html = b.detail_html(id)?;
        parse_tag_control(&html).ok_or_else(|| "Na stránce nejde přečíst ovládání značek.".to_string())
    };
    let (before, user) = match read(&b) {
        Ok(x) => x,
        Err(e) => {
            println!("CHYBA: {e}");
            return 1;
        }
    };
    println!("Kniha {id}: přiřazeno {} z {} tvých značek.", before.len(), user.len());
    let free = |t: &&crate::biblio::Tag| !before.contains(&t.id);
    let Some(tag) = user.iter().filter(free).find(|t| t.name.trim().to_lowercase() == READ_TAG).or_else(|| user.iter().find(free)) else {
        println!("Tahle kniha už má všechny tvoje značky (nebo žádnou nemáš). Zvol jinou knihu.");
        return 2;
    };
    println!("Zkouška: přidám značku „{}“ a hned ji odeberu.
", tag.name);
    crate::log::write(&format!("test-tag: kniha {id}, značka {} ({})", tag.id, tag.name));

    let mut fails = 0;
    let mut check = |name: &str, ok: bool, info: String| {
        println!("{} {name}: {info}", if ok { "[OK]  " } else { "[CHYBA]" });
        crate::log::write(&format!("test-tag {name}: {} {info}", if ok { "OK" } else { "CHYBA" }));
        if !ok {
            fails += 1;
        }
    };

    match b.set_tag(id, tag.id, true) {
        Ok(ids) => check("Přidání značky", ids.contains(&tag.id), format!("web vrátil značky knihy: {ids:?}")),
        Err(e) => check("Přidání značky", false, e),
    }
    match read(&b) {
        Ok((now, _)) => check("Značka je na stránce", now.contains(&tag.id), format!("přiřazeno {}", now.len())),
        Err(e) => check("Značka je na stránce", false, e),
    }

    // Odebrání se zkusí vždy (i když předchozí kroky selhaly), aby účet zůstal beze změny.
    let mut removed = b.set_tag(id, tag.id, false);
    if removed.is_err() {
        std::thread::sleep(std::time::Duration::from_secs(2));
        removed = b.set_tag(id, tag.id, false);
    }
    match removed {
        Ok(ids) => check("Odebrání značky", !ids.contains(&tag.id), format!("web vrátil značky knihy: {ids:?}")),
        Err(e) => check("Odebrání značky", false, e),
    }
    let mut restored = false;
    match read(&b) {
        Ok((after, _)) => {
            let (mut a, mut c) = (after.clone(), before.clone());
            a.sort_unstable();
            c.sort_unstable();
            restored = a == c;
            check("Původní stav obnoven", restored, format!("před zkouškou {} značek, nyní {}", before.len(), after.len()));
        }
        Err(e) => check("Původní stav obnoven", false, e),
    }
    if !restored {
        println!("
POZOR: značka „{}“ u knihy {id} mohla zůstat přiřazená. Odeberte ji ručně: detail knihy → ×.", tag.name);
    }
    println!("
Protokol: {}", crate::log::log_path().display());
    i32::from(fails > 0)
}
