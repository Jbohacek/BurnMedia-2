//! Fronta stahování knih: stáhne ZIP každého CD, rozbalí ho a uloží do knihovny
//! jako `Autor - Název\CD 1`, `CD 2`… Vše běží na pozadí, UI dostává průběh.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::biblio::{Biblio, BookDetail};
use crate::library::{self, Disc, LibBook};
use crate::log;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Waiting,
    LoggingIn,
    Downloading,
    Extracting,
}

#[derive(Clone, Debug)]
pub struct DlProgress {
    pub id: u32,
    pub title: String,
    pub phase: Phase,
    pub disc: u32,
    pub discs: u32,
    pub bytes: u64,
    pub total: Option<u64>,
    pub speed: f64,
}

impl DlProgress {
    /// Celkový průběh knihy 0..1 (stahování 90 %, rozbalení 10 % každého CD).
    pub fn fraction(&self) -> Option<f32> {
        let discs = self.discs.max(1) as f32;
        let done = self.disc.saturating_sub(1) as f32;
        let inner = match self.phase {
            Phase::Downloading => self.total.map(|t| if t > 0 { self.bytes as f32 / t as f32 * 0.9 } else { 0.0 })?,
            Phase::Extracting => 0.9 + 0.1 * self.total.map(|t| if t > 0 { self.bytes as f32 / t as f32 } else { 0.0 }).unwrap_or(0.0),
            _ => 0.0,
        };
        Some(((done + inner) / discs).clamp(0.0, 1.0))
    }
}

pub enum DlEvent {
    Progress(DlProgress),
    Done(LibBook),
    Failed { id: u32, title: String, error: String },
    Cancelled { id: u32 },
    LoginState(bool),
}

type Current = Arc<Mutex<Option<(u32, Arc<AtomicBool>)>>>;

struct Task {
    detail: BookDetail,
    cancel: Arc<AtomicBool>,
}

pub struct Credentials {
    pub user: String,
    pub pass: String,
}

/// Ovladač fronty stahování (vlastní ho UI).
pub struct Downloader {
    queue: Arc<Mutex<VecDeque<Task>>>,
    current: Current,
    wake: Sender<()>,
    pub events: Receiver<DlEvent>,
    root: Arc<Mutex<PathBuf>>,
    creds: Arc<Mutex<Option<Credentials>>>,
}

impl Downloader {
    pub fn new(biblio: Arc<Biblio>, root: PathBuf, ctx: egui::Context) -> Self {
        let (wake_tx, wake_rx) = channel::<()>();
        let (ev_tx, ev_rx) = channel::<DlEvent>();
        let queue: Arc<Mutex<VecDeque<Task>>> = Arc::default();
        let current: Current = Arc::default();
        let root = Arc::new(Mutex::new(root));
        let creds: Arc<Mutex<Option<Credentials>>> = Arc::default();
        {
            let (queue, current, root, creds) = (queue.clone(), current.clone(), root.clone(), creds.clone());
            std::thread::Builder::new()
                .name("downloader".into())
                .spawn(move || {
                    while wake_rx.recv().is_ok() {
                        loop {
                            let task = queue.lock().unwrap().pop_front();
                            let Some(task) = task else { break };
                            *current.lock().unwrap() = Some((task.detail.id, task.cancel.clone()));
                            let root = root.lock().unwrap().clone();
                            let send = |e: DlEvent| {
                                let _ = ev_tx.send(e);
                                ctx.request_repaint();
                            };
                            let res = run_task(&biblio, &task, &root, &creds, &send);
                            match res {
                                Ok(book) => send(DlEvent::Done(book)),
                                Err(e) if task.cancel.load(Ordering::SeqCst) => {
                                    log::write(&format!("Stahování „{}“ zrušeno ({e})", task.detail.title));
                                    send(DlEvent::Cancelled { id: task.detail.id })
                                }
                                Err(e) => {
                                    log::write(&format!("Stahování „{}“ selhalo: {e}", task.detail.title));
                                    send(DlEvent::Failed { id: task.detail.id, title: task.detail.title.clone(), error: e })
                                }
                            }
                            *current.lock().unwrap() = None;
                        }
                    }
                })
                .expect("vlákno stahování");
        }
        Downloader { queue, current, wake: wake_tx, events: ev_rx, root, creds }
    }

    pub fn set_root(&self, root: PathBuf) {
        *self.root.lock().unwrap() = root;
    }

    pub fn set_credentials(&self, user: String, pass: String) {
        *self.creds.lock().unwrap() = Some(Credentials { user, pass });
    }

