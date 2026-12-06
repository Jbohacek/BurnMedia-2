---
title: "BUR-10: Potřeba přidat release .exe build na master"
type: conversation
ticket: BUR-10
by: "agent:antigravity"
started: "2026-12-05T23:58:01Z"
ended: "2026-12-06T00:15:12Z"
tags: [conversation]
---
# BUR-10: Potřeba přidat release .exe build na master

The chat on [[BUR-10]] by [[agents/antigravity|antigravity]]. Clara wrote this when the work was handed in; add what the summary leaves out.

## Round 1, 2026-12-06

### What was done

Přidáno GitHub Actions workflow .github/workflows/release.yml pro testy, release build burnmedia.exe (včetně SHA-256) a automatické vytvoření/aktualizaci GitHub Release při pushi na main podle verze v Cargo.toml a poznámek z CHANGELOG.md. Ověřeno lokálním cargo build --release --locked, smoke testem burnmedia.exe --version a clara verify BUR-10.

### Files

- `.github/workflows/release.yml`

### Handed in

On commit `a95a18009fd9`, branch `clara/BUR-10-potreba-pridat-release-exe-build-na-mast`, pull request 2, with the board’s checks passed.

### Acceptance criteria

- [x] Na githubu bude pipeline a realease .exe verze proramu
