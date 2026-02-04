use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

use crate::config::{OverlayConfig, Position};

#[derive(Clone)]
pub struct Overlay {
    window: gtk4::ApplicationWindow,
    label: gtk4::Label,
    css_provider: gtk4::CssProvider,
}

impl Overlay {
    pub fn new(app: &gtk4::Application, config: &OverlayConfig, screen_index: usize) -> Self {
        let window = gtk4::ApplicationWindow::new(app);

        // Layer shell setup — must happen before first realization
        window.init_layer_shell();
        window.set_layer(Layer::Overlay);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_exclusive_zone(0);

        // Select monitor
        let display = gtk4::gdk::Display::default().expect("no display");
        let monitors = display.monitors();
        if (screen_index as u32) < monitors.n_items() {
            if let Some(obj) = monitors.item(screen_index as u32) {
                if let Ok(monitor) = obj.downcast::<gtk4::gdk::Monitor>() {
                    window.set_monitor(Some(&monitor));
                }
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
        };

        overlay.apply_config(config);

        // Click-through: set an empty input region every time the surface is mapped
        let win = overlay.window.clone();
        overlay.window.connect_map(move |_| {
            set_empty_input_region(&win);
        });

        overlay
    }

    pub fn apply_config(&self, config: &OverlayConfig) {
        // Text
        let text = if config.text.is_empty() {
            "\u{2328} Keybindings:\n\u{2022} Super+Enter \u{2014} Terminal\n\u{2022} Ctrl+Alt+H \u{2014} Toggle Overlay"
        } else {
            &config.text
        };
        self.label.set_text(text);

        // CSS
        let css = format!(
            r#"
            window {{
                background: transparent;
            }}
            .overlay-panel {{
                background: rgba(0, 0, 0, {opacity});
                border-radius: 12px;
                padding: 12px 16px;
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
            weight = if config.bold { "bold" } else { "normal" },
            family = config.font_family,
        );
        self.css_provider.load_from_string(&css);

        // Positioning
        self.apply_position(config);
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
