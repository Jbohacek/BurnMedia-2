//! Tenká, bezpečná(jší) vrstva nad Windows IMAPI2 (Image Mastering API v2).
//!
//! Všechna volání COM běží na pracovních vláknech v MTA (IMAPI2 objekty jsou
//! registrované jako `Free`/`Both`), stejně jako v původní C# aplikaci
//! (BackgroundWorker = vlákno z poolu = MTA).

pub mod errors;
pub mod events;

use windows::core::{Interface, BSTR, GUID};
use windows::Win32::Foundation::{VARIANT_BOOL, VARIANT_FALSE, VARIANT_TRUE};
use windows::Win32::Storage::Imapi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::Variant::*;

pub use errors::describe_error;

/// Inicializace COM pro aktuální vlákno (MTA). Uvolní se při dropu.
pub struct ComApartment;

impl ComApartment {
    pub fn mta() -> windows::core::Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        Ok(ComApartment)
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

pub fn create<T: Interface>(clsid: &GUID) -> windows::core::Result<T> {
    unsafe { CoCreateInstance(clsid, None, CLSCTX_INPROC_SERVER) }
}

pub fn vbool(b: bool) -> VARIANT_BOOL {
    if b {
        VARIANT_TRUE
    } else {
        VARIANT_FALSE
    }
}

pub fn is_true(b: VARIANT_BOOL) -> bool {
    b.0 != 0
}

/// Vlastník SAFEARRAY vráceného z IMAPI2 – při dropu ho zničí.
pub struct SafeArray(pub *mut SAFEARRAY);

impl SafeArray {
    pub fn is_null(&self) -> bool {
        self.0.is_null()
    }

    fn bounds(&self) -> Option<(i32, i32)> {
        if self.0.is_null() {
            return None;
        }
        unsafe {
            let lo = SafeArrayGetLBound(self.0, 1).ok()?;
            let hi = SafeArrayGetUBound(self.0, 1).ok()?;
            Some((lo, hi))
        }
    }

    /// Prvky pole jako text (pole VARIANT(BSTR) nebo přímo BSTR).
    pub fn strings(&self) -> Vec<String> {
        let mut out = Vec::new();
        let Some((lo, hi)) = self.bounds() else {
            return out;
        };
        let vt = unsafe { SafeArrayGetVartype(self.0) }.unwrap_or(VT_VARIANT);
        for i in lo..=hi {
            unsafe {
                if vt == VT_BSTR {
                    let mut b = BSTR::new();
                    if SafeArrayGetElement(self.0, &i, &mut b as *mut BSTR as *mut _).is_ok() {
                        out.push(b.to_string());
                    }
                } else {
                    let mut v = VARIANT::default();
                    if SafeArrayGetElement(self.0, &i, &mut v as *mut VARIANT as *mut _).is_ok() {
                        if v.Anonymous.Anonymous.vt == VT_BSTR {
                            out.push(v.Anonymous.Anonymous.Anonymous.bstrVal.to_string());
                        }
                        let _ = VariantClear(&mut v);
                    }
                }
            }
        }
        out
    }

