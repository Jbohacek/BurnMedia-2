---
id: BUR-3
title: Parsery Camelotu nad vzorky stránek
type: story
status: in_progress
priority: p1
points: 3
assignee: agent:antigravity
labels: [camelot, wontfix]
epic: BUR-1
depends_on: [BUR-2]
rank: i00h
created: 2026-12-05T23:28:49Z
updated: 2026-12-06T00:34:45Z
started: 2026-12-06T00:20:02Z
---

Čisté funkce, které z HTML Camelotu vytáhnou tituly, vydání, články, rubriky a jiná vydání. Žádná síť, žádné UI. Vstupem jsou vzorky v `tests/fixtures/camelot/` (výstup úkolu BUR-2, zkontrolovaný člověkem). Veřejný seznam /camelot je k dispozici hned.

**Soubory:** jen `src/camelot.rs`. Do `biblio.rs`, `library.rs` ani `app.rs` nesahat; potřebuješ-li změnu jinde, napiš komentář k úkolu.

Když vzorky v repozitáři ještě nejsou, pracuj jen na seznamu titulů a zbytek vrať s poznámkou, co chybí.

## Acceptance criteria

- [ ] parse_titles(html) vrátí z úvodní stránky Camelotu všechny tituly (název a číslo z adresy) bez duplicit a v pořadí stránky; test ověří aspoň 30 titulů včetně „Deník N“ a „Computer“.
- [ ] parse_issue(html) vrátí datum vydání a odkazy „Celé vydání (EPUB)“ a „Svodka (EPUB)“, pokud na stránce jsou.
- [ ] parse_articles(html) vrátí řádky tabulky Články: název, stranu a rubriku.
- [ ] parse_sections(html) vrátí rubriky s počtem článků a parse_other_issues(html) datum a odkaz každého jiného vydání.
- [ ] Datum ve tvaru „26. 11. 2026“ i „24. 09. 2026“ se převede na jednotný tvar.
- [ ] Změněný nebo chybějící prvek stránky vrátí chybu s popisem, nikdy panic; testy s rozbitým HTML.
- [ ] Pracuje jen v src/camelot.rs. cargo test projde. Verze v Cargo.toml a CHANGELOG.md se nemění.
