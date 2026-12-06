---
id: BUR-6
title: "Obrazovka: záložka Noviny na Hledat a stáhnout"
type: story
status: todo
priority: p2
points: 5
assignee: agent:claude
labels: [camelot, wontfix]
epic: BUR-1
depends_on: [BUR-3, BUR-4, BUR-5]
rank: i015
model: opus
effort: high
created: 2026-12-05T23:28:50Z
updated: 2026-12-06T00:34:47Z
---

Uživatelská část Camelotu. Třetí záložka na obrazovce Hledat a stáhnout, vedle Katalog a Novinky, takže velké obrazovky zůstanou tři.

**Soubory:** `src/app.rs`, `src/theme.rs` jen když je to nezbytné.

## Acceptance criteria

- [ ] Na obrazovce Hledat a stáhnout je třetí záložka „Noviny“ vedle Katalog a Novinky; počet velkých obrazovek zůstává tři.
- [ ] Záložka ukáže seznam titulů Camelotu s filtrem podle názvu; titul má štítek „Staženo“, má-li stažené vydání.
- [ ] Po výběru titulu vpravo je vidět aktuální vydání, tlačítka „Stáhnout celé vydání (EPUB)“ a „Stáhnout svodku (EPUB)“ a záložky Články, Rubriky a Jiná vydání (jen ke čtení); výběr jiného vydání načte jeho stránku.
- [ ] Stahování ukazuje průběh a jde zrušit; hotové vydání má stav „Staženo“ a jde otevřít jeho složka.
- [ ] Bez přihlášení v Nastavení ukáže srozumitelnou výzvu a vede do Nastavení; chyba sítě nesmaže už načtený seznam.
- [ ] Vše běží na pozadí (UI nezamrzá), tlačítka s bílým textem splňují kontrast WCAG AA. Snímek obrazovky v komentáři nesmí obsahovat jméno přihlášeného uživatele.
- [ ] cargo test projde. Verze v Cargo.toml a CHANGELOG.md se nemění.
