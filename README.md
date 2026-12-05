# BurnMedia – audioknihy na CD

Desktopová aplikace pro Windows, která najde audioknihu v katalogu
[Biblio](https://biblio.oui.technology), stáhne ji a vypálí na CD, které přehraje
i obyčejný CD přehrávač. Stahování, rozbalení i vypálení zvládne sama,
soubory není potřeba nikam přetahovat.

![Hledání a stažení knihy](docs/img/hledani.png)

## Proč

Biblio nabízí audioknihy pro nevidomé a slabozraké jako ZIP archivy po jednotlivých
CD. Dostat knihu na disk znamenalo stáhnout každý archiv, rozbalit ho, přejmenovat
složky a pak je ručně přetáhnout do vypalovacího programu, CD po CD. BurnMedia
dělá celý postup na pár kliknutí a hlídá, která CD jsou už vypálená.

## Funkce

- **Hledání v katalogu** podle názvu, autora a kategorie, s detailem knihy (délka, počet CD, kdo knihu načetl, anotace)
- **Stažení jedním tlačítkem**: všechny ZIPy knihy se stáhnou, rozbalí a uloží jako `Autor - Název\CD 1`, `CD 2`…
- **Knihovna** se stavem každého CD (vypálené / čeká), import knih stažených dřív
- **Vypalování přímo z aplikace** přes Windows IMAPI2, s průběhem po krocích, zaplněním bufferu a zbývajícím časem
- **Více vypalovaček současně**: každá mechanika vypaluje jiné CD knihy, po vložení dalšího prázdného disku se samo pokračuje
- **Disky pro staré přehrávače**: MP3 v kořeni disku, ISO 9660 + Joliet, disk se uzavře
- Jeden `.exe` bez instalace, heslo k Biblio uložené zašifrovaně (Windows DPAPI)

| Moje knihy | Vypalování na dvou mechanikách |
|---|---|
| ![Knihovna](docs/img/knihovna.png) | ![Vypalování](docs/img/vypalovani.png) |

<sub>Snímek vypalování je ze simulačního režimu pro vývoj, proto „DEMO“ mechaniky.</sub>

## Spuštění

Potřebujete 64bitové Windows 10 nebo 11, účet na Biblio a CD/DVD vypalovačku.

1. Stáhněte `burnmedia.exe` ze záložky [Releases](https://github.com/Jbohacek/BurnMedia-2/releases), nebo ho sestavte (viz níže).
2. Spusťte ho. Windows SmartScreen může upozornit na nepodepsaný program: *Další informace* → *Přesto spustit*.
3. V **Nastavení** zadejte e-mail a heslo k Biblio.
4. **Hledat a stáhnout** → vyberte knihu → *Stáhnout*.
5. **Vypalování** → vložte prázdné CD-R → *Vypálit CD 1*.

Podrobný postup, řešení problémů a příkazy pro diagnostiku jsou v [návodu k obsluze](docs/NAVOD.md).

## Sestavení ze zdrojů

Potřeba je [Rust](https://rustup.rs) 1.88 nebo novější s toolchainem `x86_64-pc-windows-msvc`
a Windows SDK (kvůli ikoně a manifestu v exe).

```powershell
git clone https://github.com/Jbohacek/BurnMedia-2.git
cd BurnMedia-2
cargo build --release
```

Výsledek je `target\release\burnmedia.exe`. Díky statickému C runtime (`.cargo/config.toml`)
běží na každém počítači bez instalace dalších knihoven.

## Jak to funguje

| Modul | Úloha |
|---|---|
| `src/biblio.rs` | HTTP klient a parser HTML stránek Biblio: přihlášení, hledání, detail knihy, stahování |
| `src/downloads.rs` | Fronta stahování na pozadí, rozbalení ZIPu, uspořádání do složek po CD |
| `src/library.rs` | Knihovna (`library.json`), nastavení, šifrování hesla přes DPAPI |
| `src/imapi/` | Rozhraní k Windows IMAPI2 přes COM: mechaniky, médium, příjem událostí o průběhu |
| `src/jobs.rs` | Vypalování, mazání a tvorba ISO na pracovních vláknech, výpočet průběhu |
| `src/app.rs`, `src/theme.rs` | Uživatelské rozhraní v [egui](https://github.com/emilk/egui) |
| `src/cli.rs` | Příkazy pro diagnostiku (`--diag`, `--test-web`, `--import`…) |

Pár věcí, které stojí za zmínku:

- **Bez API.** Biblio nemá veřejné API, takže aplikace čte HTML stránky katalogu. Když se web
  změní (jako v prosinci 2026), stačí upravit parser v `biblio.rs`. Příkaz
  `burnmedia.exe --test-web` ukáže, který krok přestal fungovat.
- **IMAPI2 bez meziskladu.** Obraz disku vzniká přímo nad soubory na disku a data se čtou
  až při zápisu. Průběh posílá IMAPI2 přes COM connection pointy. Aplikace je přijímá
  přes `IDispatch::Invoke` i přímým voláním, protože systém používá obojí.
- **Každá mechanika má vlastní vlákno a stav**, takže dvě vypalovačky pracují nezávisle
  a obrazovku jde během vypalování přepnout.

## Vývoj

```powershell
cargo test                  # parser webu, knihovna, ZIP, DPAPI, kontrast barev
cargo test -- --ignored     # sestavení CD obrazu přes skutečné IMAPI2
```

Užitečné proměnné prostředí:

| Proměnná | Účinek |
|---|---|
| `BURNMEDIA_DATA=C:\slozka` | Nastavení, knihovna i protokol v jedné složce (testování, přenosný režim) |
| `BURNMEDIA_DEMO=1` | Jen v ladicím buildu: simuluje dvě vypalovačky, UI jde zkoušet bez mechaniky |

Bez vypalovačky lze otestovat celý postup přípravy disku přes ISO:

```powershell
cargo run -- --make-iso test.iso "C:\nejaka\slozka"
```

## Verze

Číslování je `HLAVNÍ.VEDLEJŠÍ.OPRAVA`, historie změn je v [CHANGELOG.md](CHANGELOG.md).
Aplikace ukazuje verzi a datum sestavení vlevo dole a v *Nastavení → O aplikaci*,
v příkazové řádce `burnmedia.exe --version`. Po aktualizaci zapíše do protokolu
řádek `AKTUALIZACE: 2.1.0 → 2.2.0`.

## Upozornění

Neoficiální projekt, nijak nesouvisí s provozovatelem katalogu Biblio. Ke stahování je
potřeba vlastní účet na Biblio a audioknihy podléhají jeho podmínkám užití.
