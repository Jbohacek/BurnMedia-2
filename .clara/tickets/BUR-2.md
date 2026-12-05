---
id: BUR-2
title: "Zjistit stavbu Camelotu: příkaz --dump-camelot a anonymizované vzorky"
type: story
status: todo
priority: p1
points: 3
assignee: agent:claude
labels: [camelot]
epic: BUR-1
rank: i009
model: opus
effort: high
created: 2026-12-05T23:28:49Z
updated: 2026-12-05T23:46:42Z
---

Camelot vyžaduje přihlášení, takže jeho stránky neznáme. Tento úkol napíše pomůcku `--dump-camelot`, kterou **spustí člověk** na přihlášeném počítači a která uloží anonymizované HTML vzorky. Podle nich pak vzniknou parsery. Agent příkaz píše a zkouší jen na vyrobených stránkách, nikdy s účtem uživatele.

**Soubory:** `src/cli.rs`, `src/biblio.rs` (jen malá pomocná funkce pro stažení HTML), nový `src/camelot.rs` (jen typy) a řádek `mod camelot;` v `src/main.rs`, `tests/fixtures/camelot/README.md`.

**Otázky, na které vzorky musí odpovědět:** vede `/camelot/<číslo>` na stálý titul, nebo na jeho nejnovější vydání? Jsou záložky Články, Rubriky a Jiná vydání samostatné adresy, nebo součást jedné stránky?

## Acceptance criteria

- [ ] Příkaz `burnmedia.exe --dump-camelot SLOŽKA` načte s přihlášením z Nastavení veřejný seznam /camelot, jeden titul, jeho aktuální vydání a záložky Články, Rubriky a Jiná vydání a uloží je jako HTML soubory do SLOŽKY.
- [ ] Před uložením se z každého souboru odstraní jméno přihlášeného uživatele, e-maily, cookies a podepsané adresy (parametry sig, se, sv, uid). Anonymizace je samostatná funkce s testem na vyrobeném vstupu.
- [ ] Příkaz vypíše souhrn: zda adresa /camelot/<číslo> vede na stálý titul, nebo na nejnovější vydání, a které záložky jsou samostatné adresy.
- [ ] Příkaz nestahuje soubory EPUB ani texty článků a nic neukládá mimo SLOŽKU, odkazy na EPUB jen vypíše.
- [ ] Vznikne src/camelot.rs jen s datovými typy (titul, vydání, rubrika, článek) a řádek mod camelot; bez parserů.
- [ ] tests/fixtures/camelot/README.md popisuje, jak výstup před commitem zkontrolovat (hledat jméno, sig=, @) a že soubory EPUB do repozitáře nepatří.
- [ ] cargo test projde. Verze v Cargo.toml a CHANGELOG.md se nemění.
