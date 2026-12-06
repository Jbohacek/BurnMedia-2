---
id: BUR-10
title: Potřeba přidat release .exe build na master
type: task
status: done
priority: p3
assignee: agent:antigravity
rank: i00d
branch: clara/BUR-10-potreba-pridat-release-exe-build-na-mast
pr: "2"
created: 2026-12-05T23:55:25Z
updated: 2026-12-06T00:19:27Z
started: 2026-12-05T23:58:01Z
completed: 2026-12-06T00:19:27Z
---

Chci aby se buildoval build s .exe aby si to uživatelé mohli z gitubu stáhnout. Build se bude stavět přes pipeline na gituhubu.

## Acceptance criteria

- [x] Na githubu bude pipeline a realease .exe verze proramu

## Handoff

Přidáno workflow .github/workflows/release.yml pro testy, release build burnmedia.exe a automatické publikování GitHub Release na main. Lokálně ověřen release build i clara verify; další krok je push větve a založení PR.
