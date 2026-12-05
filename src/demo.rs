//! Simulace dvou vypalovacích mechanik – jen pro ladicí build (`BURNMEDIA_DEMO=1`).
//! Umožňuje vyzkoušet obrazovku Vypalování na počítači bez vypalovačky.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::imapi::{DeviceInfo, MediaInfo};
use crate::jobs::{Job, JobEvent, JobOutcome, Progress, Stage};

#[derive(Clone, Copy, PartialEq)]
enum Disc {
    Blank,
    Burned,
    /// Disk vysunut v čase; po pár sekundách „uživatel vloží“ nový prázdný.
    Ejected(Instant),
}

static STATE: Mutex<Option<HashMap<String, Disc>>> = Mutex::new(None);

pub fn enabled() -> bool {
    cfg!(debug_assertions) && std::env::var_os("BURNMEDIA_DEMO").is_some()
}

pub fn is_demo(id: &str) -> bool {
    id.starts_with("demo:")
}

pub fn devices() -> Vec<DeviceInfo> {
    ["H", "G"]
        .iter()
        .map(|l| DeviceInfo {
            id: format!("demo:{l}"),
            vendor: "DEMO".into(),
            product: format!("Simulovaná mechanika {l}"),
            revision: "0".into(),
            drive_letters: vec![format!("{l}:\\")],
            supported_profiles: vec!["CD-R".into(), "CD-RW".into()],
            can_write: true,
        })
        .collect()
}

fn get(id: &str) -> Disc {
    let mut g = STATE.lock().unwrap();
    let map = g.get_or_insert_with(HashMap::new);
    let d = *map.entry(id.to_string()).or_insert(Disc::Blank);
    if let Disc::Ejected(t) = d
        && t.elapsed() > Duration::from_secs(6) {
            map.insert(id.to_string(), Disc::Blank);
            return Disc::Blank;
        }
    d
}

fn set(id: &str, d: Disc) {
    STATE.lock().unwrap().get_or_insert_with(HashMap::new).insert(id.to_string(), d);
}

pub fn eject(id: &str) {
    set(id, Disc::Ejected(Instant::now()));
}

pub fn media(id: &str) -> MediaInfo {
    match get(id) {
        Disc::Blank => MediaInfo {
            present: true,
            supported: true,
            media_type: "CD-R".into(),
            physical_type: 2,
            is_blank: true,
            status: vec!["prázdné"],
            appendable: true,
            total_bytes: 737_280_000,
            free_bytes: 737_280_000,
            ..Default::default()
        },
        Disc::Burned => MediaInfo {
            present: true,
            supported: false,
            media_type: "CD-R".into(),
            physical_type: 2,
            has_data: true,
            volume_label: "AUDIOKNIHA".into(),
            status: vec!["uzavřené (finalizované)"],
            message: Some("Disk už je vypálený (uzavřený) – vložte prázdné CD.".into()),
            ..Default::default()
        },
        Disc::Ejected(_) => MediaInfo { message: Some("V mechanice není disk.".into()), ..Default::default() },
    }
}

/// Simulované vypalování (~15 s), posílá stejné události jako skutečná úloha.
pub fn spawn_job(job: Job, tx: Sender<JobEvent>, ctx: egui::Context, cancel: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let (id, eject, total) = match &job {
            Job::BurnData { opts, total_bytes, .. } => (opts.device_id.clone(), opts.eject, *total_bytes),
            Job::Erase { device_id, .. } => (device_id.clone(), false, 0),
            _ => return,
        };
        let send = |stage: Stage, f: Option<f32>, overall: f32, detail: &str, buf: Option<f32>, done: u64| {
            let _ = tx.send(JobEvent::Progress(Progress {
                stage,
                stage_fraction: f,
                overall,
                detail: detail.into(),
                remaining_s: f.map(|f| ((1.0 - f) * 10.0) as i64),
                buffer: buf,
                bytes_done: done,
                bytes_total: total,
            }));
            ctx.request_repaint();
        };
        let steps: [(Stage, &str, u64); 4] = [
            (Stage::Preparing, "Otevírám mechaniku…", 1),
            (Stage::BuildingImage, "Sestavuji obraz disku…", 1),
            (Stage::InitHardware, "Inicializuji mechaniku…", 1),
            (Stage::Calibrating, "Optimalizuji intenzitu laseru…", 1),
        ];
        let mut overall = 0.0;
        for (st, txt, secs) in steps {
            send(st, None, overall, txt, None, 0);
            std::thread::sleep(Duration::from_secs(secs));
            overall += 0.03;
            if cancel.load(Ordering::SeqCst) {
                let _ = tx.send(JobEvent::Finished(JobOutcome::Cancelled));
                return;
            }
        }
        for i in 0..=50 {
            let f = i as f32 / 50.0;
            send(Stage::Writing, Some(f), 0.12 + f * 0.75, &format!("Zapisuji… {:.0} %", f * 100.0), Some(0.7 + 0.3 * (i % 3) as f32 / 3.0), (total as f32 * f) as u64);
            std::thread::sleep(Duration::from_millis(200));
            if cancel.load(Ordering::SeqCst) {
                let _ = tx.send(JobEvent::Finished(JobOutcome::Cancelled));
                return;
            }
        }
        send(Stage::Finalizing, None, 0.9, "Dokončuji zápis…", None, total);
        std::thread::sleep(Duration::from_secs(1));
        send(Stage::Verifying, None, 0.95, "Rychlé ověření zápisu…", None, total);
        std::thread::sleep(Duration::from_secs(1));
        set(&id, if eject { Disc::Ejected(Instant::now()) } else { Disc::Burned });
        crate::log::write(&format!("DEMO {id}: hotovo"));
        let _ = tx.send(JobEvent::Finished(JobOutcome::Success("Disk byl úspěšně vypálen (simulace).".into())));
        ctx.request_repaint();
    });
}
