---
id: BUR-7
title: Camelot v diagnostice --test-web
type: story
status: todo
priority: p3
points: 2
assignee: agent:antigravity
labels: [camelot, wontfix]
epic: BUR-1
depends_on: [BUR-3, BUR-4]
rank: i01d
created: 2026-12-05T23:28:59Z
updated: 2026-12-06T00:34:47Z
---

Rozšíření diagnostického příkazu o kontrolu Camelotu, aby šlo po další změně webu rychle poznat, co se rozbilo.

**Soubory:** jen `src/cli.rs`.

## Acceptance criteria

- [ ] Příkaz --test-web ověří, že veřejný seznam /camelot má aspoň 30 titulů, a vypíše [OK] nebo [CHYBA].
- [ ] S uloženým přihlášením otevře první titul, ověří, že našel datum vydání a odkaz na EPUB, a stažení prvního bajtu EPUB vrátí HTTP 200 nebo 206; celý soubor se nestahuje.
- [ ] Bez uloženého přihlášení se tato část přeskočí s vysvětlením, není to chyba.
- [ ] Výstup nikdy neobsahuje jméno uživatele, cookies ani podepsané adresy (sig=); adresy se zkrátí na hostitele.
- [ ] Pracuje jen v src/cli.rs. cargo test projde. Verze v Cargo.toml a CHANGELOG.md se nemění.
