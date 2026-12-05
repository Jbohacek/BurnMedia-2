# Návod k obsluze

Návod pro toho, kdo bude aplikaci na počítači používat: první spuštění, stažení
knihy, vypálení CD a co dělat, když něco nejde.

## Instalace

Stačí jeden soubor `burnmedia.exe`. Nic se neinstaluje a nepotřebuje .NET ani
Visual C++ runtime. Funguje na 64bitových Windows 10 a 11, administrátorská
práva nejsou potřeba.

1. Uložte `burnmedia.exe` třeba do `C:\Audioknihy\` a udělejte si zástupce na plochu.
2. Při prvním spuštění může Windows ukázat okno **„Systém Windows ochránil váš počítač“**
   (exe není digitálně podepsané). Klikněte na *Další informace* → *Přesto spustit*.
   Stačí jednou.

## První spuštění

Aplikace otevře **Nastavení**. Vyplňte e-mail a heslo k webu Biblio (stejné jako na webu)
a klikněte na *Uložit a přihlásit*. Vpravo nahoře se má zeleně ukázat „Přihlášen“.

Heslo se uloží zašifrované a přečíst ho jde jen pod vaším účtem ve Windows.

## Stažení knihy (F1)

1. **Hledat a stáhnout** → napište název nebo autora → *Hledat*. Nebo vyberte kategorii.
2. Klikněte na knihu. Vpravo se ukáže popis, délka, počet CD a kdo knihu načetl.
3. *Stáhnout*. Průběh je vidět dole: které CD se stahuje, kolik MB a jak rychle.

*Náhodná kniha* vybere z výsledků knihu, kterou ještě nemáte a web ji neoznačuje jako přečtenou.

### Novinky

Nad hledáním jsou dvě záložky: **Katalog** a **Novinky**. Novinky ukazují nové audioknihy z RSS kanálu Biblio
(stejné, které web nabízí jako „Odebírat přes RSS“). Kanál nevyžaduje přihlášení.

- Tituly, které jste ještě neviděli, mají štítek **NOVÉ**. Jejich počet je vidět v menu vlevo i na záložce.
- Novinky se načtou při spuštění a pak se samy obnovují každou hodinu. Tlačítko *Obnovit* je načte hned.
- Pole nahoře filtruje novinky podle názvu nebo autora. Knihu stahujete stejně jako z katalogu.
- Kanál obsahuje zhruba posledních dva měsíce. Starší knihy najdete v katalogu.
- Jen audioknihy MP3. Braille, digitalizovaný text a Audio CD se zobrazují na webu, ale tady ne.
- První spuštění novinky jen zaznamená. Jako nové se ukazují až ty, které přibydou potom.

## Moje knihy (F2)

Stažené knihy jsou rozdělené na **K vypálení** a **Vypálené**. U každé knihy je vidět
stav jednotlivých CD (✔ CD 1, ○ CD 2). Kliknutím na CD ho jde ručně označit jako
vypálené nebo nevypálené. Pod tlačítkem `⋯` je otevření složky a smazání knihy.

Knihy stažené starou aplikací BooksDownload přidáte tlačítkem **Přidat existující složku…**
(aplikace rozpozná podsložky `CD_1`, `CD_2`…).

## Vypálení (F3)

1. **Vypalování** → nahoře vyberte knihu.
2. Vložte **prázdné** CD-R do mechaniky. Karta mechaniky ukáže „CD-R – prázdný“.
3. Klikněte na **Vypálit CD 1**. Průběh je vidět na kartě i na ikoně v hlavním panelu Windows.
4. Hotový disk se vysune. Vložte další prázdné CD a za 5 s se samo vypálí další díl.

**Dvě vypalovačky:** každá má vlastní kartu a vypalují současně, každá jiné CD knihy.
Během vypalování můžete přepnout na jinou obrazovku, třeba stahovat další knihu.

Vypálené CD má MP3 soubory přímo v kořeni disku, souborový systém ISO 9660 + Joliet
a je uzavřené (finalizované), takže ho přečte i starší CD přehrávač.

## Když něco nejde

| Problém | Co udělat |
|---|---|
| „Disk už je vypálený (uzavřený)“ | Vložte prázdné CD. Přepisovatelný disk (RW) jde smazat tlačítkem *Smazat tento disk*. |
| „Nebyla nalezena vypalovací mechanika“ | Připojte mechaniku a na obrazovce Vypalování klikněte na ⟳. |
| Přihlášení selhalo | Zkontrolujte e-mail a heslo v Nastavení (stejné jako na webu Biblio). |
| Nenajde se žádná kniha / nejde stahovat | Spusťte `burnmedia.exe --test-web` (viz níže) a pošlete výstup. |
| Okno se vůbec neotevře | Spusťte `burnmedia.exe --opengl` (starší grafika, vzdálená plocha). |

**Protokol:** obrazovka *Protokol* → *Kopírovat*, nebo soubor
`%LOCALAPPDATA%\BurnMedia\burnmedia.log`. Obsahuje přesné chybové kódy a u každé
akce číslo verze aplikace.

## Příkazová řádka

Spouští se v PowerShellu ve složce s programem:

| Příkaz | Co dělá |
|---|---|
| `.\burnmedia.exe --version` | Verze a datum sestavení |
| `.\burnmedia.exe --diag` | Vypíše mechaniky, podporované disky a stav vloženého disku |
| `.\burnmedia.exe --test-web` | Ověří hledání, RSS novinky, detail knihy, přihlášení a stažení na webu Biblio |
| `.\burnmedia.exe --import "SLOŽKA"` | Přidá do knihovny už staženou knihu |
| `.\burnmedia.exe --make-iso test.iso "SLOŽKA"` | Vytvoří ISO obraz (test bez vypalovačky) |
| `.\burnmedia.exe --burn E: "SLOŽKA"` | Vypálí složku na disk v mechanice E: |
| `.\burnmedia.exe --opengl` | Spustí aplikaci se záložním vykreslováním |

## Kde jsou data

| Co | Kde |
|---|---|
| Stažené knihy | `Dokumenty\Audioknihy` (dá se změnit v Nastavení) |
| Seznam knih a stav vypálení | `library.json` ve složce s knihami |
| Nastavení a zašifrované heslo | `%APPDATA%\BurnMedia\settings.json` |
| Protokol | `%LOCALAPPDATA%\BurnMedia\burnmedia.log` |
