# Audioknihy na CD (BurnMedia 2.0)

Nová verze aplikace BooksDownload přepsaná do Rustu. Jedna aplikace teď zvládne
celý postup: **najít knihu na Biblio → stáhnout → vypálit na CD**. Soubory už není
potřeba rozbalovat a přetahovat do jiného vypalovacího programu.

## Obrazovky

| | Obrazovka | Co dělá |
|---|---|---|
| F1 | **Hledat a stáhnout** | Hledání v katalogu Biblio (název/autor, kategorie), detail knihy, „Náhodná kniha“ (přeskakuje přečtené a už stažené), stažení jedním tlačítkem. Průběh stahování je vidět dole (CD x z y, MB, rychlost). |
| F2 | **Moje knihy** | Stažené knihy rozdělené na *K vypálení* / *Vypálené*. U každé knihy je vidět stav každého CD (✔ CD 1, ○ CD 2). Kliknutím na CD ho lze ručně označit. |
| F3 | **Vypalování** | Vyberete knihu a vložíte prázdné CD. Každá vypalovačka má vlastní kartu se stavem disku a průběhem. **Se dvěma mechanikami se vypaluje současně** – každá jiné CD knihy. Po prvním CD aplikace hotový disk vysune, a jakmile vložíte další prázdné CD (do kterékoli mechaniky), samo se vypálí další díl (odpočet 5 s). |

Dále: **Nastavení** (přihlášení k Biblio, složka knihovny, ověřování, velikost písma) a **Protokol** (diagnostika).

## Verze

Aktuální verzi a datum sestavení ukazuje aplikace vlevo dole a v **Nastavení → O aplikaci**
(tam je i celá historie změn). V příkazové řádce: `.urnmedia.exe --version`.
Verze je i ve vlastnostech souboru (pravé tlačítko → Vlastnosti → Podrobnosti).

* Když se spustí novější verze, aplikace zapíše do protokolu `AKTUALIZACE: 2.1.0 → 2.2.0`
  a ukáže upozornění. Každé vypalování má v protokolu u sebe číslo verze.
* Ve složce `disterze` je každý vydaný exe s číslem verze v názvu (např. `burnmedia-2.2.0.exe`).
* Seznam změn: [CHANGELOG.md](CHANGELOG.md).

## Úprava na nový web Biblio (5. 12.)

Web Biblio začátkem prosince změnil vzhled. Adresy zůstaly stejné, ale výpis knih je teď v blocích
místo tabulky a ID knihy už není v atributu řádku, takže aplikace nenacházela žádné knihy.

* Hledání a výpis kategorií čtou novou podobu stránky (a zvládají i tu starou).
* Odkazy ke stažení (ZIP) se hledají kdekoli v sekci MP3, nezávisle na názvu třídy.
* Přihlášení posílá i nové pole `__log_in_redirect`, stejně jako formulář na webu.
* Soubory se nově stahují přes přesměrování na úložiště Azure – aplikace přesměrování sleduje.
* Opravena starší chyba: u jednodiskových knih se při chybě 404 nezkoušel název bez `-CD1`.

**Kontrola na novém PC:** `.urnmedia.exe --test-web` ověří hledání, detail, přihlášení
(použije údaje z Nastavení) a dostupnost prvního souboru ke stažení a vypíše `[OK]` / `[CHYBA]` u každého kroku.

## Opraveno po prvním testu (27. 11.)

* **Disk s daty se hlásil jako „žádný disk“.** Když byl vložen už vypálený (uzavřený) nebo lisovaný disk, IMAPI2 ho odmítne a aplikace psala „Vložte prázdné CD“, i když tam disk byl. Teď pozná, že tam disk je, ukáže jeho název a napíše „Disk už je vypálený – vložte prázdné CD“ (u RW nabídne smazání).
* **Sledovala se jen jedna mechanika.** Teď se sledují všechny vypalovačky a CD se může vložit do kterékoli.
* **Vypalování na více mechanikách zároveň.**
* Vypaluje se jen na **prázdný** disk (přidávání do již vypáleného disku staré CD přehrávače často neumí přečíst).
* Během vypalování lze přepínat obrazovky (např. stahovat další knihu); vypalování běží dál.
* V protokolu jsou řádky označené písmenem mechaniky, např. `[H:]`.

## Co se opravilo oproti BooksDownload

