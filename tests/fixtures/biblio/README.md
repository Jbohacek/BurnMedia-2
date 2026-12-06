# Značky v Biblio (zjištěno ze stránek uložených z prohlížeče, 6. 12. 2026)

Uživatel si značky nejdřív **definuje** v sekci „Moje značky“ (`/biblio/my-tags`,
formulář `action=insert`), potom je **přiřazuje** knihám v detailu knihy.

## Čtení
Značky se v detailu vykreslují JavaScriptem. V HTML od serveru je jen volání:

    new biblio.TagControl("<id prvku>", "/biblio/catalog", "/biblio/tagged-catalog", [PŘIŘAZENÁ_ID...], [[ID, "název"], ...])

* 4. argument = ID značek přiřazených této knize,
* 5. argument = všechny značky přihlášeného uživatele (ID a název), z nich se vybírá.

Bez přihlášení (nebo bez definovaných značek) je 5. argument prázdný.

## Přidání a odebrání (biblio.js, `biblio.TagControl._add_or_remove_tag`)
    POST /biblio/catalog/<ID knihy>
    Content-Type: application/x-www-form-urlencoded
    action=add_tag | remove_tag
    tag_id=<ID značky>

Odpověď je JSON: `{"result": "ok", "tags": [<ID všech značek knihy>]}`.

`01-detail-znacky.html` je ručně zkrácený vzorek (bez osobních údajů) s tímto voláním.