    pub fn enqueue(&self, detail: BookDetail) {
        if self.is_queued(detail.id) {
            return;
        }
        log::write(&format!("Do fronty: {} – {} ({} CD)", detail.author, detail.title, detail.carriers));
        self.queue.lock().unwrap().push_back(Task { detail, cancel: Arc::new(AtomicBool::new(false)) });
        let _ = self.wake.send(());
    }

    pub fn cancel(&self, id: u32) {
        self.queue.lock().unwrap().retain(|t| t.detail.id != id);
        if let Some((cid, flag)) = self.current.lock().unwrap().as_ref()
            && *cid == id {
                flag.store(true, Ordering::SeqCst);
            }
    }

    pub fn is_queued(&self, id: u32) -> bool {
        self.queue.lock().unwrap().iter().any(|t| t.detail.id == id)
            || self.current.lock().unwrap().as_ref().is_some_and(|(c, _)| *c == id)
    }

    pub fn busy(&self) -> bool {
        self.current.lock().unwrap().is_some() || !self.queue.lock().unwrap().is_empty()
    }
}

fn run_task(
    biblio: &Biblio,
    task: &Task,
    root: &Path,
    creds: &Mutex<Option<Credentials>>,
    send: &dyn Fn(DlEvent),
) -> Result<LibBook, String> {
    let d = &task.detail;
    let discs = d.download_links.len() as u32;
    let mut prog = DlProgress {
        id: d.id,
        title: d.title.clone(),
        phase: Phase::LoggingIn,
        disc: 1,
        discs,
        bytes: 0,
        total: None,
        speed: 0.0,
    };

    if !biblio.is_logged_in() {
        send(DlEvent::Progress(prog.clone()));
        let c = creds.lock().unwrap();
        let Some(c) = c.as_ref() else {
            return Err("Pro stahování je nutné se přihlásit – vyplňte e-mail a heslo v Nastavení.".into());
        };
        let r = biblio.login(&c.user, &c.pass);
        send(DlEvent::LoginState(r.is_ok()));
        r?;
    }

    // Detail mohl být načten bez přihlášení – načteme znovu kvůli skutečným odkazům.
    let fresh;
    let d = if d.links_guessed {
        match biblio.detail(d.id) {
            Ok(x) if !x.download_links.is_empty() => {
                fresh = x;
                &fresh
            }
            _ => d,
        }
    } else {
        d
    };
    if d.download_links.is_empty() {
        return Err("Kniha nemá na webu odkazy ke stažení (možná není dostupná ve formátu MP3).".into());
    }
    prog.discs = d.download_links.len() as u32;

    std::fs::create_dir_all(root).map_err(|e| format!("Nelze vytvořit složku knihovny: {e}"))?;
    let tmp = root.join(".stahovani").join(d.id.to_string());
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| format!("Nelze vytvořit dočasnou složku: {e}"))?;

    let folder_name = library::sanitize(&format!("{} - {}", d.author, d.title));
    let staged = tmp.join("kniha");
    std::fs::create_dir_all(&staged).map_err(|e| e.to_string())?;
    let mut disc_list = Vec::new();

    for (i, link) in d.download_links.iter().enumerate() {
        let n = i as u32 + 1;
        prog.disc = n;
        prog.phase = Phase::Downloading;
        prog.bytes = 0;
        prog.total = None;
        send(DlEvent::Progress(prog.clone()));
        let zip_path = tmp.join(format!("cd{n}.zip"));
        let started = Instant::now();
        let mut last_sent = Instant::now();
        let mut on_progress = |done: u64, total: Option<u64>| {
            if last_sent.elapsed().as_millis() > 120 || Some(done) == total {
                last_sent = Instant::now();
                let mut p = prog.clone();
                p.bytes = done;
                p.total = total;
                p.speed = done as f64 / started.elapsed().as_secs_f64().max(0.001);
                send(DlEvent::Progress(p));
            }
        };
        log::write(&format!("Stahuji {link}"));
        let mut res = biblio.download(link, &zip_path, &task.cancel, &mut on_progress);
        if res.as_ref().err().map(String::as_str) == Some("401") {
            // Relace vypršela – přihlásíme se znovu a zkusíme to ještě jednou.
            log::write("Server vyžaduje přihlášení – přihlašuji znovu");
            let saved = creds.lock().unwrap().as_ref().map(|c| (c.user.clone(), c.pass.clone()));
            if let Some((user, pass)) = saved {
                let ok = biblio.login(&user, &pass).is_ok();
                send(DlEvent::LoginState(ok));
                if ok {
                    res = biblio.download(link, &zip_path, &task.cancel, &mut on_progress);
                }
            }
        }
        if res.as_ref().err().map(String::as_str) == Some("404") && d.download_links.len() == 1 && link.contains("-CD1.zip") {
            // Jednodiskové knihy mohou mít název bez „-CD1“.
            let alt = link.replace("-CD1.zip", ".zip");
            res = biblio.download(&alt, &zip_path, &task.cancel, &mut on_progress);
        }
        match res {
            Ok(_) => {}
            Err(e) if e == "404" => return Err(format!("Soubor CD {n} nebyl na webu nalezen.")),
            Err(e) if e == "401" => return Err("Web odmítl stažení – nejste přihlášeni. Zkontrolujte e-mail a heslo v Nastavení.".into()),
            Err(e) => return Err(e),
        }

        prog.phase = Phase::Extracting;
        prog.bytes = 0;
        send(DlEvent::Progress(prog.clone()));
        let out = tmp.join(format!("cd{n}"));
        extract_zip(&zip_path, &out, &task.cancel, |done, total| {
            let mut p = prog.clone();
            p.bytes = done;
            p.total = Some(total);
            send(DlEvent::Progress(p));
        })?;
        let _ = std::fs::remove_file(&zip_path);
        let content = content_root(&out);
        let disc_folder = format!("CD {n}");
        std::fs::rename(&content, staged.join(&disc_folder)).map_err(|e| format!("Přesun souborů selhal: {e}"))?;
        let (size, files) = library::dir_stats(&staged.join(&disc_folder));
        disc_list.push(Disc { number: n, folder: disc_folder, size, files, ..Default::default() });
        log::write(&format!("CD {n}: {files} souborů, {}", crate::util::human_bytes(size)));
    }

    // Hotovo – přesuneme celou knihu na místo (případnou starou verzi nahradíme).
    let target = root.join(&folder_name);
    if target.exists() {
        std::fs::remove_dir_all(&target).map_err(|e| format!("Nelze nahradit starou verzi knihy: {e}"))?;
    }
    std::fs::rename(&staged, &target).map_err(|e| format!("Přesun knihy selhal: {e}"))?;
    let _ = std::fs::remove_dir_all(&tmp);
    let _ = std::fs::remove_dir(root.join(".stahovani"));
    log::write(&format!("Staženo: {} → {}", d.title, target.display()));
    Ok(library::from_detail(d, folder_name, disc_list))
}

