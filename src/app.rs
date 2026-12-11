//! Uživatelské rozhraní: 1) Hledat a stáhnout, 2) Moje knihy, 3) Vypalování.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Align, Align2, Color32, FontId, Frame, Key, Layout, Margin, RichText, Sense, Stroke, Vec2};

use crate::biblio::{self, Biblio, BookDetail, BookRow};
use crate::downloads::{DlEvent, DlProgress, Downloader, Phase};
use crate::imapi::{self, DeviceInfo, MediaInfo};
use crate::jobs::{self, BurnOptions, FsChoice, Job, JobEvent, JobOutcome, Progress, Stage, Verification};
use crate::library::{Library, Settings, VerifySetting};
use crate::log;
use crate::taskbar::{Taskbar, TaskbarState};
use crate::theme::{self, Palette};
use crate::util::{human_bytes, human_duration};

const PAGE: u32 = 100;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Search,
    Library,
    Burn,
    Settings,
    Log,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SearchMode {
    Catalog,
    News,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LibFilter {
    ToBurn,
    Burned,
    All,
}

enum Bg {
    Devices(Result<Vec<DeviceInfo>, String>),
    Media { device_id: String, result: Result<MediaInfo, String>, manual: bool },
    Search { seq: u64, append: bool, result: Result<biblio::SearchPage, String> },
    Detail { id: u32, result: Result<BookDetail, String> },
    Random(Result<BookDetail, String>),
    Feed(Result<Vec<BookRow>, String>),
    Login(Result<(), String>),
    /// Výsledek přiřazení / odebrání značky: ID značek knihy po změně.
    Tag { id: u32, add: bool, name: String, result: Result<Vec<u32>, String> },
    Info(String, bool),
}

struct RunningJob {
    title: String,
    erase: bool,
    verification: Verification,
    progress: Option<Progress>,
    outcome: Option<JobOutcome>,
    cancel: Arc<AtomicBool>,
    cancel_requested: bool,
    confirm_cancel: bool,
    started: Instant,
    /// (kniha, číslo CD) – po úspěchu se označí jako vypálené.
    target: Option<(u32, u32)>,
}

/// Jedna vypalovací mechanika a vše, co se na ní děje.
struct Drive {
    info: DeviceInfo,
    media: Option<MediaInfo>,
    media_loading: bool,
    media_error: Option<String>,
    last_poll: Instant,
    job: Option<RunningJob>,
    job_rx: Option<Receiver<JobEvent>>,
    auto_start_at: Option<Instant>,
    confirm_erase: bool,
}

impl Drive {
    fn new(info: DeviceInfo) -> Self {
        Drive {
            info,
            media: None,
            media_loading: false,
            media_error: None,
            last_poll: Instant::now() - Duration::from_secs(60),
            job: None,
            job_rx: None,
            auto_start_at: None,
            confirm_erase: false,
        }
    }

    fn letter(&self) -> String {
        self.info.drive_letters.first().map(|l| l.trim_end_matches('\\').to_string()).unwrap_or_else(|| "?".into())
    }

    fn running(&self) -> bool {
        self.job.as_ref().is_some_and(|j| j.outcome.is_none())
    }

    /// Proč teď nejde na tuto mechaniku vypálit disk dané velikosti (prázdné = jde).
    fn blockers(&self, size: u64) -> Vec<String> {
        let mut b = Vec::new();
        match &self.media {
            None if self.media_loading => b.push("Zjišťuji disk…".into()),
            None => b.push(self.media_error.clone().unwrap_or_else(|| "Vložte prázdné CD.".into())),
            Some(m) if !m.present => b.push("Vložte prázdné CD.".into()),
            Some(m) if !m.supported || !m.is_blank => b.push(m.message.clone().unwrap_or_else(|| {
                if m.erasable {
                    "Přepisovatelný disk není prázdný – smažte ho, nebo vložte prázdné CD.".into()
                } else {
                    "Disk už obsahuje data – vložte prázdné CD.".into()
                }
            })),
            Some(m) if m.free_bytes > 0 && size > m.free_bytes => {
                b.push(format!("Nevejde se na disk ({} > {}).", human_bytes(size), human_bytes(m.free_bytes)))
            }
            _ => {}
        }
        b
    }
}

type Finished = Vec<(usize, JobOutcome, Option<(u32, u32)>)>;

/// Akce vyvolané na kartě mechaniky (provedou se až po vykreslení).
enum DriveAction {
    Eject(bool),
    Burn(u32),
    AskErase,
    Cancel,
    AskCancel(bool),
    Dismiss,
    ShowLog,
    StopAuto,
}

struct Toast {
    text: String,
    error: bool,
    until: Instant,
}

pub struct BurnApp {
    screen: Screen,
    pal: Palette,
    settings: Settings,
    library: Library,
    biblio: Arc<Biblio>,
    downloader: Downloader,
    login_state: Option<bool>,
    login_busy: bool,
    tag_busy: bool,
    bg_tx: Sender<Bg>,
    bg_rx: Receiver<Bg>,

    // --- hledání ---
    query: String,
    category: u32,
    results: Vec<BookRow>,
    results_total: Option<u32>,
    search_gen: u64,
    search_busy: bool,
    search_error: Option<String>,
    hide_owned: bool,
    selected_row: Option<u32>,
    scroll_to: Option<u32>,
    details: HashMap<u32, BookDetail>,
    detail_busy: Option<u32>,
    /// Podrobnosti knih z knihovny, které se právě načítají na pozadí (pro značky v „Moje knihy“).
    details_loading: HashSet<u32>,
    /// Knihy, jejichž podrobnosti se nepodařilo načíst (nezkouší se pořád dokola).
    details_failed: HashSet<u32>,
    detail_error: Option<String>,
    random_busy: bool,
    search_mode: SearchMode,
    feed_rows: Vec<BookRow>,
    feed_busy: bool,
    feed_error: Option<String>,
    feed_updated: Option<Instant>,
    feed_filter: String,
    /// Nové tituly, které uživatel ještě neviděl (počet se ukazuje v menu).
    new_ids: Vec<u32>,
    /// Tituly označené „NOVÉ“ v seznamu (do konce spuštění aplikace).
    highlight: HashSet<u32>,
    downloads: HashMap<u32, DlProgress>,
    dl_failed: Vec<(u32, String, String)>,

    // --- knihovna ---
    lib_filter: LibFilter,
    lib_query: String,
    confirm_delete: Option<u32>,

    // --- vypalování ---
    burn_book: Option<u32>,
    /// Ručně vybrané CD (jinak se bere první nevypálené).
    burn_disc: Option<u32>,
    drives: Vec<Drive>,
    devices_loading: bool,
    devices_error: Option<String>,
    /// Kniha, u které se po vložení prázdného CD automaticky pokračuje.
    auto_book: Option<u32>,

    // --- nastavení ---
    pw_edit: String,

    toast: Option<Toast>,
    taskbar: Taskbar,
}

impl BurnApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install(&cc.egui_ctx);
        let settings = Settings::load();
        cc.egui_ctx.set_zoom_factor(settings.ui_scale.clamp(0.8, 2.0));
        let hwnd = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            cc.window_handle().ok().and_then(|h| match h.as_raw() {
                RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
                _ => None,
            })
        };
        let mut library = Library::load(&settings.library_dir);
        library.refresh_sizes();
        let biblio = Arc::new(Biblio::new());
        let downloader = Downloader::new(biblio.clone(), settings.library_dir.clone(), cc.egui_ctx.clone());
        let (bg_tx, bg_rx) = channel();
        let has_creds = settings.has_credentials();
        let category = settings.last_category;
        let mut app = BurnApp {
            screen: if has_creds { Screen::Search } else { Screen::Settings },
            pal: Palette::for_dark(cc.egui_ctx.global_style().visuals.dark_mode),
            settings,
            library,
            biblio,
            downloader,
            login_state: None,
            login_busy: false,
            tag_busy: false,
            bg_tx,
            bg_rx,
            query: String::new(),
            category,
            results: Vec::new(),
            results_total: None,
            search_gen: 0,
            search_busy: false,
            search_error: None,
            hide_owned: false,
            selected_row: None,
            scroll_to: None,
            details: HashMap::new(),
            detail_busy: None,
            details_loading: HashSet::new(),
            details_failed: HashSet::new(),
            detail_error: None,
            random_busy: false,
            search_mode: SearchMode::Catalog,
            feed_rows: Vec::new(),
            feed_busy: false,
            feed_error: None,
            feed_updated: None,
            feed_filter: String::new(),
            new_ids: Vec::new(),
            highlight: HashSet::new(),
            downloads: HashMap::new(),
            dl_failed: Vec::new(),
            lib_filter: LibFilter::ToBurn,
            lib_query: String::new(),
            confirm_delete: None,
            burn_book: None,
            burn_disc: None,
            drives: Vec::new(),
            devices_loading: false,
            devices_error: None,
            auto_book: None,
            pw_edit: String::new(),
            toast: None,
            taskbar: Taskbar::new(hwnd),
        };
        // Záznam o aktualizaci – aby bylo v protokolu vidět, kdy se změnila verze.
        let current = crate::util::VERSION;
        if app.settings.last_version != current {
            if app.settings.last_version.is_empty() {
                log::write(&format!("První spuštění verze {current}"));
            } else {
                log::write(&format!("AKTUALIZACE: {} → {current}", app.settings.last_version));
                app.toast = Some(Toast {
                    text: format!("Aktualizováno na verzi {current}. Co je nového: Nastavení → O aplikaci."),
                    error: false,
                    until: Instant::now() + Duration::from_secs(10),
                });
            }
            app.settings.last_version = current.to_string();
            app.settings.save();
        }
        log::write(&format!(
            "{} spuštěn, knihovna: {} ({} knih)",
            crate::util::version_line(),
            app.settings.library_dir.display(),
            app.library.books.len()
        ));
        if has_creds {
            app.downloader.set_credentials(app.settings.username.clone(), app.settings.password());
            app.do_login(&cc.egui_ctx);
        }
        app.refresh_devices(&cc.egui_ctx);
        app.search(&cc.egui_ctx, false);
        app.start_feed_watcher(&cc.egui_ctx);
        app
    }

    fn spawn_bg(&self, ctx: &egui::Context, f: impl FnOnce() -> Bg + Send + 'static) {
        let tx = self.bg_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f());
            ctx.request_repaint();
        });
    }

    fn show_toast(&mut self, text: impl Into<String>, error: bool) {
        self.toast = Some(Toast { text: text.into(), error, until: Instant::now() + Duration::from_secs(6) });
    }

    // ===================================================================
    // Web
    // ===================================================================

    fn do_login(&mut self, ctx: &egui::Context) {
        if self.login_busy || !self.settings.has_credentials() {
            return;
        }
        self.login_busy = true;
        let (b, u, p) = (self.biblio.clone(), self.settings.username.clone(), self.settings.password());
        self.spawn_bg(ctx, move || Bg::Login(b.login(&u, &p)));
    }

    /// Načte podrobnosti knihy na pozadí, aniž by ji vybral v katalogu (značky v „Moje knihy“).
    /// Naráz se načítají nejvýše 3 knihy; importované knihy (ID mimo web) se přeskakují.
    fn ensure_detail(&mut self, ctx: &egui::Context, id: u32) {
        if id >= 3_000_000_000
            || !self.biblio.is_logged_in()
            || self.details.contains_key(&id)
            || self.details_loading.contains(&id)
            || self.details_failed.contains(&id)
            || self.details_loading.len() >= 3
        {
            return;
        }
        self.details_loading.insert(id);
        let b = self.biblio.clone();
        self.spawn_bg(ctx, move || Bg::Detail { id, result: b.detail(id) });
    }

    /// Značky knihy: přiřazené (✕ odebrat) a nabídka dalších k přidání. `compact` = jeden řádek pro karty v „Moje knihy“.
    fn tags_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, id: u32, d: &BookDetail, compact: bool) {
        let pal = self.pal;
        let mut tag_action: Option<(biblio::Tag, bool)> = None;
        if !compact {
            ui.label(RichText::new("Značky").font(theme::bold(14.0)));
        }
        if !self.biblio.is_logged_in() {
            if !compact {
                ui.label(RichText::new("Značky se zobrazují a přidávají po přihlášení (Nastavení).").color(pal.muted));
            }
        } else if d.user_tags.is_empty() {
            if compact {
                ui.label(RichText::new("Na účtu nemáte žádné značky – vytvoříte je na webu v „Moje značky“.").size(12.5).color(pal.muted));
            } else {
                ui.label(RichText::new("Na účtě nemáte žádné značky. Nejdřív je vytvořte v sekci „Moje značky“ na webu Biblio.").color(pal.muted));
                ui.hyperlink_to("Otevřít Moje značky ↗", format!("{}/biblio/my-tags", biblio::BASE));
            }
        } else {
            let free: Vec<biblio::Tag> = d.user_tags.iter().filter(|t| !d.tags.contains(t)).cloned().collect();
            let busy = self.tag_busy;
            let draw_assigned = |ui: &mut egui::Ui, action: &mut Option<(biblio::Tag, bool)>| {
                for t in &d.tags {
                    let b = ui.add_enabled(!busy, theme::secondary_button(&format!("{}  ✕", t.name)));
                    if b.on_hover_text("Odebrat značku").clicked() {
                        *action = Some((t.clone(), false));
                    }
                }
            };
            let draw_free = |ui: &mut egui::Ui, action: &mut Option<(biblio::Tag, bool)>| {
                for t in &free {
                    let b = ui.add_enabled(!busy, theme::secondary_button(&format!("+ {}", t.name)));
                    if b.on_hover_text("Přidat značku").clicked() {
                        *action = Some((t.clone(), true));
                    }
                }
            };
            if compact {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Značky:").size(13.0).color(pal.muted));
                    if d.tags.is_empty() {
                        ui.label(RichText::new("žádné").size(13.0).color(pal.muted));
                    }
                    draw_assigned(ui, &mut tag_action);
                    draw_free(ui, &mut tag_action);
                });
            } else {
                if d.tags.is_empty() {
                    ui.label(RichText::new("Kniha nemá žádnou značku.").color(pal.muted));
                }
                ui.horizontal_wrapped(|ui| draw_assigned(ui, &mut tag_action));
                if !free.is_empty() {
                    ui.label(RichText::new("Přidat značku:").color(pal.muted));
                    ui.horizontal_wrapped(|ui| draw_free(ui, &mut tag_action));
                }
            }
        }
        if let Some((t, add)) = tag_action {
            self.change_tag(ctx, id, t, add);
        }
    }

    /// Přiřadí knize značku z účtu (`add`) nebo ji odebere; výsledek přijde jako `Bg::Tag`.
    fn change_tag(&mut self, ctx: &egui::Context, book: u32, tag: biblio::Tag, add: bool) {
        if self.tag_busy {
            return;
        }
        self.tag_busy = true;
        let b = self.biblio.clone();
        self.spawn_bg(ctx, move || {
            let result = b.set_tag(book, tag.id, add);
            Bg::Tag { id: book, add, name: tag.name, result }
        });
    }

    fn search(&mut self, ctx: &egui::Context, append: bool) {
        self.search_gen += 1;
        self.search_busy = true;
        self.search_error = None;
        let seq = self.search_gen;
        let offset = if append { self.results.len() as u32 } else { 0 };
        let (b, q) = (self.biblio.clone(), self.query.clone());
        // Text hledáme v celém katalogu, pokud je vybráno „Všechny knihy“.
        let cat = if q.trim().is_empty() || self.category != 259 { Some(self.category) } else { None };
        self.spawn_bg(ctx, move || Bg::Search { seq, append, result: b.search(&q, cat, offset, PAGE) });
    }

    /// Načte RSS kanál hned po startu a pak každou hodinu (kanál má `ttl` 60 minut).
    fn start_feed_watcher(&mut self, ctx: &egui::Context) {
        self.feed_busy = true;
        let (b, tx, ctx) = (self.biblio.clone(), self.bg_tx.clone(), ctx.clone());
        let _ = std::thread::Builder::new().name("feed-watcher".into()).spawn(move || {
            loop {
                let res = b.feed();
                if let Err(e) = &res {
                    log::write(&format!("RSS kanál: {e}"));
                }
                if tx.send(Bg::Feed(res)).is_err() {
                    return; // aplikace skončila
                }
                ctx.request_repaint();
                std::thread::sleep(Duration::from_secs(3600));
            }
        });
    }

    fn refresh_feed(&mut self, ctx: &egui::Context) {
        if self.feed_busy {
            return;
        }
        self.feed_busy = true;
        let b = self.biblio.clone();
        self.spawn_bg(ctx, move || Bg::Feed(b.feed()));
    }

    /// Zpracuje nově načtený RSS kanál a zjistí, které tituly jsou nové.
    fn on_feed(&mut self, rows: Vec<BookRow>) {
        self.feed_busy = false;
        self.feed_error = None;
        self.feed_updated = Some(Instant::now());
        let ids: Vec<u32> = rows.iter().map(|r| r.id).collect();
        match self.settings.seen_news.clone() {
            // První načtení = základ. Všechno, co v kanálu je, se bere jako známé.
            None => {
                log::write(&format!("RSS kanál: první načtení, {} titulů MP3 (základ)", ids.len()));
                self.settings.seen_news = Some(ids);
                self.settings.save();
            }
            Some(seen) => {
                let owned: HashSet<u32> = self.library.books.iter().map(|b| b.id).collect();
                let mut added = 0;
                for id in &ids {
                    if !seen.contains(id) && !owned.contains(id) && !self.new_ids.contains(id) && !self.highlight.contains(id) {
                        self.new_ids.push(*id);
                        added += 1;
                    }
                }
                // Seznam viděných se čistí od titulů, které z kanálu už vypadly.
                let pruned: Vec<u32> = seen.iter().copied().filter(|i| ids.contains(i)).collect();
                if pruned.len() != seen.len() {
                    self.settings.seen_news = Some(pruned);
                    self.settings.save();
                }
                if added > 0 {
                    log::write(&format!("RSS kanál: {added} nových titulů MP3"));
                    let viewing = self.screen == Screen::Search && self.search_mode == SearchMode::News;
                    if !viewing {
                        self.show_toast(format!("Nové audioknihy v Biblio: {added}. Najdete je v Hledat a stáhnout → Novinky."), false);
                    }
                }
            }
        }
        self.feed_rows = rows;
    }

    /// Při zobrazení Novinek se nové tituly označí jako viděné (a v seznamu zůstanou označené „NOVÉ“).
    fn acknowledge_news(&mut self) {
        if self.feed_rows.is_empty() {
            return;
        }
        self.highlight.extend(self.new_ids.drain(..));
        let ids: Vec<u32> = self.feed_rows.iter().map(|r| r.id).collect();
        let up_to_date = self.settings.seen_news.as_ref().is_some_and(|s| ids.iter().all(|i| s.contains(i)));
        if !up_to_date && self.settings.seen_news.is_some() {
            self.settings.seen_news = Some(ids);
            self.settings.save();
        }
    }

    /// Kolik nových titulů čeká (bez těch, které už v knihovně jsou).
    fn new_count(&self) -> usize {
        self.new_ids.iter().filter(|id| self.library.get(**id).is_none()).count()
    }

    fn load_detail(&mut self, ctx: &egui::Context, id: u32) {
        self.selected_row = Some(id);
        self.detail_error = None;
        if self.details.contains_key(&id) || self.detail_busy == Some(id) {
            return;
        }
        self.detail_busy = Some(id);
        let b = self.biblio.clone();
        self.spawn_bg(ctx, move || Bg::Detail { id, result: b.detail(id) });
    }

    fn random_book(&mut self, ctx: &egui::Context) {
        if self.results.is_empty() || self.random_busy {
            return;
        }
        self.random_busy = true;
        let owned: Vec<u32> = self.library.books.iter().map(|b| b.id).collect();
        let mut candidates: Vec<u32> = self.results.iter().map(|r| r.id).filter(|id| !owned.contains(id)).collect();
        let mut seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(7) | 1;
        for i in (1..candidates.len()).rev() {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            candidates.swap(i, (seed % (i as u64 + 1)) as usize);
        }
        let b = self.biblio.clone();
        self.spawn_bg(ctx, move || {
            // Hledáme knihu, kterou web neoznačuje jako přečtenou (max. 12 pokusů).
            let mut last = Err("Nebyla nalezena žádná kniha, kterou ještě nemáte.".to_string());
            for id in candidates.into_iter().take(12) {
                match b.detail(id) {
                    Ok(d) if !d.marked_read => return Bg::Random(Ok(d)),
                    Ok(d) => last = Ok(d),
                    Err(e) => last = Err(e),
                }
            }
            Bg::Random(last)
        });
    }

    fn start_download(&mut self, d: BookDetail) {
        if !self.settings.has_credentials() {
            self.show_toast("Nejdřív vyplňte přihlašovací údaje v Nastavení.", true);
            self.screen = Screen::Settings;
            return;
        }
        self.dl_failed.retain(|(id, _, _)| *id != d.id);
        self.downloads.insert(
            d.id,
            DlProgress { id: d.id, title: d.title.clone(), phase: Phase::Waiting, disc: 0, discs: d.carriers, bytes: 0, total: None, speed: 0.0 },
        );
        self.downloader.enqueue(d);
    }

    // ===================================================================
    // Mechanika a médium
    // ===================================================================

    fn refresh_devices(&mut self, ctx: &egui::Context) {
        if self.devices_loading || self.job_running() {
            return;
        }
        self.devices_loading = true;
        self.spawn_bg(ctx, || {
            let res = (|| {
                let _com = imapi::ComApartment::mta().map_err(|e| imapi::describe_error(&e))?;
                imapi::enumerate_devices().map_err(|e| imapi::describe_error(&e))
            })();
            let res = if crate::demo::enabled() { Ok(crate::demo::devices()) } else { res };
            match &res {
                Ok(d) => {
                    log::write(&format!("Nalezeno mechanik: {}", d.len()));
                    for dev in d {
                        log::write(&format!(
                            "  {} | zápis: {} | profily: {} | rev {}",
                            dev.display_name(),
                            dev.can_write,
                            dev.supported_profiles.join(", "),
                            dev.revision
                        ));
                    }
                }
                Err(e) => log::write(&format!("Chyba při hledání mechanik: {e}")),
            }
            Bg::Devices(res)
        });
    }

    fn detect_media(&mut self, ctx: &egui::Context, idx: usize, manual: bool) {
        let Some(d) = self.drives.get_mut(idx) else { return };
        if d.media_loading || d.running() {
            return;
        }
        d.media_loading = true;
        d.last_poll = Instant::now();
        let (id, letter) = (d.info.id.clone(), d.letter());
        self.spawn_bg(ctx, move || {
            if crate::demo::is_demo(&id) {
                return Bg::Media { result: Ok(crate::demo::media(&id)), device_id: id, manual };
            }
            let result = (|| {
                let _com = imapi::ComApartment::mta().map_err(|e| imapi::describe_error(&e))?;
                imapi::detect_media(&id).map_err(|e| imapi::describe_error(&e))
            })();
            if manual {
                match &result {
                    Ok(m) => log::write(&format!(
                        "[{letter}] Médium: {} | přítomno {} | prázdné {} | data {} ({}) | stav [{}] | volno {} / {}",
                        m.media_type,
                        m.present,
                        m.is_blank,
                        m.has_data,
                        m.volume_label,
                        m.status.join(", "),
                        m.free_bytes,
                        m.total_bytes
                    )),
                    Err(e) => log::write(&format!("[{letter}] Detekce média selhala: {e}")),
                }
            }
            Bg::Media { device_id: id, result, manual }
        });
    }

    fn eject(&mut self, ctx: &egui::Context, idx: usize, eject: bool) {
        let Some(d) = self.drives.get_mut(idx) else { return };
        d.media = None;
        d.last_poll = Instant::now();
        let id = d.info.id.clone();
        self.spawn_bg(ctx, move || {
            if crate::demo::is_demo(&id) {
                crate::demo::eject(&id);
                return Bg::Info(String::new(), false);
            }
            let res = (|| {
                let _com = imapi::ComApartment::mta()?;
                if eject { imapi::eject(&id) } else { imapi::close_tray(&id) }
            })();
            match res {
                Ok(()) => Bg::Info(String::new(), false),
                Err(e) => Bg::Info(format!("Mechanika: {}", imapi::describe_error(&e)), true),
            }
        });
    }

    // ===================================================================
    // Události z vláken
    // ===================================================================

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.bg_rx.try_recv() {
            match ev {
                Bg::Devices(res) => {
                    self.devices_loading = false;
                    match res {
                        Ok(list) => {
                            self.devices_error = None;
                            let mut old = std::mem::take(&mut self.drives);
                            self.drives = list
                                .into_iter()
                                .filter(|d| d.can_write)
                                .map(|info| match old.iter().position(|o| o.info.id == info.id) {
                                    Some(pos) => {
                                        let mut o = old.remove(pos);
                                        o.info = info;
                                        o
                                    }
                                    None => Drive::new(info),
                                })
                                .collect();
                            for i in 0..self.drives.len() {
                                self.detect_media(ctx, i, true);
                            }
                        }
                        Err(e) => {
                            self.drives.clear();
                            self.devices_error = Some(e);
                        }
                    }
                }
                Bg::Media { device_id, result, manual } => {
                    let Some(d) = self.drives.iter_mut().find(|d| d.info.id == device_id) else { continue };
                    d.media_loading = false;
                    match result {
                        Ok(m) => {
                            let was_present = d.media.as_ref().is_some_and(|o| o.present);
                            if m.present && !was_present && !manual {
                                let what = if m.is_blank { "prázdné" } else if m.has_data { "s daty" } else { "nepoužitelné" };
                                log::write(&format!("[{}] Vloženo médium: {} ({what}, {} volno)", d.letter(), m.media_type, m.free_bytes));
                            }
                            // Nový prázdný disk → výsledek minulého vypalování už není potřeba.
                            if m.present && m.is_blank && d.job.as_ref().is_some_and(|j| j.outcome.is_some()) {
                                d.job = None;
                            }
                            if !(m.present && m.is_blank) {
                                d.auto_start_at = None;
                            }
                            d.media = Some(m);
                            d.media_error = None;
                        }
                        Err(e) => {
                            d.media = None;
                            d.media_error = Some(e);
                        }
                    }
                }
                Bg::Search { seq, append, result } => {
                    if seq != self.search_gen {
                        continue;
                    }
                    self.search_busy = false;
                    match result {
                        Ok(p) => {
                            if !append {
                                self.results.clear();
                            }
                            for r in p.rows {
                                if !self.results.iter().any(|x| x.id == r.id) {
                                    self.results.push(r);
                                }
                            }
                            self.results_total = p.total.or(Some(self.results.len() as u32));
                        }
                        Err(e) => self.search_error = Some(e),
                    }
                }
                Bg::Detail { id, result } => {
                    if self.detail_busy == Some(id) {
                        self.detail_busy = None;
                    }
                    self.details_loading.remove(&id);
                    match result {
                        Ok(d) => {
                            self.details_failed.remove(&id);
                            self.details.insert(id, d);
                        }
                        Err(e) => {
                            self.details_failed.insert(id);
                            if self.selected_row == Some(id) {
                                self.detail_error = Some(e);
                            }
                        }
                    }
                }
                Bg::Random(res) => {
                    self.random_busy = false;
                    match res {
                        Ok(d) => {
                            let id = d.id;
                            if d.marked_read {
                                self.show_toast("Zkoušené knihy už byly přečtené – zobrazuji poslední z nich.", false);
                            }
                            self.details.insert(id, d);
                            self.selected_row = Some(id);
                            self.detail_error = None;
                            self.scroll_to = Some(id);
                        }
                        Err(e) => self.show_toast(e, true),
                    }
                }
                Bg::Feed(res) => match res {
                    Ok(rows) => self.on_feed(rows),
                    Err(e) => {
                        self.feed_busy = false;
                        self.feed_error = Some(e);
                    }
                },
                Bg::Login(res) => {
                    self.login_busy = false;
                    self.login_state = Some(res.is_ok());
                    match res {
                        // Detaily načtené bez přihlášení neobsahují značku „přečteno“ – načteme je znovu.
                        Ok(()) => {
                            self.details.clear();
                            self.details_failed.clear();
                        }
                        Err(e) => self.show_toast(e, true),
                    }
                }
                Bg::Tag { id, add, name, result } => {
                    self.tag_busy = false;
                    match result {
                        Ok(ids) => {
                            if let Some(d) = self.details.get_mut(&id) {
                                d.tags = d.user_tags.iter().filter(|t| ids.contains(&t.id)).cloned().collect();
                                d.marked_read = d.tags.iter().any(|t| t.name.trim().to_lowercase() == biblio::READ_TAG);
                            }
                            let msg = if add { format!("Značka „{name}“ přidána.") } else { format!("Značka „{name}“ odebrána.") };
                            self.show_toast(msg, false);
                        }
                        Err(e) => self.show_toast(e, true),
                    }
                }
                Bg::Info(t, err) => {
                    if !t.is_empty() {
                        self.show_toast(t, err);
                    }
                }
            }
        }

        while let Ok(ev) = self.downloader.events.try_recv() {
            match ev {
                DlEvent::Progress(p) => {
                    self.downloads.insert(p.id, p);
                }
                DlEvent::Done(book) => {
                    self.downloads.remove(&book.id);
                    self.show_toast(format!("Staženo: {} ({} CD)", book.title, book.discs.len()), false);
                    self.library.upsert(book);
                }
                DlEvent::Failed { id, title, error } => {
                    self.downloads.remove(&id);
                    self.dl_failed.push((id, title, error));
                }
                DlEvent::Cancelled { id } => {
                    self.downloads.remove(&id);
                }
                DlEvent::LoginState(ok) => self.login_state = Some(ok),
            }
        }
        let dl = &self.downloader;
        self.downloads.retain(|id, _| dl.is_queued(*id));

        // Vypalovací úlohy (každá mechanika má svou)
        let mut finished: Finished = Vec::new();
        for (i, d) in self.drives.iter_mut().enumerate() {
            if let (Some(rx), Some(job)) = (&d.job_rx, &mut d.job) {
                while let Ok(ev) = rx.try_recv() {
                    match ev {
                        JobEvent::Progress(p) => job.progress = Some(p),
                        JobEvent::Finished(o) => {
                            job.outcome = Some(o.clone());
                            finished.push((i, o, job.target));
                        }
                    }
                }
            }
        }
        for (i, outcome, target) in finished {
            let d = &mut self.drives[i];
            d.job_rx = None;
            d.media = None;
            d.last_poll = Instant::now();
            match (&outcome, target) {
                (JobOutcome::Success(_), Some((book, disc))) => {
                    self.library.mark_burned(book, disc);
                    if self.library.get(book).is_some_and(|b| b.fully_burned()) && !self.drives.iter().any(|d| d.running()) {
                        if self.auto_book == Some(book) {
                            self.auto_book = None;
                        }
                        let title = self.library.get(book).map(|b| b.title.clone()).unwrap_or_default();
                        self.show_toast(format!("Celá kniha „{title}“ je vypálená 🎉"), false);
                    }
                }
                (JobOutcome::Success(m), None) => self.show_toast(m.clone(), false),
                _ => {}
            }
        }

        // Sledování vložení disků (na obrazovce Vypalování, jen u nečinných mechanik).
        if self.screen == Screen::Burn {
            for i in 0..self.drives.len() {
                let d = &self.drives[i];
                if d.running() || d.media_loading {
                    continue;
                }
                let ready = d.media.as_ref().is_some_and(|m| m.present && m.is_blank);
                let every = Duration::from_secs(if ready { 8 } else { 3 });
                if d.last_poll.elapsed() > every {
                    self.detect_media(ctx, i, false);
                }
            }
            if !self.drives.is_empty() {
                ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
        if self.job_running() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        if !self.downloads.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(300));
        }
    }

    // ===================================================================
    // Vypalování
    // ===================================================================

    /// CD, která se právě vypalují (na kterékoli mechanice).
    fn discs_in_progress(&self, book: u32) -> Vec<u32> {
        self.drives
            .iter()
            .filter(|d| d.running())
            .filter_map(|d| d.job.as_ref().and_then(|j| j.target))
            .filter(|(b, _)| *b == book)
            .map(|(_, n)| n)
            .collect()
    }

    /// Které CD knihy se má vypálit jako další.
    fn next_disc(&self, book: u32) -> Option<u32> {
        let b = self.library.get(book)?;
        let busy = self.discs_in_progress(book);
        if let Some(n) = self.burn_disc
            && !busy.contains(&n) && b.discs.iter().any(|d| d.number == n) {
                return Some(n);
            }
        b.discs.iter().find(|d| d.burn_count == 0 && !busy.contains(&d.number)).map(|d| d.number)
    }

    fn start_burn(&mut self, ctx: &egui::Context, idx: usize, book_id: u32, disc_no: u32) {
        let Some(drive) = self.drives.get(idx) else { return };
        let (dev, letter) = (drive.info.id.clone(), drive.letter());
        let Some(book) = self.library.get(book_id).cloned() else { return };
        let Some(disc) = book.discs.iter().find(|d| d.number == disc_no).cloned() else { return };
        let dir = self.library.disc_dir(&book, &disc);
        if !dir.exists() {
            self.show_toast(format!("Složka s CD nebyla nalezena: {}", dir.display()), true);
            return;
        }
        let verification = self.settings.verify.to_job();
        let opts = BurnOptions {
            device_id: dev,
            verification,
            // Disk se uzavře, aby ho přečetl každý přehrávač.
            close_media: true,
            eject: self.settings.eject_after_burn,
            write_speed: None,
        };
        let job = Job::BurnData {
            opts,
            items: vec![jobs::SourceItem { path: dir, is_dir: true, contents_only: true }],
            label: book.volume_label(disc_no),
            fs: FsChoice::IsoJoliet,
            total_bytes: disc.size,
        };
        let title = if book.discs.len() > 1 { format!("CD {} z {}", disc_no, book.discs.len()) } else { "CD".to_string() };
        self.burn_disc = None;
        if book.discs.len() > 1 {
            self.auto_book = Some(book_id);
        }
        self.launch_job(ctx, idx, &letter, job, title, false, verification, Some((book_id, disc_no)));
    }

    fn start_erase(&mut self, ctx: &egui::Context, idx: usize) {
        let Some(drive) = self.drives.get(idx) else { return };
        let (dev, letter) = (drive.info.id.clone(), drive.letter());
        let job = Job::Erase { device_id: dev, full: false, eject: false };
        self.launch_job(ctx, idx, &letter, job, "Mazání disku".into(), true, Verification::None, None);
    }

    #[allow(clippy::too_many_arguments)]
    fn launch_job(
        &mut self,
        ctx: &egui::Context,
        idx: usize,
        letter: &str,
        job: Job,
        title: String,
        erase: bool,
        verification: Verification,
        target: Option<(u32, u32)>,
    ) {
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let d = &mut self.drives[idx];
        d.job = Some(RunningJob {
            title,
            erase,
            verification,
            progress: None,
            outcome: None,
            cancel: cancel.clone(),
            cancel_requested: false,
            confirm_cancel: false,
            started: Instant::now(),
            target,
        });
        d.job_rx = Some(rx);
        d.auto_start_at = None;
        if crate::demo::is_demo(&d.info.id) {
            crate::demo::spawn_job(job, tx, ctx.clone(), cancel);
        } else {
            jobs::spawn_tagged(job, letter, tx, ctx.clone(), cancel);
        }
    }

    fn job_running(&self) -> bool {
        self.drives.iter().any(|d| d.running())
    }

    fn go_burn(&mut self, book: u32) {
        if self.burn_book != Some(book) {
            self.auto_book = None;
        }
        self.burn_book = Some(book);
        self.burn_disc = None;
        self.screen = Screen::Burn;
        for d in self.drives.iter_mut() {
            d.last_poll = Instant::now() - Duration::from_secs(60);
        }
    }

    // ===================================================================
    // Hlavička a navigace
    // ===================================================================

    fn header(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            theme::logo(ui, 32.0, pal.accent);
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.label(RichText::new("Audioknihy na CD").font(theme::bold(19.0)));
                ui.label(RichText::new("Stažení z Biblio a vypálení bez přetahování souborů").size(12.0).color(pal.muted));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (txt, col) = match (self.login_busy, self.login_state) {
                    (true, _) => ("Přihlašuji…".to_string(), pal.muted),
                    (_, Some(true)) => (format!("Přihlášen: {}", self.settings.username), pal.ok),
                    (_, Some(false)) => ("Přihlášení selhalo".to_string(), pal.error),
                    _ if !self.settings.has_credentials() => ("Nepřihlášen – nastavit".to_string(), pal.warn),
                    _ => ("Nepřihlášen".to_string(), pal.muted),
                };
                let r = ui.add(egui::Button::new(RichText::new(format!("●  {txt}")).color(col)).frame(false));
                if r.on_hover_text("Přihlášení k webu Biblio – otevře Nastavení").clicked() {
                    self.screen = Screen::Settings;
                }
            });
        });
    }

    fn nav(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        ui.add_space(8.0);
        let to_burn = self.library.books.iter().filter(|b| !b.fully_burned()).count();
        let dl = self.downloads.len();
        let items = [
            (Screen::Search, "🔍", "Hledat a stáhnout", if dl > 0 {
                    format!("Stahuji {dl}…")
                } else if self.new_count() > 0 {
                    format!("★ {}", czech_new_titles(self.new_count()))
                } else {
                    "Katalog Biblio".into()
                }),
            (
                Screen::Library,
                "📚",
                "Moje knihy",
                if to_burn > 0 { format!("{to_burn} k vypálení") } else { format!("{} knih", self.library.books.len()) },
            ),
            (Screen::Burn, "💿", "Vypalování", match self.drives.iter().filter(|d| d.running()).count() {
                0 => "Nahrát na CD".into(),
                1 => "Vypaluji…".into(),
                n => format!("Vypaluji na {n} mechanikách…"),
            }),
        ];
        for (i, (s, icon, title, sub)) in items.iter().enumerate() {
            let r = theme::nav_item(ui, pal, self.screen == *s, icon, title, sub).on_hover_text(format!("Klávesa F{}", i + 1));
            if r.clicked() {
                self.screen = *s;
            }
            ui.add_space(4.0);
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(6.0);
            let v = ui
                .add(egui::Label::new(RichText::new(format!("verze {}", crate::util::VERSION)).size(11.0).color(pal.muted)).sense(Sense::click()))
                .on_hover_text(format!("Sestaveno {}
Kliknutím zobrazíte historii změn", crate::util::BUILD_DATE));
            if v.clicked() {
                self.screen = Screen::Settings;
            }
            ui.add_space(6.0);
            if theme::nav_item(ui, pal, self.screen == Screen::Log, "📋", "Protokol", "Diagnostika").clicked() {
                self.screen = Screen::Log;
            }
            ui.add_space(4.0);
            if theme::nav_item(ui, pal, self.screen == Screen::Settings, "⚙", "Nastavení", "Přihlášení, složka").clicked() {
                self.screen = Screen::Settings;
            }
        });
    }

    // ===================================================================
    // 1) Hledat a stáhnout
    // ===================================================================

    fn search_view(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();

        if self.search_mode == SearchMode::News {
            self.acknowledge_news();
            ctx.request_repaint_after(Duration::from_secs(30));
        }
        ui.horizontal(|ui| {
            if theme::tab(ui, pal, self.search_mode == SearchMode::Catalog, "📚  Katalog").clicked() && self.search_mode != SearchMode::Catalog {
                self.search_mode = SearchMode::Catalog;
                self.selected_row = None;
            }
            let n = self.new_count();
            let label = if n > 0 { format!("★  Novinky ({n})") } else { "★  Novinky".to_string() };
            if theme::tab(ui, pal, self.search_mode == SearchMode::News, &label)
                .on_hover_text("Nové audioknihy z RSS kanálu Biblio")
                .clicked()
                && self.search_mode != SearchMode::News
            {
                self.search_mode = SearchMode::News;
                self.selected_row = None;
                if self.feed_rows.is_empty() || self.feed_updated.is_none_or(|t| t.elapsed() > Duration::from_secs(900)) {
                    self.refresh_feed(&ctx);
                }
            }
        });
        ui.add_space(8.0);

        if self.search_mode == SearchMode::News {
            self.news_controls(ui);
        } else {
        theme::card(ui, pal, |ui| {
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 500.0).max(200.0);
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text("Název knihy nebo autor…")
                        .desired_width(w)
                        .font(FontId::proportional(17.0))
                        .margin(Margin::symmetric(10, 8)),
                );
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if ui.add(theme::primary_button("🔍  Hledat", pal).min_size(Vec2::new(110.0, 38.0))).clicked() || enter {
                    self.selected_row = None;
                    self.search(&ctx, false);
                }
                let prev = self.category;
                let cat_name = biblio::CATEGORIES.iter().find(|c| c.1 == self.category).map(|c| c.0).unwrap_or("Kategorie");
                egui::ComboBox::from_id_salt("cat").width(170.0).selected_text(RichText::new(cat_name).size(15.0)).show_ui(ui, |ui| {
                    for (name, id) in biblio::CATEGORIES {
                        ui.selectable_value(&mut self.category, *id, *name);
                    }
                });
                if prev != self.category {
                    self.settings.last_category = self.category;
                    self.settings.save();
                    self.selected_row = None;
                    self.search(&ctx, false);
                }
                let rl = if self.random_busy { "Vybírám…" } else { "🎲  Náhodná kniha" };
                let rb = ui.add_enabled(!self.results.is_empty() && !self.random_busy, theme::secondary_button_big(rl).min_size(Vec2::new(160.0, 38.0)));
                if rb.on_hover_text("Vybere náhodnou knihu z výsledků, kterou ještě nemáte a web ji neoznačuje jako přečtenou").clicked() {
                    self.random_book(&ctx);
                }
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.hide_owned, "Skrýt knihy, které už mám");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.search_busy {
                        ui.label(RichText::new("Načítám katalog…").color(pal.muted));
                        ui.spinner();
                    } else if let Some(t) = self.results_total {
                        ui.label(RichText::new(format!("Nalezeno {t} knih (zobrazeno {})", self.results.len())).color(pal.muted));
                    }
                });
            });
        });
        }
        ui.add_space(10.0);

        if !self.downloads.is_empty() || !self.dl_failed.is_empty() {
            egui::Panel::bottom("dl_panel").frame(Frame::NONE).show_separator_line(false).show(ui, |ui| {
                ui.add_space(10.0);
                self.download_panel(ui);
            });
        }
        egui::Panel::right("detail")
            .exact_size(400.0)
            .resizable(false)
            .frame(Frame::NONE.inner_margin(Margin { left: 12, ..Default::default() }))
            .show_separator_line(false)
            .show(ui, |ui| self.detail_panel(ui));
        egui::CentralPanel::no_frame().show(ui, |ui| self.results_list(ui));
    }

    /// Ovládání karty „Novinky“: filtr titulů, obnovení a stav kanálu.
    fn news_controls(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        theme::card(ui, pal, |ui| {
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 190.0).max(200.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.feed_filter)
                        .hint_text("Filtrovat novinky podle názvu nebo autora…")
                        .desired_width(w)
                        .font(FontId::proportional(17.0))
                        .margin(Margin::symmetric(10, 8)),
                );
                if !self.feed_filter.is_empty() && ui.add(theme::icon_button("✕", "Zrušit filtr")).clicked() {
                    self.feed_filter.clear();
                }
                let rl = if self.feed_busy { "Načítám…" } else { "⟳  Obnovit" };
                if ui
                    .add_enabled(!self.feed_busy, theme::secondary_button_big(rl).min_size(Vec2::new(130.0, 38.0)))
                    .on_hover_text("Znovu načíst RSS kanál Biblio (jinak se obnovuje sám každou hodinu)")
                    .clicked()
                {
                    self.refresh_feed(&ctx);
                }
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.hide_owned, "Skrýt knihy, které už mám");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.feed_busy {
                        ui.spinner();
                    } else if let (Some(_), Some(t)) = (&self.feed_error, self.feed_updated) {
                        let min = t.elapsed().as_secs() / 60;
                        ui.label(RichText::new(format!("⚠  Obnovení selhalo – zobrazeny novinky načtené před {min} min")).color(pal.warn))
                            .on_hover_text(self.feed_error.clone().unwrap_or_default());
                    } else if let Some(t) = self.feed_updated {
                        let min = t.elapsed().as_secs() / 60;
                        let ago = if min == 0 { "právě teď".to_string() } else { format!("před {min} min") };
                        ui.label(RichText::new(format!("{} audioknih z RSS · aktualizováno {ago}", self.feed_rows.len())).color(pal.muted));
                    }
                });
            });
        });
    }

    fn results_list(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        let news = self.search_mode == SearchMode::News;
        // Neúspěšné obnovení RSS nesmí schovat už načtený seznam – chyba se pak ukáže jen ve stavovém řádku.
        let error = if news { self.feed_error.clone().filter(|_| self.feed_rows.is_empty()) } else { self.search_error.clone() };
        if let Some(e) = error {
            theme::card(ui, pal, |ui| {
                ui.label(RichText::new(format!("⚠  {e}")).color(pal.error));
                if ui.button("Zkusit znovu").clicked() {
                    if news {
                        self.refresh_feed(&ctx);
                    } else {
                        self.search(&ctx, false);
                    }
                }
            });
            return;
        }
        let owned: HashMap<u32, bool> = self.library.books.iter().map(|b| (b.id, b.fully_burned())).collect();
        let source: &[BookRow] = if news { &self.feed_rows } else { &self.results };
        let filter = self.feed_filter.trim().to_lowercase();
        let rows: Vec<BookRow> = source
            .iter()
            .filter(|r| !self.hide_owned || !owned.contains_key(&r.id))
            .filter(|r| !news || filter.is_empty() || r.title.to_lowercase().contains(&filter) || r.author.to_lowercase().contains(&filter))
            .cloned()
            .collect();
        let busy = if news { self.feed_busy } else { self.search_busy };
        let scroll_to = self.scroll_to.take();
        let mut clicked = None;
        let mut load_more = false;
        Frame::new().fill(pal.panel).stroke(Stroke::new(1.0, pal.border)).corner_radius(10).inner_margin(Margin::same(6)).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            if rows.is_empty() {
                ui.centered_and_justified(|ui| {
                    let t = if busy {
                        "Načítám…"
                    } else if news {
                        "V novinkách nic takového není. Zkuste zrušit filtr."
                    } else {
                        "Nic nenalezeno. Zkuste jiný název nebo kategorii."
                    };
                    ui.label(RichText::new(t).size(16.0).color(pal.muted));
                });
                return;
            }
            let row_h = 54.0;
            let more = !news && self.results_total.is_some_and(|t| (self.results.len() as u32) < t);
            let n = rows.len() + usize::from(more);
            let mut sa = egui::ScrollArea::vertical().auto_shrink([false, false]);
            if let Some(pos) = scroll_to.and_then(|id| rows.iter().position(|r| r.id == id)) {
                sa = sa.vertical_scroll_offset((pos as f32 * row_h - 120.0).max(0.0));
            }
            sa.show_rows(ui, row_h, n, |ui, range| {
                for i in range {
                    if i >= rows.len() {
                        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::hover());
                        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(8.0)).layout(Layout::left_to_right(Align::Center)));
                        if busy {
                            child.spinner();
                        } else if child.add(theme::secondary_button("Načíst další knihy…")).clicked() {
                            load_more = true;
                        }
                        continue;
                    }
                    let r = &rows[i];
                    let selected = self.selected_row == Some(r.id);
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
                    let bg = if selected {
                        pal.accent_soft
                    } else if resp.hovered() {
                        pal.hover
                    } else {
                        Color32::TRANSPARENT
                    };
                    ui.painter().rect_filled(rect.shrink2(Vec2::new(0.0, 1.0)), 8, bg);
                    // štítky vpravo
                    let mut bx = rect.right() - 12.0;
                    let mut badges: Vec<(&str, Color32)> = Vec::new();
                    if let Some(burned) = owned.get(&r.id) {
                        badges.push(if *burned { ("✔ Vypáleno", pal.ok) } else { ("V knihovně", pal.accent) });
                    }
                    if self.downloads.contains_key(&r.id) {
                        badges.push(("Stahuji…", pal.accent2));
                    }
                    if self.details.get(&r.id).is_some_and(|d| d.marked_read) {
                        badges.push(("Přečteno", pal.warn));
                    }
                    if self.highlight.contains(&r.id) && !owned.contains_key(&r.id) {
                        badges.push(("NOVÉ", pal.accent));
                    }
                    for (text, col) in badges {
                        let g = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(12.0), col);
                        let w = g.size().x + 16.0;
                        let br = egui::Rect::from_min_size(egui::pos2(bx - w, rect.center().y - 11.0), Vec2::new(w, 22.0));
                        ui.painter().rect_filled(br, 11, col.gamma_multiply(0.18));
                        ui.painter().galley(br.min + Vec2::new(8.0, 11.0 - g.size().y / 2.0), g, col);
                        bx -= w + 6.0;
                    }
                    let text_rect = egui::Rect::from_min_max(rect.min, egui::pos2(bx - 80.0, rect.max.y));
                    let p = ui.painter_at(text_rect);
                    let x = rect.left() + 14.0;
                    p.text(egui::pos2(x, rect.top() + 17.0), Align2::LEFT_CENTER, &r.title, theme::bold(15.5), ui.visuals().strong_text_color());
                    p.text(egui::pos2(x, rect.top() + 37.0), Align2::LEFT_CENTER, &r.author, FontId::proportional(13.0), pal.muted);
                    if !r.since.is_empty() {
                        ui.painter().text(egui::pos2(bx - 6.0, rect.center().y), Align2::RIGHT_CENTER, &r.since, FontId::proportional(12.0), pal.muted);
                    }
                    let resp = resp.on_hover_text(format!("{} – {}", r.title, r.author));
                    if resp.clicked() {
                        clicked = Some(r.id);
                    }
                }
            });
        });
        if let Some(id) = clicked {
            self.load_detail(&ctx, id);
        }
        if load_more {
            self.search(&ctx, true);
        }
    }

    fn detail_panel(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        Frame::new().fill(pal.panel).stroke(Stroke::new(1.0, pal.border)).corner_radius(10).inner_margin(Margin::same(16)).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            let Some(id) = self.selected_row else {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("📖").size(46.0).color(pal.accent));
                    ui.add_space(8.0);
                    ui.label(RichText::new("Vyberte knihu ze seznamu").font(theme::bold(16.0)));
                    ui.label(RichText::new("Zobrazí se popis a tlačítko ke stažení.").color(pal.muted));
                });
                return;
            };
            if self.detail_busy == Some(id) {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("Načítám podrobnosti…").color(pal.muted));
                });
                return;
            }
            if let Some(e) = self.detail_error.clone() {
                ui.label(RichText::new(format!("⚠  {e}")).color(pal.error));
                if ui.button("Zkusit znovu").clicked() {
                    self.details.remove(&id);
                    self.load_detail(&ctx, id);
                }
                return;
            }
            let Some(d) = self.details.get(&id).cloned() else {
                self.load_detail(&ctx, id);
                return;
            };
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(&d.title).font(theme::bold(21.0))).wrap());
                if !d.subtitle.is_empty() {
                    ui.label(RichText::new(&d.subtitle).size(14.0).color(pal.muted));
                }
                ui.label(RichText::new(&d.author).size(16.0));
                ui.add_space(10.0);
                egui::Grid::new("dinfo").num_columns(2).spacing([12.0, 5.0]).show(ui, |ui| {
                    for (k, v) in [
                        ("Počet CD", d.carriers.to_string()),
                        ("Délka", d.total_time.clone()),
                        ("Načetl", d.narrators.clone()),
                        ("Kategorie", d.categories.join(", ")),
                    ] {
                        if !v.is_empty() && v != "0" {
                            ui.label(RichText::new(k).color(pal.muted));
                            ui.add(egui::Label::new(v).wrap());
                            ui.end_row();
                        }
                    }
                });
                ui.add_space(10.0);
                self.tags_ui(ui, &ctx, id, &d, false);
                ui.add_space(10.0);
                if d.marked_read {
                    theme::notice(ui, pal.warn, "ⓘ  Web uvádí, že tuto knihu už máte přečtenou / půjčenou.");
                    ui.add_space(8.0);
                }
                let in_lib = self.library.get(id).cloned();
                let queued = self.downloads.contains_key(&id);
                if let Some(b) = &in_lib {
                    let t = if b.fully_burned() { "✔  Kniha je stažená a vypálená." } else { "✔  Kniha je stažená v knihovně." };
                    theme::notice(ui, pal.ok, t);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.add(theme::big_button("💿  Vypálit na CD", pal)).clicked() {
                            self.go_burn(id);
                        }
                        if ui.add(theme::secondary_button_big("Stáhnout znovu").min_size(Vec2::new(130.0, 44.0))).clicked() {
                            self.start_download(d.clone());
                        }
                    });
                } else if queued {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Stahuje se – průběh vidíte dole.").font(theme::bold(14.0)));
                    });
                } else {
                    let label = if d.carriers > 1 { format!("⬇  Stáhnout ({} CD)", d.carriers) } else { "⬇  Stáhnout".to_string() };
                    if ui.add(theme::big_button(&label, pal).min_size(Vec2::new(ui.available_width(), 50.0))).clicked() {
                        self.start_download(d.clone());
                    }
                }
                ui.add_space(12.0);
                if !d.annotation.is_empty() {
                    ui.label(RichText::new("Anotace").font(theme::bold(14.0)));
                    ui.add(egui::Label::new(RichText::new(&d.annotation).size(14.5)).wrap());
                    ui.add_space(8.0);
                }
                ui.hyperlink_to("Otevřít knihu na webu Biblio ↗", d.url());
            });
        });
    }

    fn download_panel(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let mut cancel = None;
        let mut dismiss = None;
        let mut retry = None;
        theme::card(ui, pal, |ui| {
            ui.label(RichText::new("Stahování").font(theme::bold(15.0)));
            ui.add_space(4.0);
            let mut list: Vec<DlProgress> = self.downloads.values().cloned().collect();
            list.sort_by_key(|p| (p.phase == Phase::Waiting, p.id));
            for p in &list {
                ui.horizontal(|ui| {
                    ui.add_sized([250.0, 22.0], egui::Label::new(RichText::new(&p.title).strong()).truncate());
                    let status = match p.phase {
                        Phase::Waiting => "Čeká ve frontě".to_string(),
                        Phase::LoggingIn => "Přihlašuji…".to_string(),
                        Phase::Downloading => format!(
                            "CD {} z {} · {}{} · {}/s",
                            p.disc,
                            p.discs,
                            human_bytes(p.bytes),
                            p.total.map(|t| format!(" / {}", human_bytes(t))).unwrap_or_default(),
                            human_bytes(p.speed as u64)
                        ),
                        Phase::Extracting => format!("CD {} z {} · rozbaluji…", p.disc, p.discs),
                    };
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(theme::icon_button("✕", "Zrušit stahování")).clicked() {
                            cancel = Some(p.id);
                        }
                        ui.add_sized([270.0, 22.0], egui::Label::new(RichText::new(status).size(12.5).color(pal.muted)));
                        match p.fraction() {
                            Some(f) => theme::bar(ui, f, 10.0, pal.accent, pal),
                            None => theme::indeterminate_bar(ui, 10.0, pal.accent, pal),
                        }
                    });
                });
            }
            for (id, title, err) in &self.dl_failed {
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(RichText::new(format!("✖  {title}: {err}")).color(pal.error)).wrap());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Zavřít").clicked() {
                            dismiss = Some(*id);
                        }
                        if ui.small_button("Zkusit znovu").clicked() {
                            retry = Some(*id);
                        }
                    });
                });
            }
        });
        if let Some(id) = cancel {
            self.downloader.cancel(id);
            self.downloads.remove(&id);
        }
        if let Some(id) = dismiss {
            self.dl_failed.retain(|x| x.0 != id);
        }
        if let Some(id) = retry {
            self.dl_failed.retain(|x| x.0 != id);
            if let Some(d) = self.details.get(&id).cloned() {
                self.start_download(d);
            }
        }
    }

    // ===================================================================
    // 2) Moje knihy
    // ===================================================================

    fn library_view(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        let to_burn = self.library.books.iter().filter(|b| !b.fully_burned()).count();
        let burned = self.library.books.len() - to_burn;
        ui.horizontal(|ui| {
            for (f, label) in [
                (LibFilter::ToBurn, format!("K vypálení ({to_burn})")),
                (LibFilter::Burned, format!("Vypálené ({burned})")),
                (LibFilter::All, format!("Všechny ({})", self.library.books.len())),
            ] {
                if theme::tab(ui, pal, self.lib_filter == f, &label).clicked() {
                    self.lib_filter = f;
                }
            }
            ui.add_space(12.0);
            ui.add(egui::TextEdit::singleline(&mut self.lib_query).hint_text("🔍 Hledat v mých knihách").desired_width(220.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(theme::secondary_button("📂  Otevřít složku")).clicked() {
                    let _ = std::fs::create_dir_all(&self.library.root);
                    let _ = std::process::Command::new("explorer").arg(&self.library.root).spawn();
                }
                let r = ui
                    .add(theme::secondary_button("+  Přidat existující složku…"))
                    .on_hover_text("Např. knihy stažené starou aplikací (složka s podsložkami CD_1, CD_2…)");
                if r.clicked()
                    && let Some(dirs) = rfd::FileDialog::new().set_title("Vyberte složku(y) s knihou").pick_folders() {
                        for d in dirs {
                            match self.library.import_folder(&d) {
                                Ok(_) => self.show_toast(format!("Přidáno: {}", d.display()), false),
                                Err(e) => self.show_toast(e, true),
                            }
                        }
                    }
            });
        });
        ui.add_space(10.0);

        let q = self.lib_query.to_lowercase();
        let mut books: Vec<_> = self
            .library
            .books
            .iter()
            .filter(|b| match self.lib_filter {
                LibFilter::ToBurn => !b.fully_burned(),
                LibFilter::Burned => b.fully_burned(),
                LibFilter::All => true,
            })
            .filter(|b| q.is_empty() || b.title.to_lowercase().contains(&q) || b.author.to_lowercase().contains(&q))
            .cloned()
            .collect();
        books.reverse(); // nejnovější nahoře

        if books.is_empty() {
            theme::card(ui, pal, |ui| {
                ui.add_space(30.0);
                ui.vertical_centered(|ui| {
                    let (t, s) = match self.lib_filter {
                        LibFilter::ToBurn if !self.library.books.is_empty() => ("Všechno je vypálené 🎉", "Stáhněte další knihu na obrazovce Hledat a stáhnout."),
                        _ => ("Zatím tu nic není", "Knihy stažené z Biblio se objeví tady."),
                    };
                    ui.label(RichText::new(t).font(theme::bold(18.0)));
                    ui.label(RichText::new(s).color(pal.muted));
                    ui.add_space(10.0);
                    if ui.add(theme::primary_button("🔍  Hledat knihy", pal)).clicked() {
                        self.screen = Screen::Search;
                    }
                });
                ui.add_space(30.0);
            });
            return;
        }

        let mut action: Option<(u32, &'static str, Option<u32>)> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for b in &books {
                let missing = self.library.missing_files(b);
                self.ensure_detail(&ctx, b.id);
                Frame::new().fill(pal.panel).stroke(Stroke::new(1.0, pal.border)).corner_radius(10).inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let left_w = (ui.available_width() - 260.0).max(200.0);
                        ui.allocate_ui_with_layout(Vec2::new(left_w, 0.0), Layout::top_down(Align::Min), |ui| {
                            ui.add(egui::Label::new(RichText::new(&b.title).font(theme::bold(17.0))).wrap());
                            ui.label(RichText::new(&b.author).size(14.0).color(pal.muted));
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                for d in &b.discs {
                                    let burned = d.burn_count > 0;
                                    let (txt, col) = if burned { (format!("✔ CD {}", d.number), pal.ok) } else { (format!("○ CD {}", d.number), pal.muted) };
                                    let r = ui.add(egui::Button::new(RichText::new(txt).size(13.0).color(col)).fill(col.gamma_multiply(0.14)).stroke(Stroke::NONE).corner_radius(12));
                                    let tip = if burned {
                                        format!("Vypáleno {}× (naposledy {})\nKliknutím označíte jako nevypálené", d.burn_count, d.last_burned)
                                    } else {
                                        "Nevypáleno – kliknutím označíte jako vypálené".into()
                                    };
                                    if r.on_hover_text(tip).clicked() {
                                        action = Some((b.id, if burned { "unmark" } else { "mark" }, Some(d.number)));
                                    }
                                }
                                ui.label(RichText::new(format!("{} · staženo {}", human_bytes(b.total_size()), b.downloaded_at)).size(12.5).color(pal.muted));
                            });
                            // Značky z účtu v Biblio (jen u knih, které mají stránku na webu).
                            if b.id < 3_000_000_000 && self.biblio.is_logged_in() {
                                ui.add_space(4.0);
                                match self.details.get(&b.id).cloned() {
                                    Some(d) => self.tags_ui(ui, &ctx, b.id, &d, true),
                                    None if self.details_failed.contains(&b.id) => {
                                        ui.label(RichText::new("Značky se nepodařilo načíst.").size(12.5).color(pal.muted));
                                    }
                                    None => {
                                        ui.label(RichText::new("Načítám značky…").size(12.5).color(pal.muted));
                                    }
                                }
                            }
                            if missing {
                                ui.label(RichText::new("⚠  Soubory knihy chybí na disku (byly přesunuty nebo smazány).").color(pal.error));
                            }
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.menu_button(RichText::new(" ⋯ ").size(20.0), |ui| {
                                if ui.button("✔  Označit vše jako vypálené").clicked() {
                                    action = Some((b.id, "mark", None));
                                }
                                if ui.button("○  Označit vše jako nevypálené").clicked() {
                                    action = Some((b.id, "unmark", None));
                                }
                                if ui.button("📂  Otevřít složku knihy").clicked() {
                                    action = Some((b.id, "open", None));
                                }
                                ui.separator();
                                if ui.button(RichText::new("🗑  Smazat z počítače…").color(pal.error)).clicked() {
                                    action = Some((b.id, "delete", None));
                                }
                            });
                            let label = if b.fully_burned() {
                                "💿  Vypálit znovu"
                            } else if b.burned_discs() > 0 {
                                "💿  Pokračovat"
                            } else {
                                "💿  Vypálit"
                            };
                            let btn = if b.fully_burned() { theme::secondary_button_big(label) } else { theme::big_button(label, pal).min_size(Vec2::new(170.0, 44.0)) };
                            if ui.add_enabled(!missing, btn).clicked() {
                                action = Some((b.id, "burn", None));
                            }
                        });
                    });
                });
                ui.add_space(8.0);
            }
        });

        if let Some((id, what, disc)) = action {
            match what {
                "burn" => self.go_burn(id),
                "mark" => self.library.set_burned(id, disc, true),
                "unmark" => self.library.set_burned(id, disc, false),
                "open" => {
                    if let Some(b) = self.library.get(id) {
                        let _ = std::process::Command::new("explorer").arg(self.library.book_dir(b)).spawn();
                    }
                }
                "delete" => self.confirm_delete = Some(id),
                _ => {}
            }
        }

        if let Some(id) = self.confirm_delete {
            let title = self.library.get(id).map(|b| b.title.clone()).unwrap_or_default();
            let ctx = ui.ctx().clone();
            let m = egui::Modal::new(egui::Id::unique("confirm_delete")).show(&ctx, |ui| {
                ui.set_width(420.0);
                ui.label(RichText::new("Smazat knihu?").font(theme::bold(18.0)));
                ui.add_space(6.0);
                ui.add(egui::Label::new(format!("„{title}“ bude odstraněna ze seznamu i z počítače (soubory MP3). Z webu ji můžete kdykoli stáhnout znovu.")).wrap());
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.add(theme::danger_button("Smazat", pal)).clicked() {
                        match self.library.remove(id, true) {
                            Ok(()) => self.show_toast(format!("Smazáno: {title}"), false),
                            Err(e) => self.show_toast(e, true),
                        }
                        self.confirm_delete = None;
                    }
                    if ui.add(theme::secondary_button("Zrušit")).clicked() {
                        self.confirm_delete = None;
                    }
                });
            });
            if m.should_close() {
                self.confirm_delete = None;
            }
        }
    }

    // ===================================================================
    // 3) Vypalování
    // ===================================================================

    fn burn_view(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();

        if self.library.books.is_empty() {
            theme::card(ui, pal, |ui| {
                ui.add_space(30.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("Nejdřív stáhněte nějakou knihu").font(theme::bold(18.0)));
                    ui.label(RichText::new("Vypalovat lze knihy z obrazovky Moje knihy.").color(pal.muted));
                    ui.add_space(10.0);
                    if ui.add(theme::primary_button("🔍  Hledat knihy", pal)).clicked() {
                        self.screen = Screen::Search;
                    }
                });
                ui.add_space(30.0);
            });
            return;
        }
        if self.burn_book.is_none_or(|id| self.library.get(id).is_none()) {
            let first = self.library.books.iter().rev().find(|b| !b.fully_burned()).or(self.library.books.last()).map(|b| b.id);
            if let Some(id) = first {
                self.go_burn(id);
            }
        }
        let Some(book) = self.burn_book.and_then(|id| self.library.get(id)).cloned() else { return };
        let busy = self.discs_in_progress(book.id);
        let next = self.next_disc(book.id);

        // --- Krok 1: kniha a její CD ---
        theme::card(ui, pal, |ui| {
            ui.horizontal(|ui| {
                theme::step_badge(ui, pal, 1);
                ui.label(RichText::new("Kniha").font(theme::bold(16.0)));
                ui.add_space(8.0);
                let prev = self.burn_book;
                egui::ComboBox::from_id_salt("burn_book")
                    .width((ui.available_width() - 10.0).max(200.0))
                    .selected_text(RichText::new(format!("{} – {}", book.title, book.author)).size(15.0))
                    .show_ui(ui, |ui| {
                        let mut list: Vec<_> = self.library.books.iter().rev().collect();
                        list.sort_by_key(|b| b.fully_burned());
                        for b in list {
                            let mark = if b.fully_burned() { "✔ " } else { "" };
                            ui.selectable_value(&mut self.burn_book, Some(b.id), format!("{mark}{} – {} ({}/{} CD)", b.title, b.author, b.burned_discs(), b.discs.len()));
                        }
                    });
                if prev != self.burn_book && let Some(id) = self.burn_book {
                    self.burn_book = prev;
                    self.go_burn(id);
                }
            });
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                for d in &book.discs {
                    let is_next = next == Some(d.number);
                    let burning_in = self
                        .drives
                        .iter()
                        .find(|dr| dr.running() && dr.job.as_ref().and_then(|j| j.target) == Some((book.id, d.number)))
                        .map(|dr| dr.letter());
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(160.0, 62.0), Sense::click());
                    let fill = if is_next { pal.accent_soft } else if resp.hovered() { pal.hover } else { pal.bg };
                    let stroke = if is_next { Stroke::new(2.0, pal.accent) } else { Stroke::new(1.0, pal.border) };
                    ui.painter().rect(rect, 10, fill, stroke, egui::StrokeKind::Inside);
                    let p = ui.painter();
                    p.text(rect.left_top() + Vec2::new(12.0, 19.0), Align2::LEFT_CENTER, format!("CD {}", d.number), theme::bold(16.0), ui.visuals().strong_text_color());
                    let (st, col) = if let Some(l) = &burning_in {
                        (format!("🔥 vypaluje se ({l})"), pal.accent)
                    } else if d.burn_count > 0 {
                        (format!("✔ vypáleno {}×", d.burn_count), pal.ok)
                    } else if is_next {
                        ("▶ na řadě".to_string(), pal.accent)
                    } else {
                        ("nevypáleno".to_string(), pal.muted)
                    };
                    p.text(rect.left_top() + Vec2::new(12.0, 42.0), Align2::LEFT_CENTER, st, FontId::proportional(12.5), col);
                    p.text(rect.right_top() + Vec2::new(-10.0, 19.0), Align2::RIGHT_CENTER, human_bytes(d.size), FontId::proportional(12.0), pal.muted);
                    let r = resp.on_hover_text(format!("{} souborů – kliknutím vyberete, které CD vypálit jako další", d.files));
                    if r.clicked() && !busy.contains(&d.number) {
                        self.burn_disc = Some(d.number);
                    }
                }
            });
        });
        ui.add_space(10.0);

        // --- Krok 2: mechaniky ---
        theme::card(ui, pal, |ui| {
            ui.horizontal(|ui| {
                theme::step_badge(ui, pal, 2);
                let t = if self.drives.len() > 1 { "Vložte prázdná CD do mechanik" } else { "Vložte prázdné CD do mechaniky" };
                ui.label(RichText::new(t).font(theme::bold(16.0)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let r = ui.add_enabled(!self.job_running() && !self.devices_loading, theme::icon_button("⟳", "Znovu vyhledat mechaniky a disky"));
                    if r.clicked() {
                        self.refresh_devices(&ctx);
                    }
                    if self.drives.len() > 1 {
                        ui.label(RichText::new("Obě mechaniky mohou vypalovat zároveň – každá jiné CD.").size(12.5).color(pal.muted));
                    }
                });
            });
            ui.add_space(8.0);
            if self.devices_loading && self.drives.is_empty() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Hledám mechaniky…");
                });
                return;
            }
            if let Some(e) = self.devices_error.clone() {
                theme::notice(ui, pal.error, &format!("⚠  Vypalování v systému není dostupné: {e}"));
                return;
            }
            if self.drives.is_empty() {
                theme::notice(ui, pal.warn, "⚠  Nebyla nalezena vypalovací mechanika. Připojte ji a klikněte na ⟳.");
                return;
            }
            let n = self.drives.len().min(3);
            ui.columns(n, |cols| {
                for i in 0..self.drives.len() {
                    let col = &mut cols[i % n];
                    let action = self.drive_card(col, i, &book);
                    if let Some(a) = action {
                        self.apply_drive_action(&ctx, i, book.id, a);
                    }
                }
            });
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let mut changed = ui.checkbox(&mut self.settings.auto_continue, "Po vložení prázdného CD automaticky vypálit další díl").changed();
            changed |= ui.checkbox(&mut self.settings.eject_after_burn, "Vysunout hotový disk").changed();
            if changed {
                self.settings.save();
            }
        });

        // Potvrzení smazání disku
        if let Some(idx) = self.drives.iter().position(|d| d.confirm_erase) {
            let letter = self.drives[idx].letter();
            let m = egui::Modal::new(egui::Id::unique("confirm_erase")).show(&ctx, |ui| {
                ui.set_width(380.0);
                ui.label(RichText::new(format!("Smazat disk v mechanice {letter}?")).font(theme::bold(17.0)));
                ui.add_space(6.0);
                ui.label("Veškerý obsah přepisovatelného disku bude odstraněn.");
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.add(theme::danger_button("Smazat", pal)).clicked() {
                        self.drives[idx].confirm_erase = false;
                        self.start_erase(&ctx, idx);
                    }
                    if ui.add(theme::secondary_button("Zrušit")).clicked() {
                        self.drives[idx].confirm_erase = false;
                    }
                });
            });
            if m.should_close() {
                self.drives[idx].confirm_erase = false;
            }
        }
    }

    fn apply_drive_action(&mut self, ctx: &egui::Context, idx: usize, book: u32, a: DriveAction) {
        match a {
            DriveAction::Eject(e) => self.eject(ctx, idx, e),
            DriveAction::Burn(n) => self.start_burn(ctx, idx, book, n),
            DriveAction::AskErase => self.drives[idx].confirm_erase = true,
            DriveAction::Cancel => {
                if let Some(j) = &mut self.drives[idx].job {
                    j.cancel.store(true, Ordering::SeqCst);
                    j.cancel_requested = true;
                    log::write(&format!("[{}] Uživatel požádal o zrušení", self.drives[idx].letter()));
                }
            }
            DriveAction::AskCancel(v) => {
                if let Some(j) = &mut self.drives[idx].job {
                    j.confirm_cancel = v;
                }
            }
            DriveAction::Dismiss => {
                self.drives[idx].job = None;
                self.drives[idx].last_poll = Instant::now() - Duration::from_secs(60);
            }
            DriveAction::ShowLog => {
                self.drives[idx].job = None;
                self.screen = Screen::Log;
            }
            DriveAction::StopAuto => {
                self.auto_book = None;
                self.drives[idx].auto_start_at = None;
            }
        }
    }

    /// Karta jedné mechaniky: stav disku, tlačítko vypálit a průběh.
    fn drive_card(&mut self, ui: &mut egui::Ui, idx: usize, book: &crate::library::LibBook) -> Option<DriveAction> {
        let pal = self.pal;
        let next = self.next_disc(book.id);
        let disc = next.and_then(|n| book.discs.iter().find(|d| d.number == n)).cloned();
        let auto = self.settings.auto_continue && self.auto_book == Some(book.id);
        let mut action = None;
        let running = self.drives[idx].running();
        Frame::new().fill(pal.bg).stroke(Stroke::new(1.0, pal.border)).corner_radius(10).inner_margin(Margin::same(12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let d = &self.drives[idx];
            // Hlavička mechaniky
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("💿 {}", d.letter())).font(theme::bold(17.0)));
                ui.label(RichText::new(format!("{} {}", d.info.vendor.trim(), d.info.product.trim())).size(12.0).color(pal.muted));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled_ui(!running, |ui| {
                        if ui.add(theme::icon_button("⏏", "Vysunout disk")).clicked() {
                            action = Some(DriveAction::Eject(true));
                        }
                        if ui.add(theme::icon_button("⤒", "Zasunout mechaniku")).clicked() {
                            action = Some(DriveAction::Eject(false));
                        }
                    });
                });
            });
            ui.add_space(6.0);

            // 1) Probíhá vypalování / mazání
            if let Some(job) = d.job.as_ref().filter(|j| j.outcome.is_none()) {
                let p = job.progress.clone();
                let overall = p.as_ref().map(|p| p.overall).unwrap_or(0.0);
                let what = if job.erase { job.title.clone() } else { format!("{} – {}", book.title, job.title) };
                ui.add(egui::Label::new(RichText::new(what).font(theme::bold(14.5))).truncate());
                ui.add_space(4.0);
                let steps = job_steps(job.erase, job.verification);
                let cur = p.as_ref().map(|p| p.stage).unwrap_or(Stage::Preparing);
                theme::stepper(ui, pal, &steps.iter().map(|(_, t)| *t).collect::<Vec<_>>(), step_index(&steps, cur), false);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(p.as_ref().map(|p| p.stage.label()).unwrap_or("Příprava")).font(theme::bold(14.0)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(format!("{:.0} %", overall * 100.0)).font(theme::bold(22.0)).color(pal.accent));
                    });
                });
                theme::bar(ui, overall, 16.0, pal.accent, pal);
                ui.add_space(6.0);
                ui.label(RichText::new(p.as_ref().map(|p| p.detail.clone()).unwrap_or_else(|| "Spouštím…".into())).size(13.0));
                match p.as_ref().and_then(|p| p.stage_fraction) {
                    Some(f) => theme::bar(ui, f, 7.0, pal.accent2, pal),
                    None => theme::indeterminate_bar(ui, 7.0, pal.accent2, pal),
                }
                ui.add_space(6.0);
                if let Some(b) = p.as_ref().and_then(|p| p.buffer) {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Vyrovnávací paměť").size(12.0).color(pal.muted));
                        ui.allocate_ui(Vec2::new(120.0, 8.0), |ui| theme::bar(ui, b, 6.0, if b < 0.2 { pal.warn } else { pal.ok }, pal));
                        ui.label(RichText::new(format!("{:.0} %", b * 100.0)).size(12.0).color(pal.muted));
                    });
                }
                ui.horizontal(|ui| {
                    let elapsed = job.started.elapsed().as_secs() as i64;
                    ui.label(RichText::new(format!("Uplynulo {}", human_duration(elapsed))).size(12.5).color(pal.muted));
                    if let Some(r) = p.as_ref().and_then(|p| p.remaining_s) {
                        ui.label(RichText::new(format!("· zbývá {}", human_duration(r))).size(12.5).color(pal.muted));
                    }
                    if let Some(p) = p.as_ref().filter(|p| p.bytes_total > 0) {
                        ui.label(RichText::new(format!("· {} / {}", human_bytes(p.bytes_done), human_bytes(p.bytes_total))).size(12.5).color(pal.muted));
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if job.cancel_requested {
                        ui.spinner();
                        ui.label(RichText::new("Ruším…").color(pal.warn));
                    } else if job.confirm_cancel {
                        ui.label(RichText::new("Zrušit? Disk nejspíš nepůjde použít.").color(pal.warn));
                        if ui.add(theme::danger_button("Ano", pal)).clicked() {
                            action = Some(DriveAction::Cancel);
                        }
                        if ui.add(theme::secondary_button("Ne")).clicked() {
                            action = Some(DriveAction::AskCancel(false));
                        }
                    } else if ui.add(theme::secondary_button("Zrušit")).clicked() {
                        let writing = p.as_ref().is_some_and(|p| matches!(p.stage, Stage::Writing | Stage::Finalizing | Stage::Erasing));
                        action = Some(if writing { DriveAction::AskCancel(true) } else { DriveAction::Cancel });
                    }
                });
                return;
            }

            // 2) Výsledek posledního vypalování
            if let Some((job, outcome)) = d.job.as_ref().and_then(|j| j.outcome.as_ref().map(|o| (j, o))) {
                let (icon, head, msg, color) = match outcome {
                    JobOutcome::Success(m) => ("✔", "Hotovo", m.clone(), pal.ok),
                    JobOutcome::Cancelled => ("⏹", "Zrušeno", "Operace byla zrušena.".to_string(), pal.warn),
                    JobOutcome::Failed(m) => ("✖", "Nepovedlo se", m.clone(), pal.error),
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon).size(30.0).color(color));
                    ui.vertical(|ui| {
                        let what = if job.erase { head.to_string() } else { format!("{head} – {}", job.title) };
                        ui.label(RichText::new(what).font(theme::bold(16.0)).color(color));
                        ui.add(egui::Label::new(RichText::new(msg).size(13.0)).wrap());
                    });
                });
                ui.add_space(6.0);
                if matches!(outcome, JobOutcome::Success(_)) && !job.erase {
                    let t = match &disc {
                        Some(dn) if auto => format!("👉  Vyndejte disk a vložte prázdné CD – vypálí se CD {} automaticky.", dn.number),
                        Some(dn) => format!("👉  Vyndejte disk a vložte prázdné CD pro CD {}.", dn.number),
                        None if self.discs_in_progress(book.id).is_empty() => "Celá kniha je vypálená. 🎉".to_string(),
                        None => "Zbývající CD se vypalují v jiné mechanice.".to_string(),
                    };
                    ui.add(egui::Label::new(RichText::new(t).font(theme::bold(14.5))).wrap());
                    ui.add_space(6.0);
                }
                ui.horizontal(|ui| {
                    if ui.add(theme::primary_button("OK", pal).min_size(Vec2::new(80.0, 32.0))).clicked() {
                        action = Some(DriveAction::Dismiss);
                    }
                    if matches!(outcome, JobOutcome::Failed(_)) && ui.add(theme::secondary_button("📋  Protokol")).clicked() {
                        action = Some(DriveAction::ShowLog);
                    }
                });
                return;
            }

            // 3) Nečinná mechanika – stav disku a tlačítko
            let size = disc.as_ref().map(|d| d.size).unwrap_or(0);
            let blockers = d.blockers(size);
            let (icon, title, color) = match &d.media {
                Some(m) if m.present && m.is_blank && blockers.is_empty() => ("💿", format!("{} – prázdný ({} volno)", m.media_type, human_bytes(m.free_bytes)), pal.ok),
                Some(m) if m.present => {
                    let label = if m.volume_label.is_empty() { String::new() } else { format!(" „{}“", m.volume_label) };
                    ("💿", format!("{}{label}", m.media_type), pal.warn)
                }
                _ if d.media_loading && d.media.is_none() => ("⏳", "Zjišťuji disk…".to_string(), pal.muted),
                _ => ("📭", "Bez disku".to_string(), pal.warn),
            };
            ui.horizontal(|ui| {
                theme::status_dot(ui, color);
                ui.label(RichText::new(icon).size(22.0));
                ui.label(RichText::new(title).font(theme::bold(14.5)));
            });
            if let Some(b) = blockers.first() {
                ui.add(egui::Label::new(RichText::new(format!("ⓘ  {b}")).color(pal.muted)).wrap());
            }
            ui.add_space(8.0);
            let erasable = d.media.as_ref().is_some_and(|m| m.present && m.erasable && !m.is_blank);
            match &disc {
                None => {
                    let t = if self.discs_in_progress(book.id).is_empty() { "✔ Všechna CD této knihy jsou vypálená." } else { "Zbývající CD se vypalují v jiné mechanice." };
                    ui.label(RichText::new(t).color(pal.muted));
                }
                Some(dn) => {
                    let can = blockers.is_empty() && d.info.can_write;
                    if can && auto {
                        let at = *self.drives[idx].auto_start_at.get_or_insert_with(|| Instant::now() + Duration::from_secs(5));
                        let left = at.saturating_duration_since(Instant::now()).as_secs() + 1;
                        theme::notice(ui, pal.accent, &format!("Vypálím CD {} za {left} s…", dn.number));
                        ui.ctx().request_repaint_after(Duration::from_millis(200));
                        if Instant::now() >= at {
                            action = Some(DriveAction::Burn(dn.number));
                        }
                        ui.horizontal(|ui| {
                            if ui.add(theme::big_button(&format!("🔥  Vypálit CD {} hned", dn.number), pal).min_size(Vec2::new(0.0, 44.0))).clicked() {
                                action = Some(DriveAction::Burn(dn.number));
                            }
                            if ui.button("Nespouštět automaticky").clicked() {
                                action = Some(DriveAction::StopAuto);
                            }
                        });
                    } else {
                        let btn = theme::big_button(&format!("🔥  Vypálit CD {}", dn.number), pal).min_size(Vec2::new(ui.available_width().min(260.0), 48.0));
                        if ui.add_enabled(can, btn).clicked() {
                            action = Some(DriveAction::Burn(dn.number));
                        }
                    }
                }
            }
            if erasable {
                ui.add_space(4.0);
                if ui.add(theme::secondary_button("🗑  Smazat tento disk")).clicked() {
                    action = Some(DriveAction::AskErase);
                }
            }
        });
        action
    }

    // ===================================================================
    // Nastavení a protokol
    // ===================================================================

    fn settings_view(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.label(RichText::new("Nastavení").font(theme::bold(22.0)));
            ui.add_space(10.0);

            if !self.settings.has_credentials() {
                Frame::new().fill(pal.accent_soft).corner_radius(10).inner_margin(Margin::same(14)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("Vítejte! 👋").font(theme::bold(17.0)));
                    ui.label("Pro stahování knih zadejte přihlašovací údaje k webu Biblio (stejné jako na webu). Uloží se zašifrovaně jen v tomto počítači.");
                });
                ui.add_space(10.0);
            }

            theme::card(ui, pal, |ui| {
                ui.label(RichText::new("Přihlášení k Biblio").font(theme::bold(16.0)));
                ui.add_space(6.0);
                egui::Grid::new("login").num_columns(2).spacing([14.0, 10.0]).show(ui, |ui| {
                    ui.label("E-mail");
                    ui.add(egui::TextEdit::singleline(&mut self.settings.username).desired_width(320.0));
                    ui.end_row();
                    ui.label("Heslo");
                    let hint = if self.settings.password_enc.is_empty() { "" } else { "•••••••• uloženo (vyplňte jen pro změnu)" };
                    ui.add(egui::TextEdit::singleline(&mut self.pw_edit).password(true).hint_text(hint).desired_width(320.0));
                    ui.end_row();
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.login_busy, theme::primary_button("Uložit a přihlásit", pal)).clicked() {
                        if !self.pw_edit.is_empty() {
                            let pw = std::mem::take(&mut self.pw_edit);
                            self.settings.set_password(&pw);
                        }
                        self.settings.username = self.settings.username.trim().to_string();
                        self.settings.save();
                        self.downloader.set_credentials(self.settings.username.clone(), self.settings.password());
                        self.do_login(&ctx);
                    }
                    if self.login_busy {
                        ui.spinner();
                    } else {
                        match self.login_state {
                            Some(true) => {
                                ui.label(RichText::new("✔ Přihlášení funguje").color(pal.ok));
                            }
                            Some(false) => {
                                ui.label(RichText::new("✖ Přihlášení selhalo").color(pal.error));
                            }
                            None => {}
                        }
                    }
                });
            });
            ui.add_space(10.0);

            theme::card(ui, pal, |ui| {
                ui.label(RichText::new("Složka s knihami").font(theme::bold(16.0)));
                ui.add(egui::Label::new(RichText::new(self.settings.library_dir.display().to_string()).monospace()).wrap());
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.downloader.busy() && !self.job_running(), theme::secondary_button("Změnit…")).clicked()
                        && let Some(dir) = rfd::FileDialog::new().set_title("Kam ukládat audioknihy").pick_folder() {
                            self.settings.library_dir = dir.clone();
                            self.settings.save();
                            self.library = Library::load(&dir);
                            self.library.refresh_sizes();
                            self.downloader.set_root(dir);
                            self.show_toast("Složka knihovny změněna.", false);
                        }
                });
                ui.label(RichText::new("Seznam knih a stav vypálení je uložen v souboru library.json v této složce.").size(12.5).color(pal.muted));
            });
            ui.add_space(10.0);

            theme::card(ui, pal, |ui| {
                ui.label(RichText::new("Vypalování").font(theme::bold(16.0)));
                let mut changed = false;
                ui.horizontal(|ui| {
                    ui.label("Ověření po vypálení:");
                    for (v, name) in [(VerifySetting::None, "Žádné"), (VerifySetting::Quick, "Rychlé (doporučeno)"), (VerifySetting::Full, "Úplné")] {
                        changed |= ui.radio_value(&mut self.settings.verify, v, name).changed();
                    }
                });
                changed |= ui.checkbox(&mut self.settings.eject_after_burn, "Po vypálení vysunout disk").changed();
                changed |= ui.checkbox(&mut self.settings.auto_continue, "U vícediskových knih automaticky pokračovat po vložení dalšího CD").changed();
                if changed {
                    self.settings.save();
                }
            });
            ui.add_space(10.0);

            theme::card(ui, pal, |ui| {
                ui.label(RichText::new("Vzhled").font(theme::bold(16.0)));
                ui.horizontal(|ui| {
                    ui.label("Velikost písma");
                    let r = ui.add(egui::Slider::new(&mut self.settings.ui_scale, 0.8..=1.8).step_by(0.1).custom_formatter(|v, _| format!("{:.0} %", v * 100.0)));
                    if r.drag_stopped() || (r.changed() && !r.dragged()) {
                        ctx.set_zoom_factor(self.settings.ui_scale);
                        self.settings.save();
                    }
                });
                ui.label(RichText::new("Tip: velikost mění i Ctrl + / Ctrl −.").size(12.5).color(pal.muted));
            });
            ui.add_space(10.0);

            theme::card(ui, pal, |ui| {
                ui.label(RichText::new("O aplikaci").font(theme::bold(16.0)));
                ui.add_space(4.0);
                egui::Grid::new("about").num_columns(2).spacing([14.0, 4.0]).show(ui, |ui| {
                    ui.label(RichText::new("Verze").color(pal.muted));
                    ui.label(RichText::new(crate::util::VERSION).strong());
                    ui.end_row();
                    ui.label(RichText::new("Sestaveno").color(pal.muted));
                    ui.label(crate::util::BUILD_DATE);
                    ui.end_row();
                    ui.label(RichText::new("Program").color(pal.muted));
                    ui.add(egui::Label::new(std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()).wrap());
                    ui.end_row();
                    ui.label(RichText::new("Protokol").color(pal.muted));
                    ui.add(egui::Label::new(log::log_path().display().to_string()).wrap());
                    ui.end_row();
                });
                ui.add_space(6.0);
                egui::CollapsingHeader::new(RichText::new("Historie změn").strong()).default_open(true).show(ui, |ui| {
                    changelog_ui(ui, pal);
                });
            });
        });
    }

    fn log_view(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Protokol").font(theme::bold(22.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(theme::secondary_button("📂  Otevřít složku")).clicked()
                    && let Some(dir) = log::log_path().parent() {
                        let _ = std::process::Command::new("explorer").arg(dir).spawn();
                    }
                if ui.add(theme::secondary_button("📋  Kopírovat")).clicked() {
                    ui.ctx().copy_text(log::all_text());
                    self.show_toast("Protokol zkopírován do schránky", false);
                }
            });
        });
        ui.label(RichText::new(format!("Soubor: {} – při problémech ho prosím pošlete.", log::log_path().display())).color(pal.muted));
        ui.add_space(8.0);
        Frame::new().fill(pal.panel).stroke(Stroke::new(1.0, pal.border)).corner_radius(10).inner_margin(10).show(ui, |ui| {
            egui::ScrollArea::both().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                for line in log::snapshot() {
                    let l = line.to_lowercase();
                    let color = if l.contains("chyba") || l.contains("selhal") {
                        pal.error
                    } else if line.contains("HOTOVO") || line.contains("Staženo") {
                        pal.ok
                    } else {
                        ui.visuals().text_color()
                    };
                    ui.label(RichText::new(line).font(FontId::monospace(12.0)).color(color));
                }
            });
        });
    }

    // ===================================================================
    // Dialog průběhu vypalování
    // ===================================================================

    /// Průběh na ikoně v hlavním panelu Windows (vypalování má přednost před stahováním).
    fn update_taskbar(&mut self) {
        let failed = self.drives.iter().any(|d| d.job.as_ref().is_some_and(|j| matches!(j.outcome, Some(JobOutcome::Failed(_)))));
        let running: Vec<f32> = self.drives.iter().filter(|d| d.running()).map(|d| d.job.as_ref().and_then(|j| j.progress.as_ref()).map(|p| p.overall).unwrap_or(0.0)).collect();
        if !running.is_empty() {
            let min = running.iter().copied().fold(1.0, f32::min);
            if min > 0.0 {
                self.taskbar.set(TaskbarState::Normal, min);
            } else {
                self.taskbar.set(TaskbarState::Indeterminate, 0.0);
            }
        } else if failed {
            self.taskbar.set(TaskbarState::Error, 1.0);
        } else if let Some(f) = self.downloads.values().filter_map(|p| p.fraction()).reduce(f32::min) {
            self.taskbar.set(TaskbarState::Normal, f);
        } else {
            self.taskbar.set(TaskbarState::None, 0.0);
        }
    }
}