* **Poškozování databáze** – `Book.xml` se ukládalo přes `File.OpenWrite` bez zkrácení souboru, takže při kratším obsahu zůstal na konci „odpad“ a XML se rozbilo. Teď `library.json` + atomický zápis.
* **Přihlášení** – stará verze vždy tvrdila „přihlášeno“, i při špatném heslu. Teď se výsledek ověřuje; při vypršení relace (HTTP 401) se aplikace sama znovu přihlásí.
* **Heslo** – bylo v čitelném `App.config`. Teď je zašifrované přes Windows DPAPI (čitelné jen pro daného uživatele Windows).
* **Stránkování kategorií** – 1. stránka se načítala dvakrát a URL obsahovalo `&next=11`. Teď se hledá přímo na serveru (parametr `query`), bez stahování celé kategorie.
* **Zamrzání UI** – načítání detailu (`.Result` na UI vlákně) a kategorií blokovalo okno. Vše teď běží na pozadí.
* **Pády při stahování** – bez hlavičky `Content-Length` (`contentLength.Value`), ZIP bez podsložky (`.First()`), názvy knih se znaky `? : "` (neplatné názvy složek).
* **Počítadlo CD** u vícediskových knih ukazovalo špatně (`value > 98 && !onlyOnce`).
* **Stav „staženo / vypáleno“** se nikdy neukládal – teď se eviduje po jednotlivých CD.
* Data se ukládala do složky s programem (v `Program Files` by to nešlo zapsat). Teď `Dokumenty\Audioknihy`.

## Jak vypálené CD vypadá

* MP3 soubory jsou přímo v kořeni disku (ne v podsložce) – staré přehrávače je najdou.
* Souborový systém ISO 9660 + Joliet (české názvy souborů fungují, čte to každý přehrávač).
* Disk se **uzavře** (finalizuje), aby šel přehrát v CD přehrávači.
* Název disku např. `TAJEMSTVI_ST_CD2`.
* Po zápisu proběhne rychlé ověření (lze změnit v Nastavení).

## Předání uživateli

Stačí dát **jen `burnmedia.exe`** – žádná instalace, žádné další soubory, žádný .NET ani Visual C++ runtime.
Funguje na Windows 10 a 11 (64bit), administrátorská práva nejsou potřeba.

* Při prvním spuštění může Windows ukázat modré okno **„Systém Windows ochránil váš počítač“**
  (exe není digitálně podepsané) → *Další informace* → *Přesto spustit*. Jen poprvé.
* Doporučuji exe dát např. do `C:\Audioknihy\` a udělat zástupce na plochu.
* Data si aplikace ukládá sama: knihy do `Dokumenty\Audioknihy`, nastavení do `%APPDATA%\BurnMedia`,
  protokol do `%LOCALAPPDATA%\BurnMedia`.
* Pokud by se okno vůbec neotevřelo (starší grafika, vzdálená plocha), spusťte `burnmedia.exe --opengl`
  (aplikace se o to pokusí i sama automaticky).

## Testování na počítači s vypalovačkou

Tento počítač vypalovačku nemá, takže se vypalování nedalo vyzkoušet naostro.
Zkopírujte `burnmedia.exe` (jediný soubor, nic se neinstaluje) a postupujte takto:

1. **Diagnostika mechaniky** (v PowerShellu ve složce s programem):
   ```
   .\burnmedia.exe --diag
   ```
   Vypíše mechaniky, podporované typy disků a stav vloženého disku.
2. Spusťte aplikaci, v **Nastavení** vyplňte e-mail a heslo k Biblio → *Uložit a přihlásit*.
   Vpravo nahoře musí svítit zeleně „Přihlášen“.
3. **Hledat a stáhnout** → najděte krátkou knihu (1 CD) → *Stáhnout*. Kniha se objeví v **Moje knihy**.
4. Vložte prázdné CD-R → **Vypalování** → *Vypálit CD 1*. Sledujte průběh.
5. Zkuste i knihu se 2 CD – po prvním disku by se měl disk vysunout a po vložení dalšího se vypalování spustí samo (odpočet 5 s).

**Když něco nefunguje:** obrazovka **Protokol** → *Kopírovat* (nebo soubor
`%LOCALAPPDATA%\BurnMedia\burnmedia.log`) a pošlete mi ho. Obsahuje přesné chybové kódy IMAPI2.

### Další užitečné příkazy

```
.\burnmedia.exe --import "D:\Stare\Books\Downloaded\Det_Nazev_Autor"   # převzít knihy staženou starou aplikací
.\burnmedia.exe --make-iso test.iso "C:\Nejaka\Slozka"                 # test sestavení disku bez vypalovačky
```

Knihy ze staré aplikace jde přidat i v aplikaci: **Moje knihy → Přidat existující složku…**
(rozpozná podsložky `CD_1`, `CD_2`…).

## Pro vývoj

```
cargo build --release      # výsledek: target\release\burnmedia.exe
cargo test                 # testy parseru webu, knihovny, ZIP, DPAPI
cargo test -- --ignored    # test sestavení CD obrazu přes IMAPI2
```

Proměnná prostředí `BURNMEDIA_DATA=C:\nejaka\slozka` přesměruje nastavení, knihovnu
i protokol do jedné složky (testování / přenosný režim).

Struktura: `biblio.rs` (web), `downloads.rs` (fronta stahování + rozbalení),
`library.rs` (knihovna, nastavení, DPAPI), `jobs.rs` + `imapi/` (vypalování přes
Windows IMAPI2), `app.rs` + `theme.rs` (UI v egui).
