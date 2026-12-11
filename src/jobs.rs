//! Dlouhotrvající úlohy (vypalování, mazání, ISO) běžící na pracovním vlákně.
//! Průběh se posílá do UI přes kanál `JobEvent`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use windows::core::{Interface, BSTR, HSTRING};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::Storage::Imapi::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::SHCreateStreamOnFileEx;

use crate::imapi::events::{Advise, DataWriteSink, EraseSink, FsImageSink, WriteProgress};
use crate::imapi::{self, create, describe_error, is_true, vbool, SafeArray, SECTOR};
use crate::log;

// ---------------------------------------------------------------------------
// Typy předávané mezi UI a úlohou
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Preparing,
    BuildingImage,
    Validating,
    Formatting,
    InitHardware,
    Calibrating,
    Writing,
    Finalizing,
    Verifying,
    Erasing,
    SavingIso,
    Done,
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Stage::Preparing => "Příprava",
            Stage::BuildingImage => "Sestavení obrazu disku",
            Stage::Validating => "Kontrola média",
            Stage::Formatting => "Formátování média",
            Stage::InitHardware => "Inicializace mechaniky",
            Stage::Calibrating => "Kalibrace laseru",
            Stage::Writing => "Zápis dat",
            Stage::Finalizing => "Uzavírání stopy / disku",
            Stage::Verifying => "Ověřování zapsaných dat",
            Stage::Erasing => "Mazání disku",
            Stage::SavingIso => "Ukládání ISO souboru",
            Stage::Done => "Hotovo",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Progress {
    pub stage: Stage,
    /// Průběh aktuální fáze 0..1, `None` = neurčitý (animovaný) průběh.
    pub stage_fraction: Option<f32>,
    /// Celkový průběh 0..1.
    pub overall: f32,
    pub detail: String,
    pub remaining_s: Option<i64>,
    /// Zaplnění zápisového bufferu 0..1.
    pub buffer: Option<f32>,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

#[derive(Clone, Debug)]
pub enum JobOutcome {
    Success(String),
    Cancelled,
    Failed(String),
}

pub enum JobEvent {
    Progress(Progress),
    Finished(JobOutcome),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verification {
    None,
    Quick,
    Full,
}

impl Verification {
    fn imapi(self) -> IMAPI_BURN_VERIFICATION_LEVEL {
        match self {
            Verification::None => IMAPI_BURN_VERIFICATION_NONE,
            Verification::Quick => IMAPI_BURN_VERIFICATION_QUICK,
            Verification::Full => IMAPI_BURN_VERIFICATION_FULL,
        }
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FsChoice {
    /// ISO 9660 + Joliet + UDF – nejširší kompatibilita, podporuje soubory > 4 GB.
    Auto,
    IsoJoliet,
    Udf,
}

impl FsChoice {
    fn flags(self) -> FsiFileSystems {
        match self {
            FsChoice::Auto => FsiFileSystems(FsiFileSystemISO9660.0 | FsiFileSystemJoliet.0 | FsiFileSystemUDF.0),
            FsChoice::IsoJoliet => FsiFileSystems(FsiFileSystemISO9660.0 | FsiFileSystemJoliet.0),
            FsChoice::Udf => FsiFileSystemUDF,
        }
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IsoTarget {
    Cd,
    Dvd,
    DvdDl,
    Bd,
    Unlimited,
}

impl IsoTarget {
    fn media(self) -> IMAPI_MEDIA_PHYSICAL_TYPE {
        match self {
            IsoTarget::Cd => IMAPI_MEDIA_TYPE_CDR,
            IsoTarget::Dvd => IMAPI_MEDIA_TYPE_DVDPLUSR,
            IsoTarget::DvdDl => IMAPI_MEDIA_TYPE_DVDPLUSR_DUALLAYER,
            IsoTarget::Bd => IMAPI_MEDIA_TYPE_BDR,
            IsoTarget::Unlimited => IMAPI_MEDIA_TYPE_DVDPLUSR,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SourceItem {
    pub path: PathBuf,
    pub is_dir: bool,
    /// U složky: vypálit jen její obsah (soubory přímo do kořene disku).
    pub contents_only: bool,
}

#[derive(Clone, Debug)]
pub struct BurnOptions {
    pub device_id: String,
    pub verification: Verification,
    pub close_media: bool,
    pub eject: bool,
    /// Sektorů za sekundu; `None` = maximální rychlost.
    pub write_speed: Option<i32>,
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub enum Job {
    BurnData {
        opts: BurnOptions,
        items: Vec<SourceItem>,
        label: String,
        fs: FsChoice,
        total_bytes: u64,
    },
    BurnIso {
        opts: BurnOptions,
        iso: PathBuf,
    },
    SaveIso {
        items: Vec<SourceItem>,
        label: String,
        fs: FsChoice,
        target: IsoTarget,
        dest: PathBuf,
        total_bytes: u64,
    },
    Erase {
        device_id: String,
        full: bool,
        eject: bool,
    },
}

impl Job {
    pub fn title(&self) -> &'static str {
        match self {
            Job::BurnData { .. } => "Vypalování datového disku",
            Job::BurnIso { .. } => "Vypalování ISO obrazu",
            Job::SaveIso { .. } => "Vytváření ISO souboru",
            Job::Erase { .. } => "Mazání disku",
        }
    }
}

// ---------------------------------------------------------------------------
// Reporter – sdílený stav pro výpočet celkového průběhu
// ---------------------------------------------------------------------------

struct Reporter {
    tx: Sender<JobEvent>,
    ctx: egui::Context,
    last: Mutex<Option<Progress>>,
    /// Váhy fází (začátek, šířka) v celkovém průběhu.
    plan: Vec<(Stage, f32, f32)>,
}

impl Reporter {
    fn new(tx: Sender<JobEvent>, ctx: egui::Context, plan: &[(Stage, f32)]) -> Self {
        let total: f32 = plan.iter().map(|(_, w)| w).sum::<f32>().max(0.0001);
        let mut acc = 0.0;
        let plan = plan
            .iter()
            .map(|(s, w)| {
                let item = (*s, acc / total, w / total);
                acc += w;
                item
            })
            .collect();
        Reporter { tx, ctx, last: Mutex::new(None), plan }
    }

    fn overall(&self, stage: Stage, frac: f32) -> f32 {
        match self.plan.iter().find(|(s, _, _)| *s == stage) {
            Some((_, start, width)) => (start + width * frac.clamp(0.0, 1.0)).clamp(0.0, 1.0),
            None => {
                // Fáze mimo plán (např. formátování) – nech celkový průběh, kde byl.
                self.last.lock().unwrap().as_ref().map(|p| p.overall).unwrap_or(0.0)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn send(
        &self,
        stage: Stage,
        frac: Option<f32>,
        detail: impl Into<String>,
        remaining: Option<i64>,
        buffer: Option<f32>,
        bytes_done: u64,
        bytes_total: u64,
    ) {
        let overall = self.overall(stage, frac.unwrap_or(0.0));
        // Celkový průběh nikdy necouvá.
        let prev = self.last.lock().unwrap().as_ref().map(|p| p.overall).unwrap_or(0.0);
        let p = Progress {
            stage,
            stage_fraction: frac,
            overall: overall.max(prev),
            detail: detail.into(),
            remaining_s: remaining,
            buffer,
            bytes_done,
            bytes_total,
        };
        *self.last.lock().unwrap() = Some(p.clone());
        let _ = self.tx.send(JobEvent::Progress(p));
        self.ctx.request_repaint();
    }

    fn stage(&self, stage: Stage, detail: impl Into<String>) {
        let detail = detail.into();
        log::write(&format!("[{}] {}", stage.label(), detail));
        self.send(stage, None, detail, None, None, 0, 0);
    }

    fn finish(&self, outcome: JobOutcome) {
        match &outcome {
            JobOutcome::Success(m) => log::write(&format!("HOTOVO: {m}")),
            JobOutcome::Cancelled => log::write("ZRUŠENO uživatelem"),
            JobOutcome::Failed(m) => log::write(&format!("CHYBA: {m}")),
        }
        let _ = self.tx.send(JobEvent::Finished(outcome));
        self.ctx.request_repaint();
    }
}

// ---------------------------------------------------------------------------
// Spuštění úlohy
// ---------------------------------------------------------------------------

pub fn spawn(job: Job, tx: Sender<JobEvent>, ctx: egui::Context, cancel: Arc<AtomicBool>) {
    spawn_tagged(job, "", tx, ctx, cancel)
}

/// Jako `spawn`, ale řádky protokolu z této úlohy budou označené `tag` (např. „H:“).
pub fn spawn_tagged(job: Job, tag: &str, tx: Sender<JobEvent>, ctx: egui::Context, cancel: Arc<AtomicBool>) {
    let name = if tag.is_empty() { "burnmedia-job".to_string() } else { format!("{}{tag}", log::TAG_PREFIX) };
    std::thread::Builder::new()
        .name(name)
        .spawn(move || {
            log::write(&format!("=== {} === ({})", job.title(), crate::util::version_line()));
            log::write(&format!("{job:?}"));
            let _com = match imapi::ComApartment::mta() {
                Ok(c) => c,
                Err(e) => {
                    let _ = tx.send(JobEvent::Finished(JobOutcome::Failed(format!(
                        "Nelze inicializovat COM: {}",
                        describe_error(&e)
                    ))));
                    return;
                }
            };
            let rep = build_reporter(&job, tx, ctx);
            let result = match &job {
                Job::BurnData { opts, items, label, fs, total_bytes } => {
                    burn_data(&rep, &cancel, opts, items, label, *fs, *total_bytes)
                }
                Job::BurnIso { opts, iso } => burn_iso(&rep, &cancel, opts, iso),
                Job::SaveIso { items, label, fs, target, dest, total_bytes } => {
                    save_iso(&rep, &cancel, items, label, *fs, *target, dest, *total_bytes)
                }
                Job::Erase { device_id, full, eject } => erase(&rep, &cancel, device_id, *full, *eject),
            };
            let outcome = match result {
                Ok(msg) => JobOutcome::Success(msg),
                Err(JobError::Cancelled) => JobOutcome::Cancelled,
                Err(JobError::Failed(m)) => JobOutcome::Failed(m),
            };
            rep.finish(outcome);
        })
        .expect("nelze spustit pracovní vlákno");
}

fn build_reporter(job: &Job, tx: Sender<JobEvent>, ctx: egui::Context) -> Arc<Reporter> {
    let plan: Vec<(Stage, f32)> = match job {
        Job::BurnData { opts, .. } | Job::BurnIso { opts, .. } => {
            let mut p = vec![
                (Stage::Preparing, 1.0),
                (Stage::BuildingImage, 3.0),
                (Stage::Validating, 1.0),
                (Stage::InitHardware, 1.0),
                (Stage::Calibrating, 2.0),
                (Stage::Writing, 80.0),
                (Stage::Finalizing, 4.0),
            ];
            match opts.verification {
                Verification::None => {}
                Verification::Quick => p.push((Stage::Verifying, 6.0)),
                Verification::Full => p.push((Stage::Verifying, 40.0)),
            }
            p
        }
        Job::SaveIso { .. } => vec![(Stage::Preparing, 1.0), (Stage::BuildingImage, 4.0), (Stage::SavingIso, 95.0)],
        Job::Erase { .. } => vec![(Stage::Preparing, 1.0), (Stage::Erasing, 99.0)],
    };
    Arc::new(Reporter::new(tx, ctx, &plan))
}

enum JobError {
    Cancelled,
    Failed(String),
}

impl From<windows::core::Error> for JobError {
    fn from(e: windows::core::Error) -> Self {
        if imapi::errors::is_cancelled(&e) {
            JobError::Cancelled
        } else {
            JobError::Failed(describe_error(&e))
        }
    }
}

type JobResult = Result<String, JobError>;

trait Ctx<T> {
    fn ctx(self, what: &str) -> Result<T, JobError>;
}

impl<T> Ctx<T> for windows::core::Result<T> {
    fn ctx(self, what: &str) -> Result<T, JobError> {
        self.map_err(|e| {
            if imapi::errors::is_cancelled(&e) {
                JobError::Cancelled
            } else {
                let msg = format!("{what}: {}", describe_error(&e));
                log::write(&msg);
                JobError::Failed(msg)
            }
        })
    }
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), JobError> {
    if cancel.load(Ordering::SeqCst) {
        Err(JobError::Cancelled)
    } else {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Příprava zapisovače (společné pro data a ISO)
// ---------------------------------------------------------------------------

struct Writer {
    recorder: IDiscRecorder2,
    format: IDiscFormat2Data,
    blank: bool,
}

fn prepare_writer(rep: &Reporter, opts: &BurnOptions) -> Result<Writer, JobError> {
    rep.stage(Stage::Preparing, "Otevírám mechaniku…");
    let recorder = imapi::open_recorder(&opts.device_id).ctx("Otevření mechaniky")?;
    let format: IDiscFormat2Data = create(&MsftDiscFormat2Data).ctx("Vytvoření zapisovače")?;
    unsafe {
        if !is_true(format.IsRecorderSupported(&recorder).ctx("Kontrola mechaniky")?) {
            return Err(JobError::Failed("Vybraná mechanika nepodporuje zápis.".into()));
        }
        if !is_true(format.IsCurrentMediaSupported(&recorder).ctx("Kontrola média")?) {
            return Err(JobError::Failed(
                "V mechanice není zapisovatelné médium, nebo není podporováno. Vložte prázdné CD/DVD.".into(),
            ));
        }
        format.SetRecorder(&recorder).ctx("Nastavení mechaniky")?;
        format.SetClientName(&BSTR::from(crate::APP_NAME)).ctx("Nastavení klienta")?;
        format.SetForceMediaToBeClosed(vbool(opts.close_media)).ctx("Nastavení uzavření média")?;

        if let Ok(bv) = format.cast::<IBurnVerification>()
            && let Err(e) = bv.SetBurnVerificationLevel(opts.verification.imapi()) {
                log::write(&format!("Nelze nastavit ověřování: {}", describe_error(&e)));
            }
        if let Some(speed) = opts.write_speed
            && let Err(e) = format.SetWriteSpeed(speed, vbool(false)) {
                log::write(&format!("Nelze nastavit rychlost {speed}: {}", describe_error(&e)));
            }
        let blank = format.MediaHeuristicallyBlank().map(is_true).unwrap_or(true);
        if let Ok(t) = format.CurrentPhysicalMediaType() {
            log::write(&format!(
                "Médium: {} (prázdné: {blank}), volné sektory: {}",
                imapi::media_type_name(t),
                format.FreeSectorsOnMedia().unwrap_or(-1)
            ));
        }
        Ok(Writer { recorder, format, blank })
    }
}

/// Vlastní zápis datového proudu na disk s hlášením průběhu.
fn write_stream(
    rep: &Arc<Reporter>,
    cancel: &Arc<AtomicBool>,
    w: &Writer,
    stream: &IStream,
    verification: Verification,
) -> Result<(), JobError> {
    let r = rep.clone();
    let c = cancel.clone();
    let verifying_seen = Arc::new(AtomicBool::new(false));
    let vs = verifying_seen.clone();
    let sink = DataWriteSink::create(Box::new(move |fmt: &IDiscFormat2Data, p: WriteProgress| {
        if c.load(Ordering::SeqCst) {
            unsafe {
                let _ = fmt.CancelWrite();
            }
            return;
        }
        report_write(&r, &p, verification, &vs);
    }));
    let _advise = Advise::connect(&w.format, &sink).ctx("Připojení událostí zápisu")?;

    rep.stage(Stage::Validating, "Spouštím zápis…");
    let res = unsafe { w.format.Write(stream) };
    drop(_advise);
    check_cancel(cancel)?;
    res.ctx("Zápis na disk")?;
    Ok(())
}

fn report_write(rep: &Reporter, p: &WriteProgress, verification: Verification, verifying_seen: &AtomicBool) {
    let a = IMAPI_FORMAT2_DATA_WRITE_ACTION(p.action);
    let buffer = (p.total_buffer > 0).then(|| (p.used_buffer as f32 / p.total_buffer as f32).clamp(0.0, 1.0));
    let remaining = (p.remaining > 0).then_some(p.remaining as i64);
    match a {
        IMAPI_FORMAT2_DATA_WRITE_ACTION_VALIDATING_MEDIA => {
            rep.send(Stage::Validating, None, "Kontroluji médium…", None, None, 0, 0)
        }
        IMAPI_FORMAT2_DATA_WRITE_ACTION_FORMATTING_MEDIA => {
            rep.send(Stage::Formatting, None, "Formátuji médium…", None, None, 0, 0)
        }
        IMAPI_FORMAT2_DATA_WRITE_ACTION_INITIALIZING_HARDWARE => {
            rep.send(Stage::InitHardware, None, "Inicializuji mechaniku…", None, None, 0, 0)
        }
        IMAPI_FORMAT2_DATA_WRITE_ACTION_CALIBRATING_POWER => {
            rep.send(Stage::Calibrating, None, "Optimalizuji intenzitu laseru…", None, None, 0, 0)
        }
        IMAPI_FORMAT2_DATA_WRITE_ACTION_WRITING_DATA => {
            let total = p.sector_count.max(0) as u64;
            let written = (p.last_written_lba as i64 - p.start_lba as i64).max(0) as u64;
            let frac = if total > 0 { (written as f32 / total as f32).clamp(0.0, 1.0) } else { 0.0 };
            rep.send(
                Stage::Writing,
                Some(frac),
                format!("Zapisuji… {:.0} %", frac * 100.0),
                remaining,
                buffer,
                written * SECTOR,
                total * SECTOR,
            );
        }
        IMAPI_FORMAT2_DATA_WRITE_ACTION_FINALIZATION => {
            rep.send(Stage::Finalizing, None, "Dokončuji zápis (uzavírání stopy)…", None, None, 0, 0)
        }
        IMAPI_FORMAT2_DATA_WRITE_ACTION_VERIFYING => {
            if !verifying_seen.swap(true, Ordering::SeqCst) {
                log::write("Zahájeno ověřování");
            }
            let txt = match verification {
                Verification::Full => "Ověřuji všechna zapsaná data (může trvat dlouho)…",
                _ => "Rychlé ověření zápisu…",
            };
            rep.send(Stage::Verifying, None, txt, None, None, 0, 0)
        }
        IMAPI_FORMAT2_DATA_WRITE_ACTION_COMPLETED => {
            rep.send(Stage::Done, Some(1.0), "Zápis dokončen", None, None, 0, 0)
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Sestavení obrazu souborového systému
// ---------------------------------------------------------------------------

fn file_stream(path: &Path) -> windows::core::Result<IStream> {
    unsafe {
        SHCreateStreamOnFileEx(
            &HSTRING::from(path.as_os_str()),
            STGM_READ.0 | STGM_SHARE_DENY_NONE.0,
            FILE_ATTRIBUTE_NORMAL.0,
            false,
            None,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn build_image(
    rep: &Arc<Reporter>,
    cancel: &AtomicBool,
    fsi: &IFileSystemImage,
    items: &[SourceItem],
    label: &str,
    fs: FsChoice,
    multisession: Option<&SafeArray>,
    total_bytes: u64,
) -> Result<IStream, JobError> {
    unsafe {
        fsi.SetFileSystemsToCreate(fs.flags()).ctx("Nastavení souborového systému")?;
        if !label.trim().is_empty() {
            fsi.SetVolumeName(&BSTR::from(label.trim())).ctx("Nastavení názvu disku")?;
        }

        if let Some(ms) = multisession {
            rep.stage(Stage::BuildingImage, "Načítám předchozí relaci na disku…");
            fsi.SetMultisessionInterfaces(ms.0).ctx("Multisession")?;
            fsi.ImportFileSystem().ctx("Import existujícího obsahu disku")?;
        }

        let r = rep.clone();
        let sink = FsImageSink::create(Box::new(move |file: &str, copied: i32, total: i32| {
            let name = Path::new(file).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let frac = if total > 0 { Some((copied as f32 / total as f32).clamp(0.0, 1.0)) } else { None };
            r.send(
                Stage::BuildingImage,
                frac,
                format!("Přidávám „{name}“"),
                None,
                None,
                copied.max(0) as u64 * SECTOR,
                total.max(0) as u64 * SECTOR,
            );
        }));
        let _advise = Advise::connect(fsi, &sink).ok();

        let root = fsi.Root().ctx("Kořen obrazu")?;
        let n = items.len().max(1);
        for (i, item) in items.iter().enumerate() {
            check_cancel(cancel)?;
            let name = item.path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            rep.send(
                Stage::BuildingImage,
                Some(i as f32 / n as f32),
                format!("Přidávám „{name}“ ({}/{})", i + 1, items.len()),
                None,
                None,
                0,
                total_bytes,
            );
            if item.is_dir {
                root.AddTree(&BSTR::from(item.path.to_string_lossy().as_ref()), vbool(!item.contents_only))
                    .ctx(&format!("Přidání složky „{name}“"))?;
            } else {
                let stream = file_stream(&item.path).ctx(&format!("Otevření souboru „{name}“"))?;
                root.AddFile(&BSTR::from(name.as_str()), &stream).ctx(&format!("Přidání souboru „{name}“"))?;
            }
        }
        check_cancel(cancel)?;
        rep.send(Stage::BuildingImage, Some(1.0), "Vytvářím obraz…", None, None, 0, total_bytes);
        let result = fsi.CreateResultImage().ctx("Vytvoření obrazu")?;
        let stream = result.ImageStream().ctx("Datový proud obrazu")?;
        if let Ok(blocks) = result.TotalBlocks() {
            log::write(&format!("Velikost obrazu: {} sektorů ({} B)", blocks, blocks as u64 * SECTOR));
        }
        Ok(stream)
    }
}

// ---------------------------------------------------------------------------
// Úloha: vypálení datového disku
// ---------------------------------------------------------------------------

/// Pro prázdné médium vrátí počet bloků k nastavení do `IFileSystemImage::SetFreeMediaBlocks`,
/// pokud mechanika hlásí kladný počet volných sektorů odlišný od výchozího limitu FSI.
fn free_media_blocks_for_blank(media_free_sectors: i32, fsi_free_blocks: i32) -> Option<i32> {
    (media_free_sectors > 0 && media_free_sectors != fsi_free_blocks).then_some(media_free_sectors)
}

fn burn_data(
    rep: &Arc<Reporter>,
    cancel: &Arc<AtomicBool>,
    opts: &BurnOptions,
    items: &[SourceItem],
    label: &str,
    fs: FsChoice,
    total_bytes: u64,
) -> JobResult {
    let w = prepare_writer(rep, opts)?;
    check_cancel(cancel)?;

    let fsi: IFileSystemImage = create(&MsftFileSystemImage).ctx("Vytvoření souborového systému")?;
    unsafe { fsi.ChooseImageDefaults(&w.recorder).ctx("Výchozí nastavení obrazu")? };
    if w.blank {
        unsafe {
            let media_free = w.format.FreeSectorsOnMedia().unwrap_or(0);
            let fsi_free = fsi.FreeMediaBlocks().unwrap_or(0);
            if let Some(blocks) = free_media_blocks_for_blank(media_free, fsi_free) {
                fsi.SetFreeMediaBlocks(blocks).ctx("Nastavení volné kapacity obrazu")?;
                log::write(&format!(
                    "Kapacita obrazu upravena na skutečné volné sektory média: {blocks} (původně {fsi_free})"
                ));
            }
        }
    }

    let multisession = if !w.blank {
        let sa = SafeArray(unsafe { w.format.MultisessionInterfaces() }.ctx("Multisession rozhraní")?);
        (!sa.is_null()).then_some(sa)
    } else {
        None
    };

    rep.stage(Stage::BuildingImage, "Sestavuji obraz disku…");
    let stream = build_image(rep, cancel, &fsi, items, label, fs, multisession.as_ref(), total_bytes)?;
    check_cancel(cancel)?;

    write_stream(rep, cancel, &w, &stream, opts.verification)?;
    drop(stream);

    if opts.eject {
        unsafe {
            let _ = w.recorder.EjectMedia();
        }
    }
    Ok(format!("Disk byl úspěšně vypálen ({}).", crate::util::human_bytes(total_bytes)))
}

// ---------------------------------------------------------------------------
// Úloha: vypálení ISO obrazu
// ---------------------------------------------------------------------------

fn burn_iso(rep: &Arc<Reporter>, cancel: &Arc<AtomicBool>, opts: &BurnOptions, iso: &Path) -> JobResult {
    let size = std::fs::metadata(iso)
        .map_err(|e| JobError::Failed(format!("Nelze otevřít ISO soubor: {e}")))?
        .len();
    if size == 0 || size % SECTOR != 0 {
        return Err(JobError::Failed(format!(
            "Soubor nevypadá jako platný ISO obraz (velikost {size} B není násobkem 2048 B)."
        )));
    }
    let w = prepare_writer(rep, opts)?;
    unsafe {
        let free = w.format.FreeSectorsOnMedia().unwrap_or(0).max(0) as u64 * SECTOR;
        if free > 0 && size > free {
            return Err(JobError::Failed(format!(
                "ISO obraz ({}) se nevejde na médium (volné {}).",
                crate::util::human_bytes(size),
                crate::util::human_bytes(free)
            )));
        }
    }
    rep.stage(Stage::BuildingImage, "Otevírám ISO soubor…");
    let stream = file_stream(iso).ctx("Otevření ISO souboru")?;
    write_stream(rep, cancel, &w, &stream, opts.verification)?;
    if opts.eject {
        unsafe {
            let _ = w.recorder.EjectMedia();
        }
    }
    Ok(format!("ISO obraz byl úspěšně vypálen ({}).", crate::util::human_bytes(size)))
}

// ---------------------------------------------------------------------------
// Úloha: uložení ISO souboru (lze otestovat i bez vypalovačky)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn save_iso(
    rep: &Arc<Reporter>,
    cancel: &Arc<AtomicBool>,
    items: &[SourceItem],
    label: &str,
    fs: FsChoice,
    target: IsoTarget,
    dest: &Path,
    total_bytes: u64,
) -> JobResult {
    use std::io::Write;
    rep.stage(Stage::Preparing, "Připravuji souborový systém…");
    let fsi: IFileSystemImage = create(&MsftFileSystemImage).ctx("Vytvoření souborového systému")?;
    unsafe {
        fsi.ChooseImageDefaultsForMediaType(target.media()).ctx("Výchozí nastavení obrazu")?;
        if target == IsoTarget::Unlimited {
            fsi.SetFreeMediaBlocks(0).ctx("Neomezená velikost")?;
        }
    }
    let stream = build_image(rep, cancel, &fsi, items, label, fs, None, total_bytes)?;

    let size = unsafe {
        let mut st = STATSTG::default();
        stream.Stat(&mut st, STATFLAG_NONAME).ctx("Zjištění velikosti obrazu")?;
        st.cbSize
    };
    rep.stage(Stage::SavingIso, format!("Zapisuji {}…", dest.display()));

    let tmp = dest.with_extension("iso.part");
    let file = std::fs::File::create(&tmp).map_err(|e| JobError::Failed(format!("Nelze vytvořit soubor: {e}")))?;
    let mut out = std::io::BufWriter::with_capacity(4 << 20, file);
    let mut buf = vec![0u8; 1 << 20];
    let mut done: u64 = 0;
    let started = Instant::now();
    let result: Result<(), JobError> = (|| {
        loop {
            check_cancel(cancel)?;
            let mut read: u32 = 0;
            let hr = unsafe { stream.Read(buf.as_mut_ptr() as *mut _, buf.len() as u32, Some(&mut read)) };
            hr.ok().ctx("Čtení dat obrazu")?;
            if read == 0 {
                break;
            }
            out.write_all(&buf[..read as usize])
                .map_err(|e| JobError::Failed(format!("Zápis souboru selhal: {e}")))?;
            done += read as u64;
            let frac = if size > 0 { done as f32 / size as f32 } else { 0.0 };
            let secs = started.elapsed().as_secs_f64();
            let remaining = if done > 0 && secs > 1.0 {
                Some(((size.saturating_sub(done)) as f64 / (done as f64 / secs)) as i64)
            } else {
                None
            };
            rep.send(
                Stage::SavingIso,
                Some(frac),
                format!("Ukládám… {:.0} %", frac * 100.0),
                remaining,
                None,
                done,
                size,
            );
        }
        out.flush().map_err(|e| JobError::Failed(format!("Zápis souboru selhal: {e}")))?;
        Ok(())
    })();
    drop(out);
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    let _ = std::fs::remove_file(dest);
    std::fs::rename(&tmp, dest).map_err(|e| JobError::Failed(format!("Nelze přejmenovat soubor: {e}")))?;
    rep.send(Stage::Done, Some(1.0), "Hotovo", None, None, size, size);
    Ok(format!("ISO soubor uložen: {} ({}).", dest.display(), crate::util::human_bytes(size)))
}

// ---------------------------------------------------------------------------
// Úloha: smazání přepisovatelného disku
// ---------------------------------------------------------------------------

fn erase(rep: &Arc<Reporter>, cancel: &Arc<AtomicBool>, device_id: &str, full: bool, eject: bool) -> JobResult {
    rep.stage(Stage::Preparing, "Otevírám mechaniku…");
    let recorder = imapi::open_recorder(device_id).ctx("Otevření mechaniky")?;
    let er: IDiscFormat2Erase = create(&MsftDiscFormat2Erase).ctx("Vytvoření mazače")?;
    unsafe {
        er.SetRecorder(&recorder).ctx("Nastavení mechaniky")?;
        er.SetClientName(&BSTR::from(crate::APP_NAME)).ctx("Nastavení klienta")?;
        er.SetFullErase(vbool(full)).ctx("Nastavení typu mazání")?;
    }
    let r = rep.clone();
    let sink = EraseSink::create(Box::new(move |_fmt, elapsed: i32, total: i32| {
        let frac = if total > 0 { Some((elapsed as f32 / total as f32).clamp(0.0, 1.0)) } else { None };
        let remaining = (total > 0).then(|| (total - elapsed).max(0) as i64);
        r.send(
            Stage::Erasing,
            frac,
            format!("Mažu… {:.0} %", frac.unwrap_or(0.0) * 100.0),
            remaining,
            None,
            0,
            0,
        );
    }));
    let _advise = Advise::connect(&er, &sink).ctx("Připojení událostí mazání")?;
    check_cancel(cancel)?;
    rep.stage(Stage::Erasing, if full { "Úplné mazání…" } else { "Rychlé mazání…" });
    unsafe { er.EraseMedia().ctx("Mazání disku")? };
    drop(_advise);
    if eject {
        unsafe {
            let _ = recorder.EjectMedia();
        }
    }
    Ok("Disk byl smazán.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_free_blocks_overrides_650mb_default_with_actual_700mb_cdr() {
        assert_eq!(free_media_blocks_for_blank(359_844, 336_073), Some(359_844));
        assert_eq!(free_media_blocks_for_blank(333_000, 336_073), Some(333_000));
        assert_eq!(free_media_blocks_for_blank(359_844, 359_844), None);
        assert_eq!(free_media_blocks_for_blank(0, 336_073), None);
        assert_eq!(free_media_blocks_for_blank(-1, 336_073), None);
    }

    #[test]
    fn fsi_free_media_blocks_override_persists_through_fs_setup() {
        let _com = imapi::ComApartment::mta().unwrap();
        let fsi: IFileSystemImage = create(&MsftFileSystemImage).unwrap();
        unsafe {
            fsi.ChooseImageDefaultsForMediaType(IMAPI_MEDIA_TYPE_CDR).unwrap();
            let default_blocks = fsi.FreeMediaBlocks().unwrap();
            let cdr_80min_sectors = 359_844;
            if let Some(blocks) = free_media_blocks_for_blank(cdr_80min_sectors, default_blocks) {
                fsi.SetFreeMediaBlocks(blocks).unwrap();
            }
            fsi.SetFileSystemsToCreate(FsChoice::IsoJoliet.flags()).unwrap();
            fsi.SetVolumeName(&BSTR::from("POSLEDNI_SMRT_RO")).unwrap();
            assert_eq!(fsi.FreeMediaBlocks().unwrap(), cdr_80min_sectors);
        }
    }

    /// Sestaví ISO tak, jak se vypaluje CD audioknihy (obsah složky do kořene, ISO9660+Joliet).
    #[test]
    #[ignore = "vyžaduje IMAPI2 – spustit ručně: cargo test -- --ignored"]
    fn audiobook_layout_iso() {
        let dir = std::env::temp_dir().join(format!("bm_iso_{}", std::process::id()));
        let src = dir.join("CD 1");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("01 Kapitola první.mp3"), vec![1u8; 300_000]).unwrap();
        std::fs::write(src.join("02 Kapitola druhá.mp3"), vec![2u8; 300_000]).unwrap();
        let dest = dir.join("out.iso");
        let (tx, rx) = std::sync::mpsc::channel();
        spawn(
            Job::SaveIso {
                items: vec![SourceItem { path: src.clone(), is_dir: true, contents_only: true }],
                label: "TAJEMSTVI_ST_CD1".into(),
                fs: FsChoice::IsoJoliet,
                target: IsoTarget::Cd,
                dest: dest.clone(),
                total_bytes: 600_000,
            },
            tx,
            egui::Context::default(),
            Arc::new(AtomicBool::new(false)),
        );
        let outcome = rx.iter().find_map(|e| match e {
            JobEvent::Finished(o) => Some(o),
            _ => None,
        });
        assert!(matches!(outcome, Some(JobOutcome::Success(_))), "{outcome:?}");
        println!("ISO: {}", dest.display());
    }
}
