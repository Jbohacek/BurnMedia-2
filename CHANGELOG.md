# Historie verzí

Číslování: **HLAVNÍ.VEDLEJŠÍ.OPRAVA**. Nová funkce zvedá prostřední číslo,
oprava chyby poslední. Každá verze má v aplikaci i datum sestavení (Nastavení → O aplikaci).

## 2.3.1 – 11. 12. 2026
- Oprava: prázdná 700 MB CD-R se dřív hlásila jen s výchozí kapacitou 656 MB (limit starých 650 MB CD), takže nešlo vypálit větší audioknihy (kolem 660–700 MB). Aplikace teď bere skutečné volné sektory vloženého disku jak pro kontrolu před vypálením, tak při sestavení obrazu.

## 2.3.0 – 6. 12. 2026
- Nová záložka **Novinky** na obrazovce Hledat a stáhnout: nové audioknihy z RSS kanálu Biblio.
- Aplikace si pamatuje, které novinky už jste viděli. Nové tituly mají štítek NOVÉ a jejich počet je vidět v menu.
- Kanál se načte při startu a pak každou hodinu; při novinkách se ukáže upozornění.
- Z kanálu se berou jen audioknihy MP3 (Braille, digitalizovaný text a Audio CD se vynechají).
- Novinky lze filtrovat podle názvu nebo autora a stahovat stejně jako knihy z katalogu.
- `--test-web` ověřuje i RSS kanál.

## 2.2.0 – 5. 12. 2026
- Úprava na nový web Biblio: výpis a hledání knih čtou novou podobu stránek (bloky místo tabulky, ID knihy z odkazu).
- Odkazy ke stažení (ZIP) se hledají kdekoli v sekci MP3.
- Přihlášení posílá nové pole formuláře `__log_in_redirect`.
- Stahování sleduje přesměrování na úložiště Azure.
- Oprava: u knih s jedním CD se po chybě 404 nezkoušel název souboru bez „-CD1“.
- Nový příkaz `--test-web` – ověří hledání, detail, přihlášení a stažení.
- Verzování: historie změn v aplikaci, datum sestavení, záznam o aktualizaci do protokolu.

## 2.1.0 – 27. 11. 2026
- Vypalování na více mechanikách současně – každá mechanika vypaluje jiné CD knihy.
- Sledují se všechny mechaniky, CD lze vložit do kterékoli.
- Oprava: vypálený (uzavřený) nebo lisovaný disk se hlásil jako „žádný disk“. Teď aplikace ukáže, že disk obsahuje data.
- Vypaluje se jen na prázdný disk.
- Během vypalování lze přepínat obrazovky.
- Řádky protokolu jsou označené písmenem mechaniky, např. `[H:]`.

## 2.0.1 – 26. 11. 2026
- Exe běží bez instalace Visual C++ Redistributable.
- Záložní vykreslování přes OpenGL (starší grafika, vzdálená plocha), přepínač `--opengl`.
- Kontrastnější tlačítka (bílý text na tmavší oranžové, norma WCAG AA).

## 2.0.0 – 26. 11. 2026
- Přepis aplikace BooksDownload do Rustu.
- Tři obrazovky: Hledat a stáhnout, Moje knihy, Vypalování.
- Vypalování CD přímo z aplikace (Windows IMAPI2) s průběhem.
- Evidence vypálených CD, import knih ze staré aplikace.
- Opravy starých chyb: poškozování databáze, falešné přihlášení, heslo v čitelném souboru, stránkování, zamrzání UI.