impl eframe::App for BurnApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.pal = Palette::for_dark(ui.visuals().dark_mode);
        self.poll(&ctx);
        let pal = self.pal;

        {
            let key = ctx.input(|i| {
                if i.key_pressed(Key::F1) {
                    Some(Screen::Search)
                } else if i.key_pressed(Key::F2) {
                    Some(Screen::Library)
                } else if i.key_pressed(Key::F3) {
                    Some(Screen::Burn)
                } else {
                    None
                }
            });
            if let Some(s) = key {
                self.screen = s;
            }
        }

        egui::Panel::top("header")
            .frame(Frame::new().fill(pal.header).inner_margin(Margin::symmetric(14, 10)))
            .show(ui, |ui| self.header(ui));
        egui::Panel::left("nav")
            .resizable(false)
            .exact_size(210.0)
            .frame(Frame::new().fill(pal.header).inner_margin(Margin::symmetric(10, 6)))
            .show(ui, |ui| self.nav(ui));
        egui::CentralPanel::default_margins()
            .frame(Frame::new().fill(pal.bg).inner_margin(Margin::same(16)))
            .show(ui, |ui| match self.screen {
                Screen::Search => self.search_view(ui),
                Screen::Library => self.library_view(ui),
                Screen::Burn => self.burn_view(ui),
                Screen::Settings => self.settings_view(ui),
                Screen::Log => self.log_view(ui),
            });

        self.update_taskbar();

        if let Some(t) = &self.toast {
            if Instant::now() > t.until {
                self.toast = None;
            } else {
                let (text, error) = (t.text.clone(), t.error);
                egui::Area::new(egui::Id::unique("toast")).anchor(Align2::RIGHT_BOTTOM, Vec2::new(-20.0, -20.0)).order(egui::Order::Tooltip).show(&ctx, |ui| {
                    Frame::new().fill(if error { pal.danger } else { pal.ok_strong }).corner_radius(8).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
                        ui.set_max_width(420.0);
                        ui.label(RichText::new(text).color(Color32::WHITE))
                    });
                });
                ctx.request_repaint_after(Duration::from_millis(500));
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.settings.save();
        self.library.save();
    }
}

