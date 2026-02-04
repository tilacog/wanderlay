mod config;
mod dbus;
mod overlay;

use clap::Parser;
use gtk4::prelude::*;
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
pub enum Command {
    Toggle,
    Show,
    Hide,
    Reload,
}

#[derive(Parser)]
#[command(name = "wanderlay", about = "Click-through overlay for GNOME Wayland")]
struct Cli {
    /// Screen index (0-based)
    #[arg(long, default_value_t = 0)]
    screen_index: usize,

    /// Show overlay immediately on start
    #[arg(long)]
    show: bool,
}

fn main() {
    let cli = Cli::parse();

    let app = gtk4::Application::new(
        Some("org.wanderlay.Overlay"),
        gtk4::gio::ApplicationFlags::default(),
    );

    app.connect_activate(move |app| {
        let config_path = config::config_path();
        let cfg = config::OverlayConfig::load(&config_path);
        let ov = overlay::Overlay::new(app, &cfg, cli.screen_index);

        let (tx, rx) = std::sync::mpsc::channel::<Command>();

        // Poll the command channel from the GTK main loop
        let ov_cmd = ov.clone();
        let cfg_path = config_path.clone();
        gtk4::glib::timeout_add_local(Duration::from_millis(50), move || {
            while let Ok(cmd) = rx.try_recv() {
                match cmd {
                    Command::Toggle => ov_cmd.toggle(),
                    Command::Show => ov_cmd.show(),
                    Command::Hide => ov_cmd.hide(),
                    Command::Reload => {
                        let new_cfg = config::OverlayConfig::load(&cfg_path);
                        ov_cmd.apply_config(&new_cfg);
                    }
                }
            }
            gtk4::glib::ControlFlow::Continue
        });

        // Start D-Bus service
        dbus::start(tx.clone());

        // Watch config file for changes
        config::watch(config_path, tx);

        if cli.show {
            ov.show();
        }
    });

    // Pass only the program name so GTK doesn't consume our CLI args
    app.run_with_args::<String>(&[]);
}
