---
title: "BUR-2: Zjistit stavbu Camelotu: příkaz --dump-camelot a anonymizované vzorky"
type: conversation
ticket: BUR-2
by: "agent:claude"
started: "2026-12-05T23:48:52Z"
ended: "2026-12-06T00:03:38Z"
tags: [conversation]
---
# BUR-2: Zjistit stavbu Camelotu: příkaz --dump-camelot a anonymizované vzorky

The chat on [[BUR-2]] by [[agents/claude|claude]], part of [[BUR-1]]. Clara wrote this when the work was handed in; add what the summary leaves out.

## Round 1, 2026-12-06

### What was done

Added `burnmedia.exe --dump-camelot SLOŽKA [JMÉNO...]` (src/cli.rs). It logs in with the account from Nastavení and saves the /camelot list, one title, its current issue and the Články, Rubriky and Jiná vydání tabs (if they are separate addresses) as anonymized HTML into SLOŽKA only. It prints a summary answering both open questions plus the raw addresses, and lists EPUB links without downloading them; it never fetches EPUBs or articles. anonymize() removes the login e-mail, the given names, all e-mails (including the &#64; and %40 forms), cookie values and the sig/se/sv/uid parameters. src/biblio.rs gets a shared cookie jar (approved by the person) plus fetch_page() and cookie_values(); src/camelot.rs holds the types only; tests/fixtures/camelot/README.md describes the pre-commit check. Testing: 12 new unit tests on made-up HTML; clara verify BUR-2 passed on 54f32c6. The command was NOT run against a real account: the person runs it and commits the checked samples (the input for BUR-3).

### Files

- `src/biblio.rs`
- `src/camelot.rs`
- `src/cli.rs`
- `src/main.rs`
- `tests/fixtures/camelot/README.md`

### Handed in

On commit `54f32c6f4757`, branch `clara/BUR-2-zjistit-stavbu-camelotu-prikaz-dump-came`, pull request https://github.com/Jbohacek/BurnMedia-2/pull/1, with the board’s checks passed.

### Acceptance criteria

- [x] Příkaz `burnmedia.exe --dump-camelot SLOŽKA` načte s přihlášením z Nastavení veřejný seznam /camelot, jeden titul, jeho aktuální vydání a záložky Články, Rubriky a Jiná vydání a uloží je jako HTML soubory do SLOŽKY.
- [x] Před uložením se z každého souboru odstraní jméno přihlášeného uživatele, e-maily, cookies a podepsané adresy (parametry sig, se, sv, uid). Anonymizace je samostatná funkce s testem na vyrobeném vstupu.
- [x] Příkaz vypíše souhrn: zda adresa /camelot/<číslo> vede na stálý titul, nebo na nejnovější vydání, a které záložky jsou samostatné adresy.
- [x] Příkaz nestahuje soubory EPUB ani texty článků a nic neukládá mimo SLOŽKU, odkazy na EPUB jen vypíše.
- [x] Vznikne src/camelot.rs jen s datovými typy (titul, vydání, rubrika, článek) a řádek mod camelot; bez parserů.
- [x] tests/fixtures/camelot/README.md popisuje, jak výstup před commitem zkontrolovat (hledat jméno, sig=, @) a že soubory EPUB do repozitáře nepatří.
- [x] cargo test projde. Verze v Cargo.toml a CHANGELOG.md se nemění.