/// Vykreslí CHANGELOG.md (nadpisy verzí, odrážky) – jednoduchý převod z Markdownu.
fn changelog_ui(ui: &mut egui::Ui, pal: Palette) {
    for line in crate::util::CHANGELOG.lines() {
        let l = line.trim_end();
        if l.starts_with("# ") || l.is_empty() {
            continue;
        }
        let clean = l.replace("**", "").replace('`', "");
        if let Some(h) = clean.strip_prefix("## ") {
            ui.add_space(8.0);
            ui.label(RichText::new(h).font(theme::bold(15.0)).color(pal.accent));
        } else if let Some(item) = clean.strip_prefix("- ") {
            ui.add(egui::Label::new(format!("•  {item}")).wrap());
        } else {
            ui.add(egui::Label::new(RichText::new(clean).size(12.5).color(pal.muted)).wrap());
        }
    }
}

/// „1 nový titul“, „3 nové tituly“, „5 nových titulů“.
fn czech_new_titles(n: usize) -> String {
    match n {
        1 => "1 nový titul".to_string(),
        2..=4 => format!("{n} nové tituly"),
        _ => format!("{n} nových titulů"),
    }
}

fn job_steps(erase: bool, v: Verification) -> Vec<(Vec<Stage>, &'static str)> {
    if erase {
        return vec![(vec![Stage::Preparing], "Příprava"), (vec![Stage::Erasing], "Mazání")];
    }
    let mut s = vec![
        (vec![Stage::Preparing], "Příprava"),
        (vec![Stage::BuildingImage], "Soubory"),
        (vec![Stage::Validating, Stage::InitHardware, Stage::Calibrating, Stage::Formatting], "Mechanika"),
        (vec![Stage::Writing], "Zápis"),
        (vec![Stage::Finalizing], "Uzavření"),
    ];
    if v != Verification::None {
        s.push((vec![Stage::Verifying], "Ověření"));
    }
    s
}

