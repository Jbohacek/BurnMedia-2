# BurnMedia – audioknihy z Biblio na CD

Windows aplikace (Rust, jeden `.exe` bez instalace), která najde audioknihu v katalogu Biblio (biblio.oui.technology, knihovna pro nevidomé), stáhne ji a vypálí na CD, aby šla poslechnout v obyčejném CD přehrávači. Vznikla pro nevidomou babičku a pro toho, kdo jí disky připravuje. Nahrazuje ruční postup stáhnout → rozbalit → spojit → přetáhnout do cizího vypalovacího programu.

## Co musí umět

- Hledat a stahovat knihy z Biblio (katalog i RSS „Novinky“), po CD, s průběhem.
- Pamatovat si, které knihy a která CD už jsou vypálená.
- Vypálit CD přímo z aplikace přes Windows IMAPI2, i na dvou mechanikách najednou. MP3 jsou v kořeni disku a disk se uzavře.
- U knih s více CD vyzvat k vložení dalšího disku a pokračovat sama.

## Pravidla

- Jen Windows, čeština, velké a kontrastní ovládání (WCAG AA). Co nejméně vstupu od uživatele.
- Repozitář je veřejný: žádná hesla, klíče, tokeny ani osobní data, nikam. Heslo k Biblio je v nastavení šifrované přes DPAPI.
- Web Biblio se může kdykoli změnit bez varování (naposled v prosinci 2026). Po změně opravit parser a ověřit příkazem `burnmedia.exe --test-web`.
- Na vývojovém počítači není vypalovačka, takže vypalování nejde ověřit naostro. Pro obrazovku slouží simulace (`BURNMEDIA_DEMO=1`, jen ladicí build). Vypalovací kód měnit opatrně, ostrý test dělá člověk.
- Každá změna: `cargo test` projde. Verzi v `Cargo.toml` a záznam v `CHANGELOG.md` zvedá jen úkol, který dělá vydání; ostatní úkoly je nemění, aby se souběžné větve nepraly. Agent commituje jen na své větvi v pracovním stromu Clary a nikdy nepushuje do `main`. Práce se do `main` dostane přes review a pull request, merge dělá člověk.
