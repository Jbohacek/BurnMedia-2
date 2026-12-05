//! Knihovna stažených audioknih a nastavení aplikace.
//!
//! Knihovna se ukládá do `library.json` přímo ve složce s knihami
//! (zápis přes dočasný soubor → nikdy se nepoškodí, na rozdíl od původního XML,
//! které se zapisovalo bez zkrácení souboru).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::biblio::BookDetail;
use crate::jobs::Verification;

// ---------------------------------------------------------------------------
// Nastavení
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub library_dir: PathBuf,
    pub username: String,
    /// Heslo zašifrované přes Windows DPAPI (base64) – čitelné jen pro tohoto uživatele Windows.
    pub password_enc: String,
    pub verify: VerifySetting,
    pub eject_after_burn: bool,
    pub auto_continue: bool,
    pub hide_read: bool,
    pub ui_scale: f32,
    pub last_category: u32,
    /// Verze aplikace při posledním spuštění (pro záznam o aktualizaci).
    pub last_version: String,
    /// ID titulů z RSS kanálu, které už uživatel viděl. `None` = kanál se ještě nikdy nenačetl
    /// (první načtení je jen základ, aby aplikace neohlásila „96 nových“).
    pub seen_news: Option<Vec<u32>>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum VerifySetting {
    None,
    Quick,
    Full,
}

impl VerifySetting {
    pub fn to_job(self) -> Verification {
        match self {
            VerifySetting::None => Verification::None,
            VerifySetting::Quick => Verification::Quick,
            VerifySetting::Full => Verification::Full,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            library_dir: default_library_dir(),
            username: String::new(),
            password_enc: String::new(),
            verify: VerifySetting::Quick,
            eject_after_burn: true,
            auto_continue: true,
            hide_read: false,
            ui_scale: 1.0,
            last_category: 259,
            last_version: String::new(),
            seen_news: None,
        }
    }
}

fn default_library_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("BURNMEDIA_DATA") {
        return PathBuf::from(d).join("Audioknihy");
    }
    let base = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let docs = base.join("Documents");
    if docs.exists() { docs.join("Audioknihy") } else { base.join("Audioknihy") }
}

pub fn app_data_dir() -> PathBuf {
    // BURNMEDIA_DATA = přenosný režim / testování (vše v jedné složce).
    if let Some(d) = std::env::var_os("BURNMEDIA_DATA") {
        return PathBuf::from(d);
    }
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("BurnMedia")
}

fn settings_path() -> PathBuf {
    app_data_dir().join("settings.json")
}

impl Settings {
    pub fn load() -> Settings {
        std::fs::read_to_string(settings_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(app_data_dir());
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = write_atomic(&settings_path(), s.as_bytes());
        }
    }

    pub fn password(&self) -> String {
        dpapi::decrypt(&self.password_enc).unwrap_or_default()
    }

    pub fn set_password(&mut self, p: &str) {
        self.password_enc = dpapi::encrypt(p).unwrap_or_default();
    }

    pub fn has_credentials(&self) -> bool {
        !self.username.trim().is_empty() && !self.password_enc.is_empty()
    }
}

pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}

// ---------------------------------------------------------------------------
// Knihovna
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Disc {
    pub number: u32,
    /// Složka s obsahem CD (relativně ke složce knihy).
    pub folder: String,
    pub size: u64,
    pub files: u32,
    pub burn_count: u32,
    pub last_burned: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct LibBook {
    pub id: u32,
    pub title: String,
    pub author: String,
    pub annotation: String,
    pub narrators: String,
    pub total_time: String,
    pub categories: Vec<String>,
    /// Složka knihy (relativně ke knihovně).
    pub folder: String,
    pub discs: Vec<Disc>,
    pub downloaded_at: String,
    /// Ručně skryté / archivované.
    pub archived: bool,
}

impl LibBook {
    pub fn burned_discs(&self) -> usize {
        self.discs.iter().filter(|d| d.burn_count > 0).count()
    }
    pub fn fully_burned(&self) -> bool {
        !self.discs.is_empty() && self.burned_discs() == self.discs.len()
    }
    pub fn total_size(&self) -> u64 {
        self.discs.iter().map(|d| d.size).sum()
    }
    /// Krátký název disku (max 16 znaků, bez diakritiky – kvůli ISO 9660).
    pub fn volume_label(&self, disc: u32) -> String {
        let base: String = strip_diacritics(&self.title)
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == ' ')
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("_")
            .to_uppercase();
        let suffix = if self.discs.len() > 1 { format!("_CD{disc}") } else { String::new() };
        let max = 16 - suffix.len();
        let mut b: String = base.chars().take(max).collect();
        if b.is_empty() {
            b = "AUDIOKNIHA".into();
        }
        format!("{b}{suffix}")
    }
}