fn step_index(steps: &[(Vec<Stage>, &'static str)], st: Stage) -> usize {
    if st == Stage::Done {
        return steps.len();
    }
    steps.iter().position(|(v, _)| v.contains(&st)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drive_with_blank_cdr(free_sectors: u64) -> Drive {
        let mut d = Drive::new(DeviceInfo {
            id: "test".into(),
            vendor: "TEST".into(),
            product: "CDR".into(),
            revision: "1".into(),
            drive_letters: vec!["D:\\".into()],
            supported_profiles: vec!["CD-R".into()],
            can_write: true,
        });
        let bytes = free_sectors * imapi::SECTOR;
        d.media = Some(MediaInfo {
            present: true,
            supported: true,
            media_type: "CD-R".into(),
            physical_type: 2,
            is_blank: true,
            total_bytes: bytes,
            free_bytes: bytes,
            ..Default::default()
        });
        d
    }

    #[test]
    fn blockers_allow_665mb_book_on_700mb_cdr_and_block_on_650mb_cdr() {
        let book_size = 696_891_392; // Poslední smrt roku (CD 1, 665 MB)
        let cdr_700 = drive_with_blank_cdr(359_844);
        assert!(cdr_700.blockers(book_size).is_empty());

        let cdr_650 = drive_with_blank_cdr(336_073);
        let blockers = cdr_650.blockers(book_size);
        assert_eq!(blockers.len(), 1);
        assert!(blockers[0].contains("Nevejde se na disk"), "{blockers:?}");
    }
}
