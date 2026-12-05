//! BurnMedia – stahování audioknih z Biblio a jejich vypalování na CD (Windows, IMAPI2).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("BurnMedia je aplikace pouze pro Windows (používá IMAPI2).");

mod app;
mod biblio;
mod camelot;
mod cli;
mod demo;
mod downloads;
mod imapi;
mod jobs;
mod library;
mod log;
mod taskbar;
mod theme;
mod util;

pub const APP_NAME: &str = "BurnMedia";

fn main() -> eframe::Result {
    std::panic::set_hook(Box::new(|info| {
        log::write(&format!("PANIC: {info}"));
    }));

    if let Some(code) = cli::run() {
        std::process::exit(code);
    }

    // Nejdřív moderní vykreslování (DirectX 12 / Vulkan), při selhání OpenGL –
    // aby aplikace naběhla i na starších počítačích a ve vzdálené ploše.
    if std::env::args().any(|a| a == "--opengl") {
        return run(eframe::Renderer::Glow);
    }
    let first = run(eframe::Renderer::Wgpu);
    if let Err(e) = &first {
        log::write(&format!("Vykreslování wgpu selhalo ({e}), zkouším OpenGL"));
        return run(eframe::Renderer::Glow);
    }
    first
}

fn run(renderer: eframe::Renderer) -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).ok();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Audioknihy na CD – BurnMedia")
        .with_inner_size([1120.0, 760.0])
        .with_min_inner_size([900.0, 620.0])
        .with_drag_and_drop(true);
    if let Some(icon) = icon {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, renderer, centered: true, ..Default::default() };
    eframe::run_native(APP_NAME, options, Box::new(|cc| Ok(Box::new(app::BurnApp::new(cc)))))
}