#[derive(Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Library {
    pub books: Vec<LibBook>,
    #[serde(skip)]
    pub root: PathBuf,
}

impl Library {
    pub fn load(root: &Path) -> Library {
        let _ = std::fs::create_dir_all(root);
        let mut lib: Library = std::fs::read_to_string(root.join("library.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        lib.root = root.to_path_buf();
        lib
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(&self.root);
        match serde_json::to_string_pretty(self) {
            Ok(s) => {
                if let Err(e) = write_atomic(&self.root.join("library.json"), s.as_bytes()) {
                    crate::log::write(&format!("Uložení knihovny selhalo: {e}"));
                }
            }
            Err(e) => crate::log::write(&format!("Serializace knihovny selhala: {e}")),
        }
    }

    pub fn get(&self, id: u32) -> Option<&LibBook> {
        self.books.iter().find(|b| b.id == id)
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut LibBook> {
        self.books.iter_mut().find(|b| b.id == id)
    }

    pub fn book_dir(&self, b: &LibBook) -> PathBuf {
        self.root.join(&b.folder)
    }

    pub fn disc_dir(&self, b: &LibBook, d: &Disc) -> PathBuf {
        let dir = self.book_dir(b);
        if d.folder.is_empty() { dir } else { dir.join(&d.folder) }
    }

    pub fn upsert(&mut self, book: LibBook) {
        if let Some(b) = self.get_mut(book.id) {
            // Zachováme historii vypalování, pokud se CD shodují.
            let mut nb = book;
            for d in nb.discs.iter_mut() {
                if let Some(old) = b.discs.iter().find(|o| o.number == d.number) {
                    d.burn_count = old.burn_count;
                    d.last_burned = old.last_burned.clone();
                }
            }
            *b = nb;
        } else {
            self.books.push(book);
        }
        self.save();
    }

    pub fn mark_burned(&mut self, id: u32, disc: u32) {
        if let Some(b) = self.get_mut(id)
            && let Some(d) = b.discs.iter_mut().find(|d| d.number == disc) {
                d.burn_count += 1;
                d.last_burned = crate::util::now_string();
            }
        self.save();
    }

    pub fn set_burned(&mut self, id: u32, disc: Option<u32>, burned: bool) {
        if let Some(b) = self.get_mut(id) {
            for d in b.discs.iter_mut().filter(|d| disc.is_none_or(|n| n == d.number)) {
                if burned {
                    if d.burn_count == 0 {
                        d.burn_count = 1;
                        d.last_burned = crate::util::now_string();
                    }
                } else {
                    d.burn_count = 0;
                    d.last_burned.clear();
                }
            }
        }
        self.save();
    }

    pub fn remove(&mut self, id: u32, delete_files: bool) -> Result<(), String> {
        if let Some(pos) = self.books.iter().position(|b| b.id == id) {
            if delete_files {
                let dir = self.book_dir(&self.books[pos]);
                if dir.starts_with(&self.root) && dir != self.root && dir.exists() {
                    std::fs::remove_dir_all(&dir).map_err(|e| format!("Nelze smazat složku: {e}"))?;
                }
            }
            self.books.remove(pos);
            self.save();
        }
        Ok(())
    }

    /// Kontrola, že soubory knih na disku pořád existují; přepočte velikosti.
    pub fn refresh_sizes(&mut self) {
        let root = self.root.clone();
        for b in self.books.iter_mut() {
            let bdir = root.join(&b.folder);
            for d in b.discs.iter_mut() {
                let dir = if d.folder.is_empty() { bdir.clone() } else { bdir.join(&d.folder) };
                let (size, files) = dir_stats(&dir);
                d.size = size;
                d.files = files;
            }
        }
    }

    pub fn missing_files(&self, b: &LibBook) -> bool {
        b.discs.iter().any(|d| !self.disc_dir(b, d).exists())
    }

    /// Import existující složky (např. z původní aplikace: „Det_Název_Autor“ s podsložkami CD_1, CD_2…).
    pub fn import_folder(&mut self, src: &Path) -> Result<u32, String> {
        let name = src.file_name().map(|n| n.to_string_lossy().to_string()).ok_or("Neplatná složka")?;
        let (title, author) = parse_old_folder_name(&name);
        let mut sub: Vec<(u32, PathBuf)> = std::fs::read_dir(src)
            .map_err(|e| format!("Nelze číst složku: {e}"))?
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().to_string();
                let num = disc_number(&n)?;
                Some((num, e.path()))
            })
            .collect();
        sub.sort_by_key(|(n, _)| *n);
        // Složka musí ležet uvnitř knihovny, jinak ji tam zkopírujeme.
        let folder_in_lib = if src.starts_with(&self.root) {
            src.strip_prefix(&self.root).unwrap().to_string_lossy().to_string()
        } else {
            let dest_name = sanitize(&format!("{author} - {title}"));
            let dest = unique_dir(&self.root.join(&dest_name));
            copy_dir(src, &dest).map_err(|e| format!("Kopírování selhalo: {e}"))?;
            dest.strip_prefix(&self.root).unwrap().to_string_lossy().to_string()
        };
        let base = self.root.join(&folder_in_lib);
        let discs: Vec<Disc> = if sub.is_empty() {
            let (size, files) = dir_stats(&base);
            vec![Disc { number: 1, folder: String::new(), size, files, ..Default::default() }]
        } else {
            sub.iter()
                .map(|(n, p)| {
                    let rel = p.file_name().unwrap().to_string_lossy().to_string();
                    let (size, files) = dir_stats(&base.join(&rel));
                    Disc { number: *n, folder: rel, size, files, ..Default::default() }
                })
                .collect()
        };
        // Importované knihy nemají ID z webu – použijeme vysoká čísla.
        let id = self.books.iter().map(|b| b.id).filter(|i| *i >= 3_000_000_000).max().map(|m| m + 1).unwrap_or(3_000_000_000);
        self.upsert(LibBook {
            id,
            title,
            author,
            folder: folder_in_lib,
            discs,
            downloaded_at: crate::util::now_string(),
            ..Default::default()
        });
        Ok(id)
    }
}

fn parse_old_folder_name(name: &str) -> (String, String) {
    // „Det_Název_Autor“ (původní BooksDownload) nebo „Autor - Název“ (tato aplikace)
    let parts: Vec<&str> = name.split('_').collect();
    if parts.len() >= 3 && parts[0].chars().count() <= 3 {
        return (parts[1..parts.len() - 1].join("_"), parts[parts.len() - 1].to_string());
    }
    if let Some((a, t)) = name.split_once(" - ") {
        return (t.trim().to_string(), a.trim().to_string());
    }
    (name.to_string(), String::new())
}

pub fn disc_number(name: &str) -> Option<u32> {
    let up = name.to_uppercase();
    if !up.starts_with("CD") {
        return None;
    }
    let digits: String = up.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

pub fn dir_stats(dir: &Path) -> (u64, u32) {
    let mut size = 0u64;
    let mut files = 0u32;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                let (s, f) = dir_stats(&e.path());
                size += s + 2048;
                files += f;
            } else {
                size += crate::util::size_on_disc(m.len());
                files += 1;
            }
        }
    }
    (size, files)
}

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let p = e.path();
        let t = dst.join(e.file_name());
        if p.is_dir() {
            copy_dir(&p, &t)?;
        } else {
            std::fs::copy(&p, &t)?;
        }
    }
    Ok(())
}

