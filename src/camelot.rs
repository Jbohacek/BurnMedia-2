//! Camelot – noviny a časopisy z Biblio (https://biblio.oui.technology/camelot).
//!
//! Zatím jen datové typy. Parsery vzniknou podle vzorků stránek
//! v `tests/fixtures/camelot/` (příkaz `--dump-camelot`).

// Typy zatím nikdo nepoužívá; povolení zmizí s parsery a obrazovkou Noviny.
#![allow(dead_code)]

/// Titul (noviny nebo časopis), např. „Deník N“.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Title {
    /// Číslo z adresy `/camelot/<číslo>`.
    pub id: u32,
    pub name: String,
}

/// Jedno vydání titulu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub title_id: u32,
    /// Datum vydání v jednotném tvaru (RRRR-MM-DD).
    pub date: String,
    /// Adresa stránky vydání.
    pub url: String,
    /// Odkaz „Celé vydání (EPUB)“, pokud na stránce je.
    pub full_epub: Option<String>,
    /// Odkaz „Svodka (EPUB)“, pokud na stránce je.
    pub summary_epub: Option<String>,
}

/// Rubrika vydání s počtem článků.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub article_count: u32,
}

/// Řádek tabulky Články (jen popis, ne text článku).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Article {
    pub title: String,
    pub page: Option<u32>,
    pub section: String,
}