/// Najde složku s vlastním obsahem (ZIP často obsahuje jednu obalovou složku).
fn content_root(dir: &Path) -> PathBuf {
    let mut cur = dir.to_path_buf();
    loop {
        let entries: Vec<_> = match std::fs::read_dir(&cur) {
            Ok(rd) => rd.flatten().collect(),
            Err(_) => return cur,
        };
        if entries.len() == 1 && entries[0].path().is_dir() {
            cur = entries[0].path();
        } else {
            return cur;
        }
    }
}

fn extract_zip(zip_path: &Path, out: &Path, cancel: &AtomicBool, mut progress: impl FnMut(u64, u64)) -> Result<(), String> {
    let f = std::fs::File::open(zip_path).map_err(|e| format!("Nelze otevřít ZIP: {e}"))?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("Stažený soubor není platný ZIP: {e}"))?;
    let total = z.len() as u64;
    for i in 0..z.len() {
        if cancel.load(Ordering::SeqCst) {
            return Err("Zrušeno".into());
        }
        let mut entry = z.by_index(i).map_err(|e| format!("Chyba ZIP: {e}"))?;
        // enclosed_name chrání před cestami typu „..\..\“.
        let Some(rel) = entry.enclosed_name() else { continue };
        let path = out.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        } else {
            if let Some(p) = path.parent() {
                std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            let mut w = std::fs::File::create(&path).map_err(|e| format!("Nelze vytvořit {}: {e}", path.display()))?;
            std::io::copy(&mut entry, &mut w).map_err(|e| format!("Rozbalení selhalo: {e}"))?;
        }
        progress(i as u64 + 1, total);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn extract_and_root() {
        let dir = std::env::temp_dir().join(format!("bm_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let zp = dir.join("a.zip");
        {
            let f = std::fs::File::create(&zp).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let o: zip::write::SimpleFileOptions = Default::default();
            w.start_file("MP1234-CD1/01.mp3", o).unwrap();
            w.write_all(b"abc").unwrap();
            w.start_file("MP1234-CD1/02.mp3", o).unwrap();
            w.write_all(b"def").unwrap();
            w.finish().unwrap();
        }
        let out = dir.join("out");
        extract_zip(&zp, &out, &AtomicBool::new(false), |_, _| {}).unwrap();
        let root = content_root(&out);
        assert!(root.ends_with("MP1234-CD1"));
        assert!(root.join("02.mp3").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
