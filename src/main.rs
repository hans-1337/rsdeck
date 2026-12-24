#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod db;
mod ddragon;
mod demo;
mod engine;
mod focus;
mod images;
mod insight;
mod live;
mod match_view;
mod model;
mod opgg;
mod review;
mod riot;
mod settings;
mod stats;
mod store;
mod theme;
mod tips;
mod widgets;

use app::{App, Shot};
use eframe::egui;

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let demo = args.iter().any(|a| a == "--demo");
    let windowed = args.iter().any(|a| a == "--windowed");
    let shot = value("--shot").map(|path| Shot {
        path,
        page: value("--page").unwrap_or("live".into()),
        started: std::time::Instant::now(),
        pointer: value("--pointer").map(|s| app::parse_pointer(&s)).unwrap_or_default(),
        pressed: 0,
    });
    let hidden = shot.is_some();
    let scene = value("--scene");
    let size = value("--size").and_then(|s| s.split_once('x').and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?])));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RSDeck")
            .with_inner_size(size.unwrap_or([1500.0, 940.0]))
            .with_visible(!hidden)
            .with_min_inner_size([1000.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native(
        "RSDeck",
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            egui_extras::install_image_loaders(&cc.egui_ctx);
            let web = reqwest::blocking::Client::builder().timeout(std::time::Duration::from_secs(20)).build()?;
            cc.egui_ctx.add_bytes_loader(std::sync::Arc::new(images::DiskImages::new(web)));
            let engine = engine::Engine::start(cc.egui_ctx.clone(), demo, scene.clone().unwrap_or_default())?;
            // A hidden test run must not change anything in the League client.
            engine.lock().settings.auto_import &= !hidden;
            let second = engine.lock().settings.second_monitor;
            if second && !windowed && !hidden && let Some(window) = cc.winit_window() {
                let primary = window.primary_monitor();
                if let Some(other) = window.available_monitors().find(|m| Some(m) != primary.as_ref()) {
                    window.set_outer_position(other.position());
                    window.set_maximized(true);
                }
            }
            Ok(Box::new(App::new(engine, shot)))
        }),
    )
}
