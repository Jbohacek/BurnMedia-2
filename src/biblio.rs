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
use std::sync::Arc;
use std::time::Duration;

use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};

pub const BASE: &str = "https://biblio.oui.technology";

/// RSS kanál „Nové tituly“ (veřejný, nevyžaduje přihlášení).
pub const FEED_URL: &str = "https://biblio.oui.technology/biblio/catalog-feed/recent-items.cs.rss";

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
    /// Značky přiřazené této knize na účtě přihlášeného uživatele.
    #[serde(default)]
    pub tags: Vec<Tag>,
    /// Všechny značky, které uživatel na účtě má (z nich si vybírá).
    #[serde(default)]
    pub user_tags: Vec<Tag>,
}

/// Značka uživatele v Biblio („Moje značky“).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Tag {
    pub id: u32,
    pub name: String,
}

/// Značka, kterou web používá pro „už přečteno“.
pub const READ_TAG: &str = "přečteno";

impl BookDetail {
    pub fn url(&self) -> String {
        format!("{BASE}/biblio/catalog/{}", self.id)
    }
}

pub struct Biblio {
    client: reqwest::blocking::Client,
    cookies: Arc<reqwest::cookie::Jar>,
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
        let cookies = Arc::new(reqwest::cookie::Jar::default());
        let client = reqwest::blocking::Client::builder()
            .cookie_provider(cookies.clone())
            .user_agent(concat!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) BurnMedia/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(20))
            .timeout(None)
            .build()
            .expect("HTTP klient");
        Biblio { client, cookies, logged_in: AtomicBool::new(false) }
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

    /// Stáhne stránku tak, jak je: vrátí adresu po přesměrování, stav HTTP a HTML.
    pub fn fetch_page(&self, url: &str) -> Result<(String, u16, String), String> {
        let resp = self
            .client
            .get(url)
            .timeout(Duration::from_secs(60))
            .send()
            .map_err(|e| format!("Nelze se připojit k webu Biblio: {e}"))?;
        let final_url = resp.url().to_string();
        let status = resp.status().as_u16();
        let html = resp.text().map_err(|e| format!("Chyba při čtení odpovědi: {e}"))?;
        Ok((final_url, status, html))
    }

    /// Hodnoty cookies, které klient pro web Biblio drží (kvůli anonymizaci vzorků).
    pub fn cookie_values(&self) -> Vec<String> {
        use reqwest::cookie::CookieStore;
        let Some(header) = BASE.parse().ok().and_then(|u| self.cookies.cookies(&u)) else { return Vec::new() };
        let header = header.to_str().unwrap_or_default();
        header.split(';').filter_map(|c| c.split_once('=')).map(|(_, v)| v.trim().to_string()).filter(|v| !v.is_empty()).collect()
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

    /// Nové tituly z RSS kanálu (jen audioknihy MP3, od nejnovější).
    pub fn feed(&self) -> Result<Vec<BookRow>, String> {
        let xml = self.get_text(FEED_URL)?;
        parse_feed(&xml)
    }

    /// Surové HTML detailu knihy (pro diagnostiku `--test-web`).
    pub fn detail_html(&self, id: u32) -> Result<String, String> {
        self.get_text(&format!("{BASE}/biblio/catalog/{id}"))
    }

    pub fn detail(&self, id: u32) -> Result<BookDetail, String> {
        let html = self.detail_html(id)?;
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

    /// Přiřadí knize značku (`add = true`) nebo ji odebere. Vrací ID všech značek knihy po změně.
    pub fn set_tag(&self, book_id: u32, tag_id: u32, add: bool) -> Result<Vec<u32>, String> {
        if !self.is_logged_in() {
            return Err("Značky jde měnit jen po přihlášení – zadejte údaje v Nastavení.".into());
        }
        let form = tag_form(if add { "add_tag" } else { "remove_tag" }, tag_id);
        let resp = self
            .client
            .post(format!("{BASE}/biblio/catalog/{book_id}"))
            .header("X-Requested-With", "XMLHttpRequest")
            .form(&form)
            .timeout(Duration::from_secs(60))
            .send()
            .map_err(|e| format!("Nelze se připojit k webu Biblio: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("Web Biblio vrátil chybu {}", resp.status()));
        }
        let body = resp.text().map_err(|e| format!("Chyba při čtení odpovědi: {e}"))?;
        parse_tag_response(&body)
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

/// Převede RSS kanál „Nové tituly“ na seznam knih.
///
/// Kanál má jednu položku na každý formát knihy (MP3, Braille, digitalizovaný text…),
/// takže se ponechají jen MP3 a duplicitní ID se vyřadí. Pořadí (nejnovější první) zůstává.
pub fn parse_feed(xml: &str) -> Result<Vec<BookRow>, String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| format!("RSS kanál nelze přečíst: {e}"))?;
    let text_of_child = |item: roxmltree::Node, tag: &str| -> String {
        item.children()
            .find(|n| n.has_tag_name(tag))
            .and_then(|n| n.text())
            .map(|t| t.trim().to_string())
            .unwrap_or_default()
    };
    let mut rows: Vec<BookRow> = Vec::new();
    for item in doc.descendants().filter(|n| n.has_tag_name("item")) {
        let raw_title = text_of_child(item, "title");
        let Some((title_part, format)) = split_format_suffix(&raw_title) else { continue };
        if !format.eq_ignore_ascii_case("MP3") {
            continue;
        }
        let link = text_of_child(item, "link");
        let guid = text_of_child(item, "guid");
        let Some(id) = book_id_from_href(&link).or_else(|| book_id_from_href(&guid)) else { continue };
        if rows.iter().any(|r| r.id == id) {
            continue;
        }
        let (author, title) = split_author_title(title_part);
        rows.push(BookRow { id, title, author, since: rfc2822_to_cz(&text_of_child(item, "pubDate")) });
    }
    Ok(rows)
}

/// „… název (MP9668: MP3)“ → („… název“, „MP3“).
fn split_format_suffix(title: &str) -> Option<(&str, &str)> {
    let t = title.trim_end();
    let open = t.rfind('(')?;
    let inner = t[open + 1..].strip_suffix(')')?;
    let (_code, format) = inner.split_once(": ")?;
    Some((t[..open].trim_end(), format.trim()))
}

/// „ČEŠKA, Stanislav: Případ : Podtitul“ → („Češka Stanislav“, „Případ : Podtitul“).
/// Oddělovač autora je první „: “, před kterým není mezera (podtituly mají „ : “).
fn split_author_title(s: &str) -> (String, String) {
    let bytes = s.as_bytes();
    let mut from = 0;
    while let Some(pos) = s[from..].find(": ") {
        let at = from + pos;
        let before_is_space = at > 0 && bytes[at - 1] == b' ';
        let candidate = &s[..at];
        // Autor má čárku („PŘÍJMENÍ, Jméno“) nebo je celý velkými písmeny; jinak je „: “ součást názvu.
        let looks_like_author = candidate.contains(',') || !candidate.chars().any(char::is_lowercase);
        if !before_is_space && looks_like_author && !candidate.trim().is_empty() {
            return (normalize_authors(candidate), s[at + 2..].trim().to_string());
        }
        from = at + 2;
    }
    (String::new(), s.trim().to_string())
}

/// „HONZÁK, Radkin - MANDAUSOVÁ, Klára“ → „Honzák Radkin, Mandausová Klára“ (stejný tvar jako v katalogu).
fn normalize_authors(raw: &str) -> String {
    raw.split(" - ")
        .map(|person| {
            let person = person.trim();
            match person.split_once(',') {
                Some((surname, first)) => format!("{} {}", title_case(surname.trim()), first.trim()).trim().to_string(),
                None => title_case(person),
            }
        })
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

/// „KELEOVÁ-VASILKOVÁ“ → „Keleová-Vasilková“ (jen když je text celý velkými písmeny).
fn title_case(s: &str) -> String {
    if s.chars().any(char::is_lowercase) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut start = true;
    for c in s.chars() {
        if start {
            out.extend(c.to_uppercase());
        } else {
            out.extend(c.to_lowercase());
        }
        start = matches!(c, ' ' | '-' | '\'');
    }
    out
}

/// „Thu, 03 Dec 2026 09:57:01 GMT“ → „03. 12. 2026“ (stejně jako sloupec „V katalogu od“).
fn rfc2822_to_cz(s: &str) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let parts: Vec<&str> = s.split_whitespace().collect();
    // [„Thu,“, „03“, „Dec“, „2026“, „09:57:01“, „GMT“]
    let (Some(day), Some(mon), Some(year)) = (parts.get(1), parts.get(2), parts.get(3)) else { return String::new() };
    match MONTHS.iter().position(|m| m.eq_ignore_ascii_case(mon)) {
        Some(i) => format!("{:0>2}. {}. {}", day, i + 1, year),
        None => String::new(),
    }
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

    if let Some((assigned, user)) = parse_tag_control(html) {
        d.tags = user.iter().filter(|t| assigned.contains(&t.id)).cloned().collect();
        d.user_tags = user;
    }
    // Přečteno = přiřazená značka „přečteno“; pro starší podobu webu zůstává i původní heuristika
    // (značka „[n]“ v štítcích).
    let tags = root.select(&sel(".tags")).next().map(text_of);
    let scope = tags.as_deref().unwrap_or(html);
    d.marked_read = d.tags.iter().any(|t| t.name.trim().to_lowercase() == READ_TAG) || has_bracket_number(scope);
    d
}

/// Z volání `new biblio.TagControl(id, katalog, tagged, [přiřazená ID], [[ID, "název"]…])`
/// v HTML vybere ID přiřazených značek a všechny značky uživatele.
pub fn parse_tag_control(html: &str) -> Option<(Vec<u32>, Vec<Tag>)> {
    const CALL: &str = "biblio.TagControl(";
    let start = html.find(CALL)? + CALL.len();
    let rest = &html[start..];
    // Argumenty končí první závorkou „)“ mimo řetězec.
    let mut in_str = false;
    let mut escaped = false;
    let mut end = None;
    for (i, c) in rest.char_indices() {
        if in_str {
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => in_str = false,
                _ => {}
            }
        } else if c == '"' {
            in_str = true;
        } else if c == ')' {
            end = Some(i);
            break;
        }
    }
    let args: Vec<serde_json::Value> = serde_json::from_str(&format!("[{}]", &rest[..end?])).ok()?;
    let assigned = args.get(3)?.as_array()?.iter().filter_map(|v| v.as_u64()).map(|v| v as u32).collect();
    let user = args
        .get(4)?
        .as_array()?
        .iter()
        .filter_map(|v| {
            let p = v.as_array()?;
            Some(Tag { id: p.first()?.as_u64()? as u32, name: p.get(1)?.as_str()?.to_string() })
        })
        .collect();
    Some((assigned, user))
}

/// Pole formuláře pro přiřazení / odebrání značky (`action` = „add_tag“ nebo „remove_tag“).
pub fn tag_form(action: &str, tag_id: u32) -> [(&'static str, String); 2] {
    [("action", action.to_string()), ("tag_id", tag_id.to_string())]
}

/// Odpověď webu na přiřazení / odebrání: `{"result":"ok","tags":[ID…]}` → ID značek knihy.
pub fn parse_tag_response(body: &str) -> Result<Vec<u32>, String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|_| "Web Biblio vrátil nečekanou odpověď (nejste odhlášeni?).".to_string())?;
    if v["result"] != "ok" {
        return Err("Web Biblio značku nepřijal.".into());
    }
    Ok(v["tags"].as_array().map(|a| a.iter().filter_map(|x| x.as_u64()).map(|x| x as u32).collect()).unwrap_or_default())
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

    const FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0"><channel><title>Biblio - Nové tituly</title><link>https://biblio.oui.technology</link>
<item><title>ČEŠKA, Stanislav: Případ forchheimského rádce : Zločiny na Velké Moravě (MP9668: MP3)</title>
<guid>https://biblio.oui.technology/biblio/catalog/34170</guid><link>https://biblio.oui.technology/biblio/catalog/34170</link>
<description>Anotace.</description><pubDate>Thu, 03 Dec 2026 09:57:01 GMT</pubDate></item>
<item><title>STRNAD, Tereza: Cesta do Lumpárie (P3103: Braille)</title>
<guid>https://biblio.oui.technology/biblio/catalog/34174</guid><link>https://biblio.oui.technology/biblio/catalog/34174</link>
<pubDate>Thu, 03 Dec 2026 09:57:01 GMT</pubDate></item>
<item><title>STRNAD, Tereza: Cesta do Lumpárie (MP10001: MP3)</title>
<guid>https://biblio.oui.technology/biblio/catalog/34174</guid><link>https://biblio.oui.technology/biblio/catalog/34174</link>
<pubDate>Thu, 03 Dec 2026 09:57:01 GMT</pubDate></item>
<item><title>STRNAD, Tereza: Cesta do Lumpárie (D1318: Digitalizovaný text)</title>
<guid>https://biblio.oui.technology/biblio/catalog/34174</guid><link>https://biblio.oui.technology/biblio/catalog/34174</link>
<pubDate>Thu, 03 Dec 2026 09:57:01 GMT</pubDate></item>
<item><title>HONZÁK, Radkin - MANDAUSOVÁ, Klára: Princezna &amp; psychopat : Jak poznat tyrana (MP9619: MP3)</title>
<guid>https://biblio.oui.technology/biblio/catalog/33900</guid><link>https://biblio.oui.technology/biblio/catalog/33900</link>
<pubDate>Mon, 9 Nov 2026 08:00:00 GMT</pubDate></item>
<item><title>KELEOVÁ-VASILKOVÁ,Táňa: Zkoušky (MP10132: MP3)</title>
<guid>https://biblio.oui.technology/biblio/catalog/33800</guid><link>https://biblio.oui.technology/biblio/catalog/33800</link>
<pubDate>Sun, 01 Nov 2026 08:00:00 GMT</pubDate></item>
<item><title>Země skrytých úsměvů (MP10123: MP3)</title>
<guid>https://biblio.oui.technology/biblio/catalog/33700</guid><link>https://biblio.oui.technology/biblio/catalog/33700</link>
<pubDate>Sat, 31 Oct 2026 08:00:00 GMT</pubDate></item>
<item><title>Bez frází 2 : Životní příběhy sportovců (MP9875: MP3)</title>
<guid>https://biblio.oui.technology/biblio/catalog/33600</guid><link>https://biblio.oui.technology/biblio/catalog/33600</link>
<pubDate>Fri, 30 Oct 2026 08:00:00 GMT</pubDate></item>
<item><title>Rozbitá položka bez odkazu (MP1: MP3)</title><pubDate>Fri, 30 Oct 2026 08:00:00 GMT</pubDate></item>
</channel></rss>"#;

    /// RSS kanál „Nové tituly“: jen MP3, bez duplicit, jména ve tvaru jako v katalogu.
    #[test]
    fn feed_parsing() {
        let rows = parse_feed(FEED).unwrap();
        let ids: Vec<u32> = rows.iter().map(|r| r.id).collect();
        // Braille a digitalizovaný text se vynechají, ID 34174 je jen jednou, položka bez odkazu padne.
        assert_eq!(ids, vec![34170, 34174, 33900, 33800, 33700, 33600]);

        assert_eq!(rows[0].title, "Případ forchheimského rádce : Zločiny na Velké Moravě");
        assert_eq!(rows[0].author, "Češka Stanislav");
        assert_eq!(rows[0].since, "03. 12. 2026");

        // Dva autoři, „&amp;“ se dekóduje, podtitul „ : “ zůstává v názvu.
        assert_eq!(rows[2].author, "Honzák Radkin, Mandausová Klára");
        assert_eq!(rows[2].title, "Princezna & psychopat : Jak poznat tyrana");
        assert_eq!(rows[2].since, "09. 11. 2026");

        // Dvojité příjmení a chybějící mezera za čárkou.
        assert_eq!(rows[3].author, "Keleová-Vasilková Táňa");
        assert_eq!(rows[3].title, "Zkoušky");

        // Bez autora a se „ : “ v názvu – nic se nesmí uříznout.
        assert_eq!(rows[4].author, "");
        assert_eq!(rows[4].title, "Země skrytých úsměvů");
        assert_eq!(rows[5].author, "");
        assert_eq!(rows[5].title, "Bez frází 2 : Životní příběhy sportovců");
    }

    #[test]
    fn feed_garbage_is_error() {
        assert!(parse_feed("<html><body>Nejde to").is_err());
        assert!(parse_feed("").is_err());
        // Platné XML bez položek není chyba, jen prázdný seznam.
        assert!(parse_feed("<rss><channel></channel></rss>").unwrap().is_empty());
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
    fn tag_control_from_fixture() {
        let html = include_str!("../tests/fixtures/biblio/01-detail-znacky.html");
        let d = parse_detail(5, html);
        assert_eq!(d.user_tags.len(), 2);
        assert_eq!(d.user_tags[1].name, "oblíbené \"A\"");
        assert_eq!(d.tags, vec![Tag { id: 46, name: "přečteno".into() }]);
        assert!(d.marked_read);
    }

    #[test]
    fn tag_control_none_and_unassigned() {
        let d = parse_detail(1, "<h1 id=\"main-heading\">X</h1>");
        assert!(d.tags.is_empty() && d.user_tags.is_empty() && !d.marked_read);
        let html = r#"<script>new biblio.TagControl("a", "/biblio/catalog", "/biblio/tagged-catalog", [], [[46, "přečteno"], [47, "b)c"]])</script>"#;
        let (assigned, user) = parse_tag_control(html).unwrap();
        assert!(assigned.is_empty());
        assert_eq!(user[1], Tag { id: 47, name: "b)c".into() });
        assert!(!parse_detail(1, html).marked_read);
        // Bez definovaných značek.
        let (a, u) = parse_tag_control(r#"new biblio.TagControl("a", "/c", "/t", [], [])"#).unwrap();
        assert!(a.is_empty() && u.is_empty());
    }

    #[test]
    fn tag_form_and_response() {
        let f = tag_form("add_tag", 46);
        assert_eq!(f[0], ("action", "add_tag".to_string()));
        assert_eq!(f[1], ("tag_id", "46".to_string()));
        assert_eq!(parse_tag_response(r#"{"result":"ok","tags":[46,47]}"#), Ok(vec![46, 47]));
        assert!(parse_tag_response(r#"{"result":"error","tags":[]}"#).is_err());
        assert!(parse_tag_response("<html>Přihlášení</html>").is_err());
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
