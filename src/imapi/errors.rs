//! Převod chybových kódů IMAPI2 na srozumitelné české hlášky.

use windows::core::{Error, HRESULT, PCWSTR};
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::Diagnostics::Debug::{
    FormatMessageW, FORMAT_MESSAGE_FROM_HMODULE, FORMAT_MESSAGE_FROM_SYSTEM, FORMAT_MESSAGE_IGNORE_INSERTS,
};
use windows::Win32::System::LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_AS_DATAFILE};

pub const E_IMAPI_REQUEST_CANCELLED: u32 = 0xC0AA0002;

fn czech(code: u32) -> Option<&'static str> {
    Some(match code {
        0xC0AA0002 => "Operace byla zrušena.",
        0xC0AA0003 => "Není vybrána mechanika.",
        0xC0AA0202 => "V mechanice není médium.",
        0xC0AA0203 => "Vložené médium není s mechanikou kompatibilní.",
        0xC0AA0204 => "Médium je vloženo obráceně.",
        0xC0AA0205 => "Mechanika médium teprve načítá – zkuste to za chvíli znovu.",
        0xC0AA0206 => "Médium se právě formátuje.",
        0xC0AA0207 => "Mechanika je zaneprázdněná.",
        0xC0AA0209 => "Médium je chráněno proti zápisu.",
        0xC0AA020D => "Mechanika neodpověděla včas (timeout).",
        0xC0AA020F => "Rychlost zápisu neodpovídá médiu.",
        0xC0AA0210 => "Mechaniku má zamčenou jiná aplikace (zavřete jiné vypalovací programy / Průzkumníka).",
        0xC0AA0300 => "Přerušil se tok dat do mechaniky (buffer underrun). Zkuste nižší rychlost.",
        0xC0AA0301 => "Mechanika vrátila neočekávanou odpověď.",
        0xC0AA0400 => "Zápis již probíhá.",
        0xC0AA0402 => "Médium je ve stavu, kdy na něj nelze zapisovat (uzavřené / plné / poškozené).",
        0xC0AA0403 => "Datový proud není podporován.",
        0xC0AA0404 => "Data jsou příliš velká pro vložené médium.",
        0xC0AA0405 => "Médium není prázdné.",
        0xC0AA0406 => "Vložené médium není podporováno.",
        0xC0AA0407 => "Mechanika nepodporuje zápis.",
        0x80AA0900 => "Mechanika je používána jinou aplikací.",
        0x80AA0904 => "Médium nebylo rozpoznáno.",
        0x80AA0905 => "Mechanika selhala při mazání.",
        0xC0AAB101 => "Neplatný parametr souborového systému.",
        0xC0AAB104 => "Neplatný název svazku (max. 32 znaků, bez speciálních znaků).",
        0xC0AAB110 => "Neplatná cesta v obrazu disku.",
        0xC0AAB111 => "Název souboru porušuje omezení souborového systému.",
        0xC0AAB112 => "Na disku by vznikly dvě položky se stejným názvem.",
        0xC0AAB119 => "Soubor nebyl nalezen.",
        0xC0AAB11A => "Složka nebyla nalezena.",
        0xC0AAB120 => "Obraz disku překročil maximální velikost.",
        0xC0AAB121 => "Data se nevejdou na médium.",
        0xC0AAB129 => "Nepodařilo se přečíst zdrojový soubor (je otevřený jinou aplikací?).",
        0xC0AAB12B => "Nepodařilo se přečíst zdrojovou složku.",
        0xC0AAB130 => "Příliš mnoho složek pro ISO 9660.",
        0xC0AAB132 => "Soubor je příliš velký pro zvolený souborový systém (>4 GB vyžaduje UDF).",
        0x80070005 => "Přístup odepřen.",
        0x80070020 => "Soubor používá jiný proces.",
        _ => return None,
    })
}

fn module_message(dll: &str, code: u32) -> Option<String> {
    unsafe {
        let wide: Vec<u16> = dll.encode_utf16().chain(std::iter::once(0)).collect();
        let module = LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_LIBRARY_AS_DATAFILE).ok()?;
        let msg = format_message(Some(module), code);
        let _ = FreeLibrary(module);
        msg
    }
}

unsafe fn format_message(module: Option<HMODULE>, code: u32) -> Option<String> {
    let mut buf = [0u16; 1024];
    let flags = FORMAT_MESSAGE_IGNORE_INSERTS
        | if module.is_some() { FORMAT_MESSAGE_FROM_HMODULE } else { FORMAT_MESSAGE_FROM_SYSTEM };
    let n = unsafe {
        FormatMessageW(
            flags,
            module.map(|m| m.0 as *const _),
            code,
            0,
            windows::core::PWSTR(buf.as_mut_ptr()),
            buf.len() as u32,
            None,
        )
    };
    if n == 0 {
        return None;
    }
    let s = String::from_utf16_lossy(&buf[..n as usize]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

pub fn is_cancelled(e: &Error) -> bool {
    e.code().0 as u32 == E_IMAPI_REQUEST_CANCELLED
}

pub fn hresult_text(code: HRESULT) -> String {
    let c = code.0 as u32;
    let detail = module_message("imapi2.dll", c)
        .or_else(|| module_message("imapi2fs.dll", c))
        .or_else(|| unsafe { format_message(None, c) });
    match (czech(c), detail) {
        (Some(cz), Some(d)) if !d.is_empty() => format!("{cz} ({d}) [0x{c:08X}]"),
        (Some(cz), _) => format!("{cz} [0x{c:08X}]"),
        (None, Some(d)) => format!("{d} [0x{c:08X}]"),
        (None, None) => format!("Neznámá chyba [0x{c:08X}]"),
    }
}

pub fn describe_error(e: &Error) -> String {
    hresult_text(e.code())
}
