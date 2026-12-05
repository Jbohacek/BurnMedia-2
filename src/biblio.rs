//! Klient pro katalog Biblio (https://biblio.oui.technology).
//!
//! Opravuje chyby původní C# verze:
//!  * přihlášení se skutečně ověřuje (dřív se vždy tvrdilo „přihlášeno“),
//!  * stránkování kategorií (dřív se 1. stránka načítala dvakrát a URL obsahovalo „&next=11“),
//!  * hledání probíhá na serveru (není nutné stahovat celou kategorii),
//!  * stahování funguje i bez hlavičky Content-Length a nepadá UI.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};

pub const BASE: &str = "https://biblio.oui.technology";

/// Kategorie (stejné jako v původní aplikaci + „Vše“).
pub const CATEGORIES: &[(&str, u32)] = &[
    ("Všechny knihy", 259),
    ("Detektivky", 1),
    ("Romány", 2),
    ("Dobrodružství", 4),
    ("Osobnosti", 7),
    ("Cestopisy", 13),
    ("Povídky", 21),
    ("Humor", 23),
    ("Novely", 68),
    ("Deníky", 132),
    ("Kultura", 133),
    ("Legendy", 179),
    ("Láska", 181),
    ("Aforismy", 272),
    ("Komedie", 306),
];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct BookRow {
    pub id: u32,
    pub title: String,
    pub author: String,
    pub since: String,
}

