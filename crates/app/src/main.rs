//! SecondBrain: a local-first place to put a thought and find it again.
//!
//! The window is a native shell. Everything that outlives the window - the
//! database, the index, the classifier, the reminders - lives in
//! `secondbrain-core`, and the shell talks to it through `library`.

mod app;
mod due;
mod files;
mod library;
mod lock;
mod rules;
mod settings;
mod ui;

fn main() -> eframe::Result<()> {
    let paths = match secondbrain_core::app_paths::AppPaths::resolve(None) {
        Ok(paths) => paths,
        Err(e) => {
            eprintln!("secondbrain: refusing to start. No data directory: {e}");
            std::process::exit(2);
        }
    };
    // One window per library. A second launch says so and leaves the first alone.
    let _lock = match lock::acquire(paths.data_dir()) {
        Ok(lock::Outcome::Acquired(lock)) => lock,
        Ok(lock::Outcome::AlreadyRunning(pid)) => {
            eprintln!(
                "secondbrain: already running (pid {pid}). Close that window first."
            );
            std::process::exit(0);
        }
        Err(e) => {
            eprintln!("secondbrain: refusing to start. {e}");
            std::process::exit(2);
        }
    };
    // No fallback library: if the store cannot be opened, a window that accepts
    // notes would be lying about saving them.
    let store = match library::Store::open_default() {
        Ok(store) => store,
        Err(e) => {
            eprintln!("secondbrain: refusing to start. The library could not be opened: {e}");
            eprintln!("secondbrain: nothing was changed. Fix the data directory and try again.");
            std::process::exit(2);
        }
    };
    let settings = settings::Settings::load(&store.data_dir);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("SecondBrain")
        .with_inner_size([1360.0, 860.0])
        .with_min_inner_size([980.0, 620.0]);
    if let Some(rect) = settings.window_rect() {
        viewport = viewport
            .with_position([rect[0], rect[1]])
            .with_inner_size([rect[2], rect[3]]);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "SecondBrain",
        options,
        Box::new(move |cc| {
            ui::install_style(&cc.egui_ctx);
            Ok(Box::new(app::App::new(cc, store)))
        }),
    )
}