pub fn unique_dir(p: &Path) -> PathBuf {
    if !p.exists() {
        return p.to_path_buf();
    }
    for i in 2..1000 {
        let c = PathBuf::from(format!("{} ({i})", p.display()));
        if !c.exists() {
            return c;
        }
    }
    p.to_path_buf()
}

/// Bezpečný název složky pro Windows (původní aplikace padala na „?“, „:“ apod.).
pub fn sanitize(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c })
        .collect();
    s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut s: String = s.chars().take(90).collect();
    while s.ends_with('.') || s.ends_with(' ') {
        s.pop();
    }
    let reserved = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "LPT1", "LPT2"];
    if s.is_empty() || reserved.contains(&s.to_uppercase().as_str()) {
        s = format!("Kniha {s}");
    }
    s
}

pub fn strip_diacritics(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'á' | 'ä' | 'à' | 'â' => 'a',
            'Á' | 'Ä' | 'À' | 'Â' => 'A',
            'č' => 'c',
            'Č' => 'C',
            'ď' => 'd',
            'Ď' => 'D',
            'é' | 'ě' | 'ë' | 'è' | 'ê' => 'e',
            'É' | 'Ě' | 'Ë' | 'È' | 'Ê' => 'E',
            'í' | 'ï' | 'î' => 'i',
            'Í' | 'Ï' | 'Î' => 'I',
            'ľ' | 'ĺ' => 'l',
            'Ľ' | 'Ĺ' => 'L',
            'ň' => 'n',
            'Ň' => 'N',
            'ó' | 'ö' | 'ô' => 'o',
            'Ó' | 'Ö' | 'Ô' => 'O',
            'ř' => 'r',
            'Ř' => 'R',
            'š' => 's',
            'Š' => 'S',
            'ť' => 't',
            'Ť' => 'T',
            'ú' | 'ů' | 'ü' => 'u',
            'Ú' | 'Ů' | 'Ü' => 'U',
            'ý' => 'y',
            'Ý' => 'Y',
            'ž' => 'z',
            'Ž' => 'Z',
            c => c,
        })
        .collect()
}

