---
id: BUR-4
title: "Síť: stažení stránek Camelotu a souboru EPUB"
type: story
status: todo
priority: p2
points: 3
assignee: agent:claude
labels: [camelot]
epic: BUR-1
depends_on: [BUR-2]
rank: i00p
model: sonnet
effort: medium
created: 2026-12-05T23:28:49Z
updated: 2026-12-05T23:46:42Z
---

Funkce pro komunikaci s Camelotem, bez parsování a bez obrazovky. Využij stávající `download()` pro audioknihy a jeho znovupřihlášení při HTTP 401.

**Soubory:** jen `src/biblio.rs`.

## Acceptance criteria

- [ ] Biblio::camelot_get(cesta) vrátí HTML veřejného seznamu /camelot i přihlášených stránek; bez přihlášení vrátí srozumitelnou chybu „vyžaduje přihlášení“ (HTTP 401), ne obecnou.
- [ ] Biblio::camelot_download(odkaz, cíl, zrušení, průběh) stáhne EPUB jako audioknihy (dočasný .part, kontrola velikosti, zrušení, průběh) a při 401 se jednou přihlásí znovu.
- [ ] Stažený soubor musí být EPUB (ZIP se souborem mimetype); stránku s přihlášením místo souboru odmítne s chybou.
- [ ] Testy pokrývají rozpoznání EPUB a chybové stavy bez nutnosti sítě.
- [ ] Pracuje jen v src/biblio.rs. cargo test projde. Verze v Cargo.toml a CHANGELOG.md se nemění.
