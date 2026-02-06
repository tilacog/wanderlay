mod config;
mod dbus;
mod overlay;
#[cfg(feature = "x11")]
mod x11;

use clap::Parser;
use gtk4::prelude::*;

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

    /// Start with the overlay hidden (default is visible)
    #[arg(long)]
    hidden: bool,

    /// Use X11/XWayland backend instead of Wayland layer-shell (works on GNOME)
    #[cfg(feature = "x11")]
    #[arg(long)]
    x11: bool,
}

impl Cli {
    /// Returns whether X11 mode was requested.
    ///
    /// Always returns `false` when the `x11` feature is disabled.
    fn x11_mode(&self) -> bool {
        #[cfg(feature = "x11")]
        {
            self.x11
        }
        #[cfg(not(feature = "x11"))]
        {
            false
        }
    }
}

fn main() {
    let cli = Cli::parse();

    #[cfg(feature = "x11")]
    if cli.x11 {
        // SAFETY: This is called before any GTK/GDK initialization and before
        // spawning any threads, so no other thread can be reading environment
        // variables concurrently.
        unsafe { std::env::set_var("GDK_BACKEND", "x11") };
    }

    let app = gtk4::Application::new(
        Some("org.wanderlay.Overlay"),
        gtk4::gio::ApplicationFlags::default(),
    );

    app.connect_activate(move |app| {
        let config_path = config::config_path();
        let cfg = config::OverlayConfig::load(&config_path);

        let ov = match overlay::Overlay::new(app, &cfg, cli.screen_index, cli.x11_mode()) {
            Ok(ov) => ov,
            Err(e) => {
                eprintln!("wanderlay: failed to create overlay: {e}");
                return;
            }
        };

        let (tx, rx) = async_channel::unbounded::<Command>();

        // Start D-Bus service
        dbus::start(tx.clone());

        // Watch config file (and text file if configured) for changes
        let text_file_tx = config::watch(config_path.clone(), cfg.text_file.clone(), tx);

        // Process commands from the async channel on the GTK main loop.
        // Unlike polling with timeout_add_local, this wakes the main loop
        // only when a command is actually sent -- zero latency, no wasted CPU.
        let ov_cmd = ov.clone();
        gtk4::glib::spawn_future_local(async move {
            while let Ok(cmd) = rx.recv().await {
                match cmd {
                    Command::Toggle => ov_cmd.toggle(),
                    Command::Show => ov_cmd.show(),
                    Command::Hide => ov_cmd.hide(),
                    Command::Reload => {
                        let new_cfg = config::OverlayConfig::load(&config_path);
                        let _ = text_file_tx.send(new_cfg.text_file.clone());
                        ov_cmd.apply_config(&new_cfg);
                    }
                }
            }
        });

        if !cli.hidden {
            ov.show();
        }
    });

    // Pass only the program name so GTK doesn't consume our CLI args
    app.run_with_args::<String>(&[]);
}
