#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod markdown;
mod model;
mod search;
mod storage;
mod theme;

use eframe::egui;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Atlas")
            .with_app_id("atlas")
            .with_decorations(true)
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([900.0, 600.0]),
        // On Linux with XWayland available, run through X11: it gives native
        // window decorations and working file drag-and-drop (winit's Wayland
        // backend has no drag-and-drop support).
        #[cfg(target_os = "linux")]
        event_loop_builder: if std::env::var_os("DISPLAY").is_some() {
            Some(Box::new(|builder| {
                use winit::platform::x11::EventLoopBuilderExtX11 as _;
                builder.with_x11();
            }))
        } else {
            None
        },
        ..Default::default()
    };

    eframe::run_native(
        "Atlas",
        options,
        Box::new(|cc| {
            theme::install(&cc.egui_ctx);
            Ok(Box::new(app::AtlasApp::new(cc)))
        }),
    )
}
