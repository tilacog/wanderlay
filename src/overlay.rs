use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

use crate::config::{OverlayConfig, OverlayLayer, Position};

const DEFAULT_TEXT: &str = "wanderlay\nEdit ~/.config/wanderlay/config.toml to customise";

const BORDER_RADIUS_PX: u32 = 12;
const PADDING_VERT_PX: u32 = 12;
const PADDING_HORIZ_PX: u32 = 16;

#[derive(Clone)]
pub struct Overlay {
    window: gtk4::ApplicationWindow,
    label: gtk4::Label,
    css_provider: gtk4::CssProvider,
    x11_mode: bool,
}

impl Overlay {
    pub fn new(
        app: &gtk4::Application,
        config: &OverlayConfig,
        screen_index: usize,
        x11_mode: bool,
    ) -> anyhow::Result<Self> {
        if !x11_mode {
            let hint = if cfg!(feature = "x11") {
                "Hint: run with --x11 to use XWayland (works on GNOME)."
            } else {
                "Hint: rebuild with the `x11` feature to enable XWayland support."
            };
            if !gtk4_layer_shell::is_supported() {
                anyhow::bail!(
                    "layer shell protocol not supported by your Wayland compositor.\n\
                     Ensure you are running a Wayland session (not X11) with a compositor\n\
                     that supports zwlr_layer_shell_v1 (Sway, Hyprland, etc.).\n\
                     {hint}"
                );
            }
        }

        let window = gtk4::ApplicationWindow::new(app);

        if x11_mode {
            // In X11 mode we manage the window directly -- no layer-shell.
            window.set_decorated(false);
        } else {
            // Layer shell setup -- must happen before first realization
            window.init_layer_shell();
            window.set_layer(match config.layer {
                OverlayLayer::Bottom => Layer::Bottom,
                OverlayLayer::Top => Layer::Top,
                OverlayLayer::Overlay => Layer::Overlay,
            });
            window.set_keyboard_mode(KeyboardMode::None);
            window.set_exclusive_zone(0);

            // Select monitor (layer-shell only)
            let display =
                gtk4::gdk::Display::default().ok_or_else(|| anyhow::anyhow!("no display found"))?;
            let monitors = display.monitors();
            if let Ok(index) = u32::try_from(screen_index)
                && let Some(obj) = monitors.item(index)
                && let Ok(monitor) = obj.downcast::<gtk4::gdk::Monitor>()
            {
                window.set_monitor(Some(&monitor));
            }
        }

        // Build the UI: a box (panel) containing a label
        let label = gtk4::Label::new(None);
        label.set_wrap(true);
        label.set_xalign(0.0);
        label.add_css_class("overlay-text");

        let panel = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        panel.add_css_class("overlay-panel");
        panel.append(&label);

        window.set_child(Some(&panel));

        // Load a CSS provider for dynamic styling
        let display =
            gtk4::gdk::Display::default().ok_or_else(|| anyhow::anyhow!("no display found"))?;
        let css_provider = gtk4::CssProvider::new();
        gtk4::style_context_add_provider_for_display(
            &display,
            &css_provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );

        let overlay = Self {
            window,
            label,
            css_provider,
            x11_mode,
        };

        overlay.apply_config(config);

        // Click-through: set an empty input region every time the surface is mapped.
        // In X11 mode, configure window properties at realize time (before
        // mapping) so the WM sees our position hints and state atoms when it
        // processes the map request.
        if x11_mode {
            #[cfg(feature = "x11")]
            {
                let win = overlay.window.clone();
                let cfg = config.clone();
                overlay.window.connect_realize(move |_| {
                    crate::x11::configure_overlay_window(&win, &cfg);
                });
            }
            let win = overlay.window.clone();
            overlay.window.connect_map(move |_| {
                set_empty_input_region(&win);
                #[cfg(feature = "x11")]
                crate::x11::apply_wm_state(&win);
            });
        } else {
            let win = overlay.window.clone();
            overlay.window.connect_map(move |_| {
                set_empty_input_region(&win);
            });
        }

        Ok(overlay)
    }

    pub fn apply_config(&self, config: &OverlayConfig) {
        // Text — show warnings instead of normal content when present
        if config.warnings.is_empty() {
            let text = if config.text.is_empty() {
                DEFAULT_TEXT
            } else {
                &config.text
            };
            self.label.set_text(text);
        } else {
            let msg = config
                .warnings
                .iter()
                .map(|w| format!("wanderlay: {w}"))
                .collect::<Vec<_>>()
                .join("\n");
            self.label.set_text(&msg);
        }

        // CSS
        let weight = if config.bold { "bold" } else { "normal" };
        let css = format!(
            r#"
            window {{
                background: transparent;
            }}
            .overlay-panel {{
                background: rgba(0, 0, 0, {opacity});
                border-radius: {BORDER_RADIUS_PX}px;
                padding: {PADDING_VERT_PX}px {PADDING_HORIZ_PX}px;
            }}
            .overlay-text {{
                color: {color};
                font-size: {size}px;
                font-weight: {weight};
                font-family: "{family}";
            }}
            "#,
            opacity = config.panel_opacity,
            color = config.text_color,
            size = config.font_size,
            family = config.font_family,
        );
        self.css_provider.load_from_string(&css);

        // Positioning — skip X11 reposition before the window is realized
        // (the connect_realize callback handles the initial position).
        if self.x11_mode {
            #[cfg(feature = "x11")]
            if self.window.is_realized() {
                crate::x11::reposition_overlay_window(&self.window, config);
            }
        } else {
            self.apply_position(config);
        }
    }

    fn apply_position(&self, config: &OverlayConfig) {
        // Reset all anchors and margins
        for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            self.window.set_anchor(edge, false);
            self.window.set_margin(edge, 0);
        }

        match config.position {
            Position::TopLeft => {
                self.window.set_anchor(Edge::Top, true);
                self.window.set_anchor(Edge::Left, true);
                self.window.set_margin(Edge::Top, config.margin_top);
                self.window.set_margin(Edge::Left, config.margin_left);
            }
            Position::TopRight => {
                self.window.set_anchor(Edge::Top, true);
                self.window.set_anchor(Edge::Right, true);
                self.window.set_margin(Edge::Top, config.margin_top);
                self.window.set_margin(Edge::Right, config.margin_right);
            }
            Position::BottomLeft => {
                self.window.set_anchor(Edge::Bottom, true);
                self.window.set_anchor(Edge::Left, true);
                self.window.set_margin(Edge::Bottom, config.margin_bottom);
                self.window.set_margin(Edge::Left, config.margin_left);
            }
            Position::BottomRight => {
                self.window.set_anchor(Edge::Bottom, true);
                self.window.set_anchor(Edge::Right, true);
                self.window.set_margin(Edge::Bottom, config.margin_bottom);
                self.window.set_margin(Edge::Right, config.margin_right);
            }
            Position::Custom => {
                self.window.set_anchor(Edge::Top, true);
                self.window.set_anchor(Edge::Left, true);
                self.window.set_margin(Edge::Top, config.y);
                self.window.set_margin(Edge::Left, config.x);
            }
        }
    }

    pub fn toggle(&self) {
        if self.window.is_visible() {
            self.hide();
        } else {
            self.show();
        }
    }

    pub fn show(&self) {
        self.window.present();
        set_empty_input_region(&self.window);
    }

    pub fn hide(&self) {
        self.window.set_visible(false);
    }
}

fn set_empty_input_region(window: &gtk4::ApplicationWindow) {
    if let Some(surface) = window.surface() {
        let empty = gtk4::cairo::Region::create();
        surface.set_input_region(&empty);
    }
}