pub fn from_detail(d: &BookDetail, folder: String, discs: Vec<Disc>) -> LibBook {
    LibBook {
        id: d.id,
        title: d.title.clone(),
        author: d.author.clone(),
        annotation: d.annotation.clone(),
        narrators: d.narrators.clone(),
        total_time: d.total_time.clone(),
        categories: d.categories.clone(),
        folder,
        discs,
        downloaded_at: crate::util::now_string(),
        archived: false,
    }
}

// ---------------------------------------------------------------------------
// DPAPI – šifrování hesla pro aktuálního uživatele Windows
// ---------------------------------------------------------------------------

mod dpapi {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    pub fn encrypt(plain: &str) -> Option<String> {
        if plain.is_empty() {
            return Some(String::new());
        }
        unsafe {
            let bytes = plain.as_bytes();
            let input = CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr() as *mut u8 };
            let mut out = CRYPT_INTEGER_BLOB::default();
            CryptProtectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
            let data = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            let _ = LocalFree(Some(HLOCAL(out.pbData as *mut _)));
            Some(super::b64::encode(&data))
        }
    }

    pub fn decrypt(enc: &str) -> Option<String> {
        if enc.is_empty() {
            return None;
        }
        let data = super::b64::decode(enc)?;
        unsafe {
            let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
            let mut out = CRYPT_INTEGER_BLOB::default();
            CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
            let plain = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            let _ = LocalFree(Some(HLOCAL(out.pbData as *mut _)));
            String::from_utf8(plain).ok()
        }
    }
}

mod b64 {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub fn encode(d: &[u8]) -> String {
        let mut s = String::new();
        for c in d.chunks(3) {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            s.push(T[(n >> 18) as usize & 63] as char);
            s.push(T[(n >> 12) as usize & 63] as char);
            s.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
            s.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
        }
        s
    }

    pub fn decode(s: &str) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        let vals: Vec<u8> = s
            .bytes()
            .filter(|b| *b != b'=')
            .map(|b| T.iter().position(|t| *t == b).map(|p| p as u8))
            .collect::<Option<_>>()?;
        for c in vals.chunks(4) {
            let mut n = 0u32;
            for (i, v) in c.iter().enumerate() {
                n |= (*v as u32) << (18 - 6 * i);
            }
            out.push((n >> 16) as u8);
            if c.len() > 2 {
                out.push((n >> 8) as u8);
            }
            if c.len() > 3 {
                out.push(n as u8);
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b64_roundtrip() {
        for s in ["", "a", "ab", "abc", "ukazka123", "žluťoučký kůň"] {
            assert_eq!(b64::decode(&b64::encode(s.as_bytes())).unwrap(), s.as_bytes());
        }
    }

    #[test]
    fn dpapi_roundtrip() {
        let e = dpapi::encrypt("ukázkový text").unwrap();
        assert!(!e.contains("ukázkový"));
        assert_eq!(dpapi::decrypt(&e).unwrap(), "ukázkový text");
    }

    #[test]
    fn sanitize_names() {
        assert_eq!(sanitize("Kdo je vrah?: \"Díl 1\""), "Kdo je vrah__ _Díl 1_");
        assert_eq!(sanitize("Konec..."), "Konec");
    }

    #[test]
    fn labels() {
        let b = LibBook { title: "Tajemství strašidelného zámku".into(), discs: vec![Disc::default(), Disc::default()], ..Default::default() };
        assert_eq!(b.volume_label(2), "TAJEMSTVI_ST_CD2");
        assert!(b.volume_label(2).len() <= 16);
    }

    #[test]
    fn old_names() {
        assert_eq!(parse_old_folder_name("Det_Tajemství strašidelného zámku_Arthur Robert"), ("Tajemství strašidelného zámku".into(), "Arthur Robert".into()));
        assert_eq!(disc_number("CD_2"), Some(2));
        assert_eq!(disc_number("CD 10"), Some(10));
        assert_eq!(disc_number("Ostatní"), None);
    }
}
