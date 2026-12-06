# Vzorky stránek Camelotu

Anonymizované HTML stránky Camelotu (noviny a časopisy z Biblio). Podle nich se
píšou parsery v `src/camelot.rs`. Repozitář je veřejný, proto každý soubor před
commitem projde ruční kontrolou níže.

## Jak vzorky vzniknou

Spouští je **člověk** na počítači, kde má v Nastavení uložené přihlášení do Biblio:

```
burnmedia.exe --dump-camelot C:\vzorky "Jan Novák"
```

Za složkou následuje jméno (nebo jména), které web ukazuje po přihlášení. Bez
něj se ze stránek maže jen přihlašovací e-mail.

Příkaz uloží do složky:

| Soubor | Stránka |
|---|---|
| `01-camelot.html` | veřejný seznam titulů `/camelot` |
| `02-titul.html` | první titul ze seznamu, `/camelot/<číslo>` |
| `03-vydani.html` | aktuální vydání, jen má-li vlastní adresu |
| `04-clanky.html`, `05-rubriky.html`, `06-jina-vydani.html` | záložky, jen jsou-li samostatné adresy |
| `souhrn.txt` | odpovědi na otázky, zda `/camelot/<číslo>` vede na titul, nebo vydání a které záložky jsou samostatné adresy, a seznam odkazů na EPUB |

Soubory EPUB ani texty článků příkaz nestahuje. Odkazy na EPUB jen vypíše.

Anonymizace nahradí přihlašovací e-mail a zadaná jména textem `ANONYM`, ostatní
e-maily adresou `anonym@example.invalid`, hodnoty cookies textem `ANONYM`
a hodnoty parametrů podepsaných adres `sig`, `se`, `sv`, `uid` textem `REDACTED`.

## Kontrola před commitem

Anonymizace je strojová a může něco minout. Než soubory zkopírujete sem, projděte je.
Hledejte v PowerShellu ve složce se vzorky (`findstr` neumí diakritiku v UTF-8):

1. **Jméno:** hledejte své jméno, příjmení a přezdívku, i bez diakritiky
   a v jiném tvaru (např. „Novák“, „Novak“, „Nováková“, „Honza“):
   `Select-String -Path *.html,*.txt -Encoding utf8 -Pattern 'novák','novak','honza'`
2. **Podepsané adresy:**
   `Select-String -Path *.html,*.txt -Encoding utf8 -Pattern 'sig=','se=','sv=','uid=' -SimpleMatch`.
   Každý parametr adresy (za `?` nebo `&`) musí mít hodnotu `REDACTED`. Slova jako
   `close=` nebo `guid=` hledání najde také, ty nevadí.
3. **E-maily:**
   `Select-String -Path *.html,*.txt -Encoding utf8 -Pattern '@','&#64;','&#x40;','%40' -SimpleMatch`.
   Zůstat smí jen `anonym@example.invalid` a zavináče v CSS (`@media`, `@import`).
4. **Tokeny:** projděte skrytá pole formulářů (`type="hidden"`) a skripty.
   Dlouhé náhodné řetězce (tokeny relace, CSRF) nahraďte textem `ANONYM`.
5. **Texty článků:** záložka Články může obsahovat perexy nebo úryvky. Ty
   smažte a nechte jen strukturu (názvy, strany, rubriky, odkazy). Obsah novin
   je chráněný autorským právem.

Co si nejste jistí, raději smažte. Parserům stačí struktura stránky.

## Vzorky v této složce (6. 12. 2026)

| Soubor | Stránka |
|---|---|
| `01-camelot.html` | seznam `/camelot` (120 odkazů `/camelot/<číslo>`) |
| `02-titul.html` | `/camelot/71285`, vydání s EPUB odkazy a záložkami Články, Rubriky a Jiná vydání |

Kromě strojové anonymizace z nich bylo ručně vyjmuté celé ovládání přihlášeného
účtu v záhlaví (`<span class="login-control">`: jméno, profil, odhlášení). Zůstal
jen prázdný prvek s poznámkou, aby nebylo poznat, jaký účet vzorky stáhl.
`souhrn.txt` sem nepatří, jeho odpověď na otázku 1 byla chybná (viz níže). Příkaz
je už opravený: když záložka Jiná vydání odkazuje na jiná čísla `/camelot/<číslo>`,
ohlásí, že číslo patří vydání. Test `real_sample_answers_both_questions` to ověřuje
na `02-titul.html`.

## Co vzorky ukázaly

- **`/camelot/<číslo>` je adresa jednoho vydání, ne titulu.** Záložka Jiná vydání
  odkazuje na starší vydání téhož titulu jako `/camelot/69772?set_binding_id=articles`,
  `/camelot/70886?set_binding_id=articles` atd., tedy na jiná čísla. Seznam `/camelot`
  odkazuje u každého titulu na jeho nejnovější vydání. Titul nemá vlastní stálou
  adresu, nejblíž je hledání v seznamu `/camelot?form_name=Newspapers&search=<číslo>`.
- **Záložky Články, Rubriky a Jiná vydání jsou součást jedné stránky**
  (`#binding-articles`, `#binding-sections`, `#binding-issues`), ne samostatné adresy.
- Tabulka Články má sloupce Název, Strana a Rubrika (`data-pytis-row-key` = číslo
  článku, odkaz `/camelot/<vydání>/articles/<článek>`).
- EPUB: `/camelot/<vydání>?action=download_full` (Celé vydání) a
  `?action=download_digest` (Svodka), bez podepsaných parametrů.

## Co sem nepatří

- **Soubory EPUB** ani jiné stažené vydání, ani jejich části.
- Texty článků.
- Cookies, hesla, soubory `settings.json` a protokoly aplikace.