    /// Prvky pole jako čísla (pole VARIANT(I4) nebo přímo I4).
    pub fn i32s(&self) -> Vec<i32> {
        let mut out = Vec::new();
        let Some((lo, hi)) = self.bounds() else {
            return out;
        };
        let vt = unsafe { SafeArrayGetVartype(self.0) }.unwrap_or(VT_VARIANT);
        for i in lo..=hi {
            unsafe {
                if vt == VT_I4 || vt == VT_INT {
                    let mut n: i32 = 0;
                    if SafeArrayGetElement(self.0, &i, &mut n as *mut i32 as *mut _).is_ok() {
                        out.push(n);
                    }
                } else {
                    let mut v = VARIANT::default();
                    if SafeArrayGetElement(self.0, &i, &mut v as *mut VARIANT as *mut _).is_ok() {
                        let a = &v.Anonymous.Anonymous;
                        if a.vt == VT_I4 || a.vt == VT_INT || a.vt == VT_UI4 {
                            out.push(a.Anonymous.lVal);
                        } else if a.vt == VT_I2 || a.vt == VT_UI2 {
                            out.push(a.Anonymous.iVal as i32);
                        }
                        let _ = VariantClear(&mut v);
                    }
                }
            }
        }
        out
    }
}

impl Drop for SafeArray {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = SafeArrayDestroy(self.0);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Zařízení
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct DeviceInfo {
    /// Jedinečné ID zapisovací mechaniky (ActiveDiscRecorder).
    pub id: String,
    pub vendor: String,
    pub product: String,
    pub revision: String,
    pub drive_letters: Vec<String>,
    pub supported_profiles: Vec<String>,
    pub can_write: bool,
}

impl DeviceInfo {
    pub fn display_name(&self) -> String {
        let letters = if self.drive_letters.is_empty() {
            "?".to_string()
        } else {
            self.drive_letters.join(", ")
        };
        let name = format!("{} {}", self.vendor.trim(), self.product.trim());
        format!("{}  {}", letters, name.trim())
    }
}

pub fn open_recorder(id: &str) -> windows::core::Result<IDiscRecorder2> {
    let rec: IDiscRecorder2 = create(&MsftDiscRecorder2)?;
    unsafe { rec.InitializeDiscRecorder(&BSTR::from(id))? };
    Ok(rec)
}

/// Seznam všech optických mechanik v systému.
pub fn enumerate_devices() -> windows::core::Result<Vec<DeviceInfo>> {
    let master: IDiscMaster2 = create(&MsftDiscMaster2)?;
    let mut out = Vec::new();
    unsafe {
        if !is_true(master.IsSupportedEnvironment()?) {
            return Ok(out);
        }
        let count = master.Count()?;
        for i in 0..count {
            let id = master.get_Item(i)?.to_string();
            match device_info(&id) {
                Ok(info) => out.push(info),
                Err(e) => crate::log::write(&format!("Mechanika {id}: chyba při čtení: {}", describe_error(&e))),
            }
        }
    }
    Ok(out)
}

fn device_info(id: &str) -> windows::core::Result<DeviceInfo> {
    let rec = open_recorder(id)?;
    unsafe {
        let letters = SafeArray(rec.VolumePathNames().unwrap_or(std::ptr::null_mut())).strings();
        let profiles = SafeArray(rec.SupportedProfiles().unwrap_or(std::ptr::null_mut()))
            .i32s()
            .into_iter()
            .filter_map(|p| profile_name(IMAPI_PROFILE_TYPE(p)))
            .map(str::to_string)
            .collect::<Vec<_>>();

        let fmt: IDiscFormat2Data = create(&MsftDiscFormat2Data)?;
        let can_write = fmt.IsRecorderSupported(&rec).map(is_true).unwrap_or(false);

        Ok(DeviceInfo {
            id: id.to_string(),
            vendor: rec.VendorId().map(|s| s.to_string()).unwrap_or_default(),
            product: rec.ProductId().map(|s| s.to_string()).unwrap_or_default(),
            revision: rec.ProductRevision().map(|s| s.to_string()).unwrap_or_default(),
            drive_letters: letters,
            supported_profiles: dedup(profiles),
            can_write,
        })
    }
}

fn dedup(v: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in v {
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Médium
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct MediaInfo {
    pub present: bool,
    pub supported: bool,
    pub media_type: String,
    pub physical_type: i32,
    pub is_blank: bool,
    pub status: Vec<&'static str>,
    pub appendable: bool,
    pub erasable: bool,
    pub total_bytes: u64,
    pub free_bytes: u64,
    /// Rychlosti zápisu v sektorech/s, jak je hlásí mechanika pro toto médium.
    pub write_speeds: Vec<i32>,
    pub message: Option<String>,
    /// Disk obsahuje čitelná data (Windows na něm vidí svazek).
    pub has_data: bool,
    pub volume_label: String,
}

pub const SECTOR: u64 = 2048;

pub fn detect_media(device_id: &str) -> windows::core::Result<MediaInfo> {
    let rec = open_recorder(device_id)?;
    let fmt: IDiscFormat2Data = create(&MsftDiscFormat2Data)?;
    let mut info = MediaInfo::default();
    unsafe {
        if !is_true(fmt.IsRecorderSupported(&rec)?) {
            info.message = Some("Mechanika nepodporuje zápis.".into());
            return Ok(info);
        }
        if !is_true(fmt.IsCurrentMediaSupported(&rec)?) {
            // Buď není vloženo médium, nebo na něj nelze zapisovat (uzavřené / lisované CD).
            // Rozlišíme to: typ média zjistíme přes rozhraní pro mazání, data přes Windows.
            let mut ptype = IMAPI_MEDIA_TYPE_UNKNOWN;
            if let Ok(er) = create::<IDiscFormat2Erase>(&MsftDiscFormat2Erase)
                && er.SetRecorder(&rec).is_ok() {
                    ptype = er.CurrentPhysicalMediaType().unwrap_or(IMAPI_MEDIA_TYPE_UNKNOWN);
                }
            let letters = SafeArray(rec.VolumePathNames().unwrap_or(std::ptr::null_mut())).strings();
            let volume = letters.iter().find_map(|l| volume_label(l));
            info.has_data = volume.is_some();
            info.volume_label = volume.unwrap_or_default();
            info.present = info.has_data || ptype != IMAPI_MEDIA_TYPE_UNKNOWN;
            if info.present {
                info.physical_type = ptype.0;
                info.media_type = if ptype == IMAPI_MEDIA_TYPE_UNKNOWN { "Disk".into() } else { media_type_name(ptype).to_string() };
                info.erasable = is_rewritable(ptype);
                info.status = vec!["uzavřené (finalizované)"];
                info.message = Some(if info.erasable {
                    "Přepisovatelný disk s daty – smažte ho, nebo vložte prázdné CD.".into()
                } else {
                    "Disk už je vypálený (uzavřený) – vložte prázdné CD.".into()
                });
            } else {
                info.message = Some("V mechanice není disk.".into());
            }
            return Ok(info);
        }
        info.present = true;
        info.supported = true;
        fmt.SetRecorder(&rec)?;
        fmt.SetClientName(&BSTR::from(crate::APP_NAME))?;

        let ptype = fmt.CurrentPhysicalMediaType()?;
        info.physical_type = ptype.0;
        info.media_type = media_type_name(ptype).to_string();
        info.erasable = is_rewritable(ptype);
        info.is_blank = fmt.MediaHeuristicallyBlank().map(is_true).unwrap_or(false);

        if let Ok(st) = fmt.CurrentMediaStatus() {
            info.status = media_status_names(st);
            info.appendable = (st.0 & IMAPI_FORMAT2_DATA_MEDIA_STATE_APPENDABLE.0) != 0;
            if (st.0 & IMAPI_FORMAT2_DATA_MEDIA_STATE_UNSUPPORTED_MASK.0) != 0 {
                info.supported = false;
            }
        }

        let total = fmt.TotalSectorsOnMedia().unwrap_or(0).max(0) as u64;
        info.total_bytes = total * SECTOR;

        let media_free = fmt.FreeSectorsOnMedia().unwrap_or(0);
        // Pro prázdný disk bereme skutečné volné sektory média přímo z mechaniky:
        // ChooseImageDefaultsForMediaType(CD-R) vrací jen konzervativní limit 650 MB (336 073 sektorů)
        // i pro běžné 700 MB CD-R (~359 844 sektorů). FSI potřebujeme jen pro neprázdný
        // (multisession) disk, nebo jako zálohu, pokud mechanika nehlásí volné sektory.
        let fsi_free = if !info.is_blank || media_free <= 0 {
            let fsi: IFileSystemImage = create(&MsftFileSystemImage)?;
            if fsi.ChooseImageDefaults(&rec).is_err() {
                fsi.ChooseImageDefaultsForMediaType(ptype)?;
            }
            if !info.is_blank
                && let Ok(ms) = fmt.MultisessionInterfaces() {
                    let ms = SafeArray(ms);
                    if !ms.is_null() {
                        let _ = fsi.SetMultisessionInterfaces(ms.0);
                        if let Err(e) = fsi.ImportFileSystem() {
                            crate::log::write(&format!("ImportFileSystem: {}", describe_error(&e)));
                        }
                    }
                }
            fsi.FreeMediaBlocks().unwrap_or(0)
        } else {
            0
        };
        info.free_bytes = choose_free_sectors(info.is_blank, media_free, fsi_free) * SECTOR;
        if info.total_bytes == 0 {
            info.total_bytes = info.free_bytes;
        }

        if let Ok(sp) = fmt.SupportedWriteSpeeds() {
            let mut speeds = SafeArray(sp).i32s();
            speeds.sort_unstable();
            speeds.dedup();
            info.write_speeds = speeds;
        }
    }
    Ok(info)
}

/// Název svazku, pokud Windows na disku vidí souborový systém.
fn volume_label(root: &str) -> Option<String> {
    use windows::Win32::Storage::FileSystem::GetVolumeInformationW;
    let mut root: Vec<u16> = root.encode_utf16().collect();
    const BACKSLASH: u16 = 0x5C;
    if root.last() != Some(&BACKSLASH) {
        root.push(BACKSLASH);
    }
    root.push(0);
    let mut name = [0u16; 261];
    unsafe {
        GetVolumeInformationW(windows::core::PCWSTR(root.as_ptr()), Some(&mut name), None, None, None, None).ok()?;
    }
    let n = name.iter().position(|c| *c == 0).unwrap_or(0);
    Some(String::from_utf16_lossy(&name[..n]))
}

pub fn eject(device_id: &str) -> windows::core::Result<()> {
    let rec = open_recorder(device_id)?;
    unsafe { rec.EjectMedia() }
}

pub fn close_tray(device_id: &str) -> windows::core::Result<()> {
    let rec = open_recorder(device_id)?;
    unsafe { rec.CloseTray() }
}

// ---------------------------------------------------------------------------
// Převody na text
// ---------------------------------------------------------------------------

/// Rychlost v sektorech/s → násobek "x" pro dané médium.
pub fn speed_label(sectors_per_sec: i32, physical_type: i32) -> String {
    let bytes = sectors_per_sec as f64 * SECTOR as f64;
    let t = IMAPI_MEDIA_PHYSICAL_TYPE(physical_type);
    let base = if is_cd(t) {
        // 1x CD = 75 sektorů/s (2048 B data) = 153 600 B/s
        153_600.0
    } else if is_bd(t) {
        4_495_500.0
    } else {
        1_385_000.0
    };
    format!("{:.0}×", (bytes / base).round().max(1.0))
}

pub fn is_cd(t: IMAPI_MEDIA_PHYSICAL_TYPE) -> bool {
    t == IMAPI_MEDIA_TYPE_CDROM || t == IMAPI_MEDIA_TYPE_CDR || t == IMAPI_MEDIA_TYPE_CDRW
}

pub fn is_bd(t: IMAPI_MEDIA_PHYSICAL_TYPE) -> bool {
    t == IMAPI_MEDIA_TYPE_BDROM || t == IMAPI_MEDIA_TYPE_BDR || t == IMAPI_MEDIA_TYPE_BDRE
}

pub fn is_rewritable(t: IMAPI_MEDIA_PHYSICAL_TYPE) -> bool {
    t == IMAPI_MEDIA_TYPE_CDRW
        || t == IMAPI_MEDIA_TYPE_DVDPLUSRW
        || t == IMAPI_MEDIA_TYPE_DVDDASHRW
        || t == IMAPI_MEDIA_TYPE_DVDPLUSRW_DUALLAYER
        || t == IMAPI_MEDIA_TYPE_DVDRAM
        || t == IMAPI_MEDIA_TYPE_BDRE
}

pub fn media_type_name(t: IMAPI_MEDIA_PHYSICAL_TYPE) -> &'static str {
    match t {
        IMAPI_MEDIA_TYPE_CDROM => "CD-ROM",
        IMAPI_MEDIA_TYPE_CDR => "CD-R",
        IMAPI_MEDIA_TYPE_CDRW => "CD-RW",
        IMAPI_MEDIA_TYPE_DVDROM => "DVD-ROM",
        IMAPI_MEDIA_TYPE_DVDRAM => "DVD-RAM",
        IMAPI_MEDIA_TYPE_DVDPLUSR => "DVD+R",
        IMAPI_MEDIA_TYPE_DVDPLUSRW => "DVD+RW",
        IMAPI_MEDIA_TYPE_DVDPLUSR_DUALLAYER => "DVD+R DL",
        IMAPI_MEDIA_TYPE_DVDDASHR => "DVD-R",
        IMAPI_MEDIA_TYPE_DVDDASHRW => "DVD-RW",
        IMAPI_MEDIA_TYPE_DVDDASHR_DUALLAYER => "DVD-R DL",
        IMAPI_MEDIA_TYPE_DISK => "Přepisovatelný disk",
        IMAPI_MEDIA_TYPE_DVDPLUSRW_DUALLAYER => "DVD+RW DL",
        IMAPI_MEDIA_TYPE_HDDVDROM => "HD DVD-ROM",
        IMAPI_MEDIA_TYPE_HDDVDR => "HD DVD-R",
        IMAPI_MEDIA_TYPE_HDDVDRAM => "HD DVD-RAM",
        IMAPI_MEDIA_TYPE_BDROM => "BD-ROM",
        IMAPI_MEDIA_TYPE_BDR => "BD-R",
        IMAPI_MEDIA_TYPE_BDRE => "BD-RE",
        _ => "Neznámé médium",
    }
}

fn profile_name(p: IMAPI_PROFILE_TYPE) -> Option<&'static str> {
    Some(match p {
        IMAPI_PROFILE_TYPE_CD_RECORDABLE => "CD-R",
        IMAPI_PROFILE_TYPE_CD_REWRITABLE => "CD-RW",
        IMAPI_PROFILE_TYPE_DVDROM => "DVD-ROM",
        IMAPI_PROFILE_TYPE_DVD_DASH_RECORDABLE => "DVD-R",
        IMAPI_PROFILE_TYPE_DVD_RAM => "DVD-RAM",
        IMAPI_PROFILE_TYPE_DVD_PLUS_R => "DVD+R",
        IMAPI_PROFILE_TYPE_DVD_PLUS_RW => "DVD+RW",
        IMAPI_PROFILE_TYPE_DVD_PLUS_R_DUAL => "DVD+R DL",
        IMAPI_PROFILE_TYPE_DVD_DASH_REWRITABLE => "DVD-RW",
        IMAPI_PROFILE_TYPE_DVD_DASH_RW_SEQUENTIAL => "DVD-RW",
        IMAPI_PROFILE_TYPE_DVD_DASH_R_DUAL_SEQUENTIAL => "DVD-R DL",
        IMAPI_PROFILE_TYPE_DVD_DASH_R_DUAL_LAYER_JUMP => "DVD-R DL",
        IMAPI_PROFILE_TYPE_DVD_PLUS_RW_DUAL => "DVD+RW DL",
        IMAPI_PROFILE_TYPE_HD_DVD_ROM => "HD DVD-ROM",
        IMAPI_PROFILE_TYPE_HD_DVD_RECORDABLE => "HD DVD-R",
        IMAPI_PROFILE_TYPE_HD_DVD_RAM => "HD DVD-RAM",
        IMAPI_PROFILE_TYPE_BD_ROM => "BD-ROM",
        IMAPI_PROFILE_TYPE_BD_R_SEQUENTIAL => "BD-R",
        IMAPI_PROFILE_TYPE_BD_R_RANDOM_RECORDING => "BD-R",
        IMAPI_PROFILE_TYPE_BD_REWRITABLE => "BD-RE",
        _ => return None,
    })
}

fn media_status_names(st: IMAPI_FORMAT2_DATA_MEDIA_STATE) -> Vec<&'static str> {
    let table: [(IMAPI_FORMAT2_DATA_MEDIA_STATE, &str); 11] = [
        (IMAPI_FORMAT2_DATA_MEDIA_STATE_BLANK, "prázdné"),
        (IMAPI_FORMAT2_DATA_MEDIA_STATE_APPENDABLE, "lze přidat data"),
        (IMAPI_FORMAT2_DATA_MEDIA_STATE_OVERWRITE_ONLY, "jen přepis"),
        (IMAPI_FORMAT2_DATA_MEDIA_STATE_RANDOMLY_WRITABLE, "náhodný zápis"),
        (IMAPI_FORMAT2_DATA_MEDIA_STATE_FINAL_SESSION, "poslední relace"),
        (IMAPI_FORMAT2_DATA_MEDIA_STATE_DAMAGED, "poškozené"),
        (IMAPI_FORMAT2_DATA_MEDIA_STATE_ERASE_REQUIRED, "vyžaduje smazání"),
        (IMAPI_FORMAT2_DATA_MEDIA_STATE_NON_EMPTY_SESSION, "neprázdná relace"),
        (IMAPI_FORMAT2_DATA_MEDIA_STATE_WRITE_PROTECTED, "chráněno proti zápisu"),
        (IMAPI_FORMAT2_DATA_MEDIA_STATE_FINALIZED, "uzavřené (finalizované)"),
        (IMAPI_FORMAT2_DATA_MEDIA_STATE_UNSUPPORTED_MEDIA, "nepodporované"),
    ];
    table
        .iter()
        .filter(|(f, _)| (st.0 & f.0) != 0)
        .map(|(_, n)| *n)
        .collect()
}

/// Vybere počet volných sektorů na médiu.
///
/// Pro prázdný disk má přednost skutečná kapacita hlášená mechanikou (`FreeSectorsOnMedia`),
/// protože `ChooseImageDefaultsForMediaType(CD-R)` používá starý 650 MB limit (336 073 sektorů)
/// i pro běžná 700 MB CD-R (~359 844 sektorů). Pro neprázdný (multisession) disk má přednost
/// `fsi_free_blocks` po importu předchozích relací.
pub(crate) fn choose_free_sectors(is_blank: bool, media_free_sectors: i32, fsi_free_blocks: i32) -> u64 {
    let media = media_free_sectors.max(0) as u64;
    let fsi = fsi_free_blocks.max(0) as u64;
    if is_blank {
        if media > 0 { media } else { fsi }
    } else if fsi > 0 {
        fsi
    } else {
        media
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_cdr_prefers_actual_media_sectors_over_650mb_default() {
        // 80min / 700 MB CD-R hlásí ~359 844 sektorů, zatímco výchozí limit FSI je 336 073 (656 MiB).
        let free = choose_free_sectors(true, 359_844, 336_073);
        assert_eq!(free, 359_844);
        assert!(free * SECTOR > 696_891_392);
    }

    #[test]
    fn blank_falls_back_to_fsi_when_media_reports_zero_or_negative() {
        assert_eq!(choose_free_sectors(true, 0, 336_073), 336_073);
        assert_eq!(choose_free_sectors(true, -1, 336_073), 336_073);
    }

    #[test]
    fn multisession_prefers_fsi_free_blocks_with_media_fallback() {
        assert_eq!(choose_free_sectors(false, 359_844, 120_000), 120_000);
        assert_eq!(choose_free_sectors(false, 200_000, 0), 200_000);
        assert_eq!(choose_free_sectors(false, -1, -1), 0);
    }
}
