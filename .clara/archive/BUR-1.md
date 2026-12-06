---
id: BUR-1
title: "Camelot – noviny a časopisy z Biblio"
type: epic
status: done
priority: p2
labels: [camelot, wontfix]
rank: i001
created: 2026-12-05T23:27:39Z
updated: 2026-12-06T00:34:49Z
completed: 2026-12-06T00:34:48Z
---

Biblio kromě audioknih nabízí pod názvem **Camelot** noviny a časopisy (Deník N, Computer, Blesk, Respekt, Reflex a dalších zhruba 40 titulů). Každý titul má vydání, ta se dělí na rubriky a články a jdou stáhnout jako EPUB („Celé vydání“ a „Svodka“). Tento epik přidá Camelot do aplikace, aby ho šlo procházet a stahovat stejně pohodlně jako audioknihy.

## Rozsah

- Seznam titulů Camelotu a jejich vydání, záložky Články, Rubriky a Jiná vydání.
- Stažení celého vydání a svodky jako EPUB, s průběhem a zrušením.
- Uložení do knihovny, evidence stažených vydání.
- Ovládání jako záložka „Noviny“ na obrazovce Hledat a stáhnout (vedle Katalog a Novinky). Zůstanou tři velké obrazovky.

## Mimo rozsah (zatím)

- Převod textu na řeč (MP3) a vypálení novin na CD. EPUB je text, ne zvuk. Zda a jak se noviny dostanou babičce do uší, řeší samostatný průzkum (spike), než se cokoli programuje.

## Co zatím nevíme

Titul Camelotu vyžaduje přihlášení (bez něj HTTP 401), proto je struktura stránek známá jen ze snímků obrazovky. První story proto napíše pomůcku, kterou **člověk** spustí na přihlášeném počítači a která uloží anonymizované vzorky stránek. Podle nich se pak píší parsery. Nejasné je zejména:
- Zda adresa `/camelot/<číslo>` vede na stálý titul, nebo na jeho nejnovější vydání.
- Zda jsou záložky Články, Rubriky a Jiná vydání samostatné adresy, nebo součást jedné stránky.

## Pravidla pro všechny story tohoto epiku

- Repozitář je veřejný. Do vzorků, testů, popisů ani commitů nesmí jméno přihlášeného uživatele, e-mail, cookies, podepsané adresy (`sig=`) ani hesla.
- Obsah novin je chráněný autorským právem. Do repozitáře se neukládají soubory EPUB ani texty článků, jen struktura stránek.
- Agenti se nepřihlašují údaji uživatele. Cokoli, co vyžaduje přihlášení, spouští člověk.
- Verzi v `Cargo.toml` a `CHANGELOG.md` mění jen poslední story (BUR-9). Ostatní je nesmí upravit, aby se paralelní větve nepraly.
- Každá story pracuje jen v souborech, které má uvedené. Kdo potřebuje jiný soubor, napíše to do komentáře místo úpravy.

## Rozdělení práce mezi agenty

Zkouška spolupráce Claude a Antigravity. Antigravity dostává úkoly s jasně vymezenými vstupy a výstupy (parsery nad vzorky, diagnostický příkaz), které ověří `cargo test`. Claude dostává práci, která sahá do více souborů nebo do vzhledu (síť, knihovna, obrazovka, vydání).

Pořadí: BUR-2 → (BUR-3, BUR-4, BUR-5 souběžně) → BUR-6, BUR-7 → BUR-9. Spike BUR-8 je nezávislý a čeká v backlogu na rozhodnutí.
