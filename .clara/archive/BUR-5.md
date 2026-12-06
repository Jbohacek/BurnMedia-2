---
id: BUR-5
title: "Knihovna: evidence stažených vydání novin"
type: story
status: todo
priority: p2
points: 3
assignee: agent:claude
labels: [camelot, wontfix]
epic: BUR-1
depends_on: [BUR-2]
rank: i00x
model: sonnet
effort: medium
created: 2026-12-05T23:28:50Z
updated: 2026-12-06T00:34:46Z
---

Do knihovny přibude evidence stažených vydání novin a časopisů vedle knih. Starý `library.json` se musí načíst beze změny.

**Soubory:** jen `src/library.rs`.

## Acceptance criteria

- [ ] library.json získá seznam stažených vydání (titul, datum vydání, druh: celé vydání nebo svodka, cesta, velikost, datum stažení); starý library.json bez něj se načte beze změny (test).
- [ ] Soubory se ukládají do `Noviny\<Titul>\<datum>-<druh>.epub` ve složce knihovny a názvy projdou přes sanitize.
- [ ] Opětovné stažení téhož vydání a druhu nahradí starý záznam i soubor, nevznikne duplicita.
- [ ] Smazání vydání smaže soubor i záznam a nikdy nic mimo složku knihovny (test).
- [ ] Funkce „je vydání už staženo“ pro obrazovku.
- [ ] Pracuje jen v src/library.rs. cargo test projde. Verze v Cargo.toml a CHANGELOG.md se nemění.
