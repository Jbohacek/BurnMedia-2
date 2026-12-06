---
id: BUR-9
title: Vydání verze 2.4.0 s Camelotem
type: story
status: todo
priority: p2
points: 2
assignee: agent:claude
labels: [camelot, wontfix]
epic: BUR-1
depends_on: [BUR-6, BUR-7]
rank: i01t
model: sonnet
effort: medium
created: 2026-12-05T23:28:59Z
updated: 2026-12-06T00:34:48Z
---

Zavěrečný úkol epiku: verze, changelog a návod. Jen tady se mění verze, aby se paralelní větve nepraly.

**Soubory:** `Cargo.toml`, `CHANGELOG.md`, `docs/NAVOD.md`.

## Acceptance criteria

- [ ] Verze v Cargo.toml je 2.4.0 a CHANGELOG.md má záznam s datem a popisem Camelotu.
- [ ] docs/NAVOD.md má sekci Noviny a časopisy (Camelot) včetně toho, že stahování vyžaduje přihlášení.
- [ ] cargo test a cargo clippy projdou bez varování, release exe se sestaví.
- [ ] V změněných souborech ani v .clara/ není jméno přihlášeného uživatele, e-mail, sig= ani heslo (kontrola grepem).
- [ ] Commity do main a push dělá člověk.