#[derive(Clone, Debug, Default)]
pub struct SearchPage {
    pub total: Option<u32>,
    pub rows: Vec<BookRow>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BookDetail {
    pub id: u32,
    pub title: String,
    pub subtitle: String,
    pub author: String,
    pub annotation: String,
    pub categories: Vec<String>,
    pub narrators: String,
    pub total_time: String,
    pub carriers: u32,
    pub catalog_no: String,
    pub edition: String,
    pub download_links: Vec<String>,
    /// Odkazy jsou odvozené (uživatel nebyl přihlášen) – nemusí sedět.
    pub links_guessed: bool,
    /// Web knihu označuje jako už přečtenou / půjčenou.
    pub marked_read: bool,
}

impl BookDetail {
    pub fn url(&self) -> String {
        format!("{BASE}/biblio/catalog/{}", self.id)
    }
}

pub struct Biblio {
    client: reqwest::blocking::Client,
    logged_in: AtomicBool,
}

fn sel(s: &str) -> Selector {
    Selector::parse(s).expect("selector")
}

fn text_of(e: ElementRef) -> String {
    let t: String = e.text().collect::<Vec<_>>().join("");
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn first_text(root: ElementRef, selector: &str) -> String {
    root.select(&sel(selector)).next().map(text_of).unwrap_or_default()
}

fn first_number(s: &str) -> Option<u32> {
    let digits: String = s.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

impl Biblio {
    pub fn new() -> Self {
        let client = reqwest::blocking::Client::builder()
            .cookie_store(true)
            .user_agent(concat!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) BurnMedia/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(20))
            .timeout(None)
            .build()
            .expect("HTTP klient");
        Biblio { client, logged_in: AtomicBool::new(false) }
    }

    pub fn is_logged_in(&self) -> bool {
        self.logged_in.load(Ordering::SeqCst)
    }

    fn get_text(&self, url: &str) -> Result<String, String> {
        let resp = self
            .client
            .get(url)
            .timeout(Duration::from_secs(60))
            .send()
            .map_err(|e| format!("Nelze se připojit k webu Biblio: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("Web Biblio vrátil chybu {}", resp.status()));
        }
        resp.text().map_err(|e| format!("Chyba při čtení odpovědi: {e}"))
    }

    /// Přihlášení – ověří, že web uživatele opravdu přihlásil.
    pub fn login(&self, user: &str, pass: &str) -> Result<(), String> {
        let form = [("login", user), ("password", pass), ("__log_in", "1"), ("__log_in_redirect", "1")];
        let resp = self
            .client
            .post(format!("{BASE}/biblio/catalog"))
            .form(&form)
            .timeout(Duration::from_secs(60))
            .send()
            .map_err(|e| format!("Nelze se připojit k webu Biblio: {e}"))?;
        let status = resp.status();
        let html = resp.text().map_err(|e| format!("Chyba při čtení odpovědi: {e}"))?;
        let ok = !html.contains("Uživatel nepřihlášen") && !html.contains("name=\"login_form\"");
        crate::log::write(&format!("Přihlášení: HTTP {status}, přihlášen={ok}"));
        self.logged_in.store(ok, Ordering::SeqCst);
        if ok {
            crate::log::write("Přihlášení k Biblio: OK");
            Ok(())
        } else {
            crate::log::write("Přihlášení k Biblio: odmítnuto");
            Err("Přihlášení se nepodařilo – zkontrolujte e-mail a heslo v Nastavení.".into())
        }
    }

    /// Hledání v katalogu (jen audioknihy MP3).
    pub fn search(&self, query: &str, category: Option<u32>, offset: u32, limit: u32) -> Result<SearchPage, String> {
        let path = match category {
            Some(c) => format!("{BASE}/biblio/catalog/category/{c}"),
            None => format!("{BASE}/biblio/catalog"),
        };
        let mut url = reqwest::Url::parse(&path).map_err(|e| e.to_string())?;
        {
            let mut q = url.query_pairs_mut();
            if !query.trim().is_empty() {
                q.append_pair("query", query.trim());
            }
            q.append_pair("media_type", "mp3");
            q.append_pair("list-form-controls-submitted", "1");
            q.append_pair("form_name", "Catalog");
            q.append_pair("offset", &offset.to_string());
            q.append_pair("limit", &limit.to_string());
        }
        let html = self.get_text(url.as_str())?;
        Ok(parse_search(&html))
    }

    pub fn detail(&self, id: u32) -> Result<BookDetail, String> {
        let html = self.get_text(&format!("{BASE}/biblio/catalog/{id}"))?;
        if self.is_logged_in() && html.contains("Uživatel nepřihlášen") {
            // Relace vypršela.
            self.logged_in.store(false, Ordering::SeqCst);
        }
        let d = parse_detail(id, &html);
        if d.title.is_empty() {
            return Err("Kniha nebyla na webu nalezena.".into());
        }
        Ok(d)
    }

    /// Ověří odkaz ke stažení (stáhne jen 1 bajt). Vrací popis odpovědi.
    pub fn probe_download(&self, url_path: &str) -> String {
        let url = if url_path.starts_with("http") { url_path.to_string() } else { format!("{BASE}{url_path}") };
        match self.client.get(&url).header(reqwest::header::RANGE, "bytes=0-0").timeout(Duration::from_secs(60)).send() {
            Ok(r) => {
                let ct = r.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("?").to_string();
                let host = r.url().host_str().unwrap_or("?").to_string();
                format!("HTTP {} · {ct} · server {host}", r.status())
            }
            Err(e) => format!("chyba: {e}"),
        }
    }

    /// Stáhne soubor s průběhem. Vrací počet stažených bajtů.
    pub fn download(
        &self,
        url_path: &str,
        dest: &Path,
        cancel: &AtomicBool,
        mut progress: impl FnMut(u64, Option<u64>),
    ) -> Result<u64, String> {
        let url = if url_path.starts_with("http") { url_path.to_string() } else { format!("{BASE}{url_path}") };
        let mut resp = self.client.get(&url).send().map_err(|e| format!("Stahování selhalo: {e}"))?;
        if resp.status().as_u16() == 404 {
            return Err("404".into());
        }
        if matches!(resp.status().as_u16(), 401 | 403) {
            self.logged_in.store(false, Ordering::SeqCst);
            return Err("401".into());
        }
        if !resp.status().is_success() {
            return Err(format!("Server vrátil chybu {}", resp.status()));
        }
        let ctype = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_lowercase();
        if ctype.contains("text/html") {
            self.logged_in.store(false, Ordering::SeqCst);
            return Err("Web místo souboru vrátil stránku – nejste přihlášeni (zkontrolujte Nastavení).".into());
        }
        let total = resp.content_length();
        let part = dest.with_extension("part");
        let mut file = std::io::BufWriter::with_capacity(
            1 << 20,
            std::fs::File::create(&part).map_err(|e| format!("Nelze vytvořit soubor: {e}"))?,
        );
        let mut buf = vec![0u8; 256 * 1024];
        let mut done = 0u64;
        loop {
            if cancel.load(Ordering::SeqCst) {
                drop(file);
                let _ = std::fs::remove_file(&part);
                return Err("Zrušeno".into());
            }
            let n = resp.read(&mut buf).map_err(|e| format!("Přerušené stahování: {e}"))?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| format!("Zápis na disk selhal: {e}"))?;
            done += n as u64;
            progress(done, total);
        }
        file.flush().map_err(|e| format!("Zápis na disk selhal: {e}"))?;
        drop(file);
        if let Some(t) = total
            && done != t {
                let _ = std::fs::remove_file(&part);
                return Err(format!("Stahování nebylo kompletní ({done} z {t} B)."));
            }
        let _ = std::fs::remove_file(dest);
        std::fs::rename(&part, dest).map_err(|e| format!("Nelze přejmenovat soubor: {e}"))?;
        Ok(done)
    }
}

pub fn parse_search(html: &str) -> SearchPage {
    let doc = Html::parse_document(html);
    let total = doc.select(&sel(".results")).next().map(text_of).and_then(|t| first_number(&t));
    let mut rows = Vec::new();
    // Prosinec 2026: výpis je ze „div.list-item.data-row“ (dřív „tr.data-row“) a ID knihy
    // už není v atributu data-pytis-row-key – bereme ho z odkazu na detail.
    for row in doc.select(&sel(".data-row")) {
        let link = row
            .select(&sel("h3 a[href], .id-titles a[href], .id-title a[href]"))
            .next()
            .or_else(|| row.select(&sel("a[href]")).find(|a| a.value().attr("href").is_some_and(|h| book_id_from_href(h).is_some())));
        let id = row
            .value()
            .attr("data-pytis-row-key")
            .and_then(|v| v.parse().ok())
            .or_else(|| link.and_then(|a| a.value().attr("href")).and_then(book_id_from_href));
        let Some(id) = id else { continue };
        let title = link.map(link_title).filter(|t| !t.is_empty()).unwrap_or_else(|| first_text(row, ".id-titles"));
        rows.push(BookRow { id, title, author: authors_of(row), since: first_text(row, ".field.id-since") });
    }
    SearchPage { total, rows }
}

/// ID knihy z odkazu typu /biblio/catalog/34113 nebo /biblio/catalog/category/1/34113.
pub fn book_id_from_href(href: &str) -> Option<u32> {
    let path = href.split(['?', '#']).next()?;
    if !path.contains("/catalog/") || path.contains("/author/") || path.contains("/narrator/") || path.contains("/items/") {
        return None;
    }
    let last = path.trim_end_matches('/').rsplit('/').next()?;
    let id: u32 = last.parse().ok()?;
    // „/catalog/category/1“ je odkaz na kategorii, ne na knihu.
    let before = path.trim_end_matches('/').rsplit('/').nth(1)?;
    (before != "category").then_some(id)
}

/// Text odkazu bez doplňku „, 1 z 1374“ (span.list-item-position).
fn link_title(a: ElementRef) -> String {
    let own: String = a
        .children()
        .filter_map(|c| c.value().as_text().map(|t| t.to_string()))
        .collect::<Vec<_>>()
        .join("");
    let t = own.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() { text_of(a) } else { t }
}

/// Autoři – více autorů oddělíme čárkou.
fn authors_of(root: ElementRef) -> String {
    // Pozor: popisek pole má třídy „field-label id-authors“ – chceme jen hodnotu („field id-authors“).
    let Some(field) = root.select(&sel(".field.id-authors")).next() else { return String::new() };
    let names: Vec<String> = field.select(&sel(".author, a")).map(text_of).filter(|s| !s.is_empty()).collect();
    let mut uniq: Vec<String> = Vec::new();
    for n in names {
        if !uniq.contains(&n) {
            uniq.push(n);
        }
    }
    if uniq.is_empty() { text_of(field) } else { uniq.join(", ") }
}

pub fn parse_detail(id: u32, html: &str) -> BookDetail {
    let doc = Html::parse_document(html);
    let root = doc.root_element();
    let mut d = BookDetail {
        id,
        title: first_text(root, "#main-heading"),
        subtitle: first_text(root, ".field.id-subtitle"),
        author: authors_of(root),
        annotation: first_text(root, ".field.id-annotation"),
        categories: root.select(&sel(".field.id-categories li")).map(text_of).filter(|s| !s.is_empty()).collect(),
        ..Default::default()
    };

    // Vybereme sekci s MP3 (dílo může být ve více podobách).
    let sections: Vec<ElementRef> = root.select(&sel("section.section-level-2")).collect();
    let section = sections
        .iter()
        .find(|s| first_text(**s, "h2").to_uppercase().starts_with("MP3"))
        .or(sections.first())
        .copied();
    if let Some(sec) = section {
        d.catalog_no = sec.value().id().unwrap_or_default().to_string();
        d.edition = first_text(sec, "h2");
        d.narrators = first_text(sec, ".field.id-narrators");
        d.total_time = first_text(sec, ".field.id-displayed_total_time");
        d.carriers = first_number(&first_text(sec, ".field.id-carriers")).unwrap_or(0);
        // Odkazy na ZIP hledáme kdekoli v sekci (třída „download-links“ se může měnit).
        let mut links: Vec<String> = Vec::new();
        for h in sec.select(&sel("a[href]")).filter_map(|a| a.value().attr("href")) {
            let path = h.split(['?', '#']).next().unwrap_or(h);
            if path.to_lowercase().ends_with(".zip") && !links.iter().any(|l| l == h) {
                links.push(h.to_string());
            }
        }
        links.sort_by_key(|l| cd_number(l).unwrap_or(0));
        d.download_links = links;
        if d.download_links.is_empty() {
            // Nepřihlášený pohled: odvodíme odkazy z adres ukázkových stop.
            let item = sec
                .select(&sel("a[href]"))
                .filter_map(|a| a.value().attr("href"))
                .find_map(|h| {
                    let rest = h.split("/items/").nth(1)?;
                    rest.split('/').next().map(str::to_string)
                });
            if let (Some(item), false) = (item, d.catalog_no.is_empty()) {
                d.links_guessed = true;
                let n = d.carriers.max(1);
                d.download_links = (1..=n)
                    .map(|i| format!("/biblio/catalog/{id}/items/{item}/{}-CD{i}.zip", d.catalog_no))
                    .collect();
            }
        }
        if d.carriers == 0 {
            d.carriers = d.download_links.len() as u32;
        }
    }

    // Původní heuristika: značka „[n]“ v štítcích = kniha už byla půjčena/přečtena.
    let tags = root.select(&sel(".tags")).next().map(text_of);
    let scope = tags.as_deref().unwrap_or(html);
    d.marked_read = has_bracket_number(scope);
    d
}

/// Číslo CD z názvu souboru („…-CD2.zip“ → 2).
fn cd_number(link: &str) -> Option<u32> {
    let up = link.to_uppercase();
    let pos = up.rfind("CD")?;
    let digits: String = up[pos + 2..].chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

fn has_bracket_number(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'[' {
            let mut j = i + 1;
            while j < b.len() && b[j] == b' ' {
                j += 1;
            }
            let start = j;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let digits = j > start;
            while j < b.len() && b[j] == b' ' {
                j += 1;
            }
            if digits && j < b.len() && b[j] == b']' {
                return true;
            }
        }
        i += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_rows() {
        let html = r#"<div class="results">Detektivky: Nalezeno 1172 záznamů typu MP3.</div>
        <table><tr data-pytis-row-key="34147" class="data-row odd"><td><span class="field id-titles"><a href="/x">Poslední smrt roku</a></span></td>
        <td><span class="field id-authors"><a href="/a">Hannah Sophie</a></span></td><td></td><td><span class="field id-since">12.11.2026</span></td></tr></table>"#;
        let p = parse_search(html);
        assert_eq!(p.total, Some(1172));
        assert_eq!(p.rows.len(), 1);
        assert_eq!(p.rows[0].id, 34147);
        assert_eq!(p.rows[0].title, "Poslední smrt roku");
        assert_eq!(p.rows[0].author, "Hannah Sophie");
    }

    /// Podoba webu od prosince 2026 (bloky místo tabulky, ID jen v odkazu).
    #[test]
    fn search_rows_2026_12() {
        let html = r#"<div class="results">Detektivky: Nalezeno 1177 záznamů typu MP3.</div>
        <div class="body"><div class="content">
        <div class="list-item data-row odd even-group group-start">
          <h3 title="Podrobnosti"><a href="/biblio/catalog/category/1/34170" title="x">Případ forchheimského rádce : Zločiny na Velké Moravě<span class="list-item-position">, 1 z 1177</span></a></h3>
          <div class="list-item-content"><div class="meta">
            <span class="meta-item"><span class="field id-authors"><span class="author"><a href="/biblio/catalog/author/11587?list-form-controls-submitted=1">Češka Stanislav</a></span></span></span>
            <span class="meta-item"><span class="field id-displayed_media_types"><span class="format-badge">MP3</span></span></span>
            <span class="meta-item"><span class="label id-since">V katalogu od:</span> <span class="field id-since">03. 12. 2026</span></span>
          </div></div>
        </div>
        <div class="list-item data-row even">
          <h3><a href="/biblio/catalog/34113">Námořník<span class="list-item-position">, 2 z 1177</span></a></h3>
          <span class="field id-authors"><span class="author"><a href="/a/1">Kepler Lars</a></span><span class="author"><a href="/a/2">Druhý Autor</a></span></span>
        </div></div></div>"#;
        let p = parse_search(html);
        assert_eq!(p.total, Some(1177));
        assert_eq!(p.rows.len(), 2);
        assert_eq!(p.rows[0].id, 34170);
        assert_eq!(p.rows[0].title, "Případ forchheimského rádce : Zločiny na Velké Moravě");
        assert_eq!(p.rows[0].author, "Češka Stanislav");
        assert_eq!(p.rows[0].since, "03. 12. 2026");
        assert_eq!(p.rows[1].id, 34113);
        assert_eq!(p.rows[1].author, "Kepler Lars, Druhý Autor");
    }

    #[test]
    fn ids_from_links() {
        assert_eq!(book_id_from_href("/biblio/catalog/category/1/34170"), Some(34170));
        assert_eq!(book_id_from_href("/biblio/catalog/34113?x=1"), Some(34113));
        assert_eq!(book_id_from_href("/biblio/catalog/category/1"), None);
        assert_eq!(book_id_from_href("/biblio/catalog/author/5669"), None);
        assert_eq!(book_id_from_href("/biblio/catalog/34113/items/28323/CD1/01.mp3"), None);
    }

    #[test]
    fn zip_links_anywhere_sorted() {
        let html = r#"<h1 id="main-heading">X</h1><section id="MP7" class="section section-level-2"><h2>MP3: MP7</h2>
        <span class="field id-carriers">2</span>
        <ul class="downloads"><li><a href="/biblio/catalog/9/items/5/MP7-CD2.zip">CD 2</a></li>
        <li><a href="/biblio/catalog/9/items/5/MP7-CD1.zip?t=1">CD 1</a></li></ul></section>"#;
        let d = parse_detail(9, html);
        assert_eq!(d.download_links, vec!["/biblio/catalog/9/items/5/MP7-CD1.zip?t=1", "/biblio/catalog/9/items/5/MP7-CD2.zip"]);
        assert!(!d.links_guessed);
    }

    #[test]
    fn detail_guessed_links() {
        let html = r#"<h1><a id="main-heading">Námořník</a></h1>
        <span class="field id-authors"><a>Kepler Lars</a></span>
        <span class="field id-annotation">Šestice příběhů.</span>
        <span class="field id-categories"><ul><li><a>Detektivky</a></li><li><a>Povídky</a></li></ul></span>
        <section id="MP9786" class="section section-level-2"><h2>MP3: MP9786, Zahálka Martin, 2026</h2>
        <span class="field id-carriers">2</span><span class="field id-displayed_total_time">15 hodin</span>
        <a href="/biblio/catalog/34113/items/28323/CD1/01.mp3">Stopa 1</a></section>"#;
        let d = parse_detail(34113, html);
        assert_eq!(d.title, "Námořník");
        assert_eq!(d.author, "Kepler Lars");
        assert_eq!(d.carriers, 2);
        assert_eq!(d.categories, vec!["Detektivky", "Povídky"]);
        assert_eq!(
            d.download_links,
            vec!["/biblio/catalog/34113/items/28323/MP9786-CD1.zip", "/biblio/catalog/34113/items/28323/MP9786-CD2.zip"]
        );
        assert!(d.links_guessed);
        assert!(!d.marked_read);
    }

    #[test]
    fn detail_real_links() {
        let html = r#"<h1><a id="main-heading">X</a></h1><section id="MP1" class="section section-level-2"><h2>MP3: MP1</h2>
        <div class="download-links"><a href="/biblio/catalog/1/items/2/MP1-CD1.zip">CD1</a></div></section>
        <div class="tags">Přečteno [ 2 ]</div>"#;
        let d = parse_detail(1, html);
        assert_eq!(d.download_links, vec!["/biblio/catalog/1/items/2/MP1-CD1.zip"]);
        assert_eq!(d.carriers, 1);
        assert!(d.marked_read);
    }
}
