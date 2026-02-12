use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

use crate::config::{OverlayConfig, OverlayLayer, Position};

const DEFAULT_TEXT: &str = "wanderlay\nEdit ~/.config/wanderlay/config.toml to customise";

const BORDER_RADIUS_PX: u32 = 12;
const PADDING_VERT_PX: u32 = 12;
const PADDING_HORIZ_PX: u32 = 16;

/// Interval for X11 pointer-position polling used by dim-on-hover.
#[cfg(feature = "x11")]
const HOVER_POLL_MS: u64 = 50;

#[derive(Clone)]
pub struct Overlay {
    window: gtk4::ApplicationWindow,
    label: gtk4::Label,
    panel: gtk4::Box,
    css_provider: gtk4::CssProvider,
    /// Whether click-through (empty input region) is active.
    /// Always `true` in X11 mode; toggles in Wayland mode.
    click_through: Rc<Cell<bool>>,
    /// Current `dimOnHover` value in milliseconds, used to start/stop the
    /// X11 hover polling timer.
    dim_on_hover_ms: Rc<Cell<u32>>,
    /// Handle to the glib timer that polls pointer position (X11 only).
    hover_timer: Rc<RefCell<Option<gtk4::glib::SourceId>>>,
    /// Current layer, shared with the X11 `connect_map` callback.
    layer: Rc<Cell<OverlayLayer>>,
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

        // In X11 mode click-through is always active; hover is polled via x11rb.
        let click_through = Rc::new(Cell::new(x11_mode || config.dim_on_hover == 0));

        let overlay = Self {
            window,
            label,
            panel,
            css_provider,
            click_through,
            dim_on_hover_ms: Rc::new(Cell::new(config.dim_on_hover)),
            hover_timer: Rc::new(RefCell::new(None)),
            layer: Rc::new(Cell::new(config.layer)),
            x11_mode,
        };

        overlay.apply_config(config);

        // Wayland hover: EventControllerMotion fires when the input region is
        // non-empty (dim_on_hover > 0 in Wayland mode). In X11 mode hover is
        // detected via pointer polling instead, so this controller is a no-op.
        if !x11_mode {
            overlay.setup_hover_controller();
        }

        overlay.setup_callbacks(config);

        Ok(overlay)
    }

    fn setup_callbacks(&self, config: &OverlayConfig) {
        // Click-through: set an empty input region every time the surface is mapped.
        // In X11 mode, configure window properties at realize time (before
        // mapping) so the WM sees our position hints and state atoms when it
        // processes the map request.
        if self.x11_mode {
            #[cfg(feature = "x11")]
            {
                let win = self.window.clone();
                let cfg = config.clone();
                self.window.connect_realize(move |_| {
                    crate::x11::configure_overlay_window(&win, &cfg);
                });
            }
            let win = self.window.clone();
            let layer = self.layer.clone();
            self.window.connect_map(move |_| {
                set_empty_input_region(&win);
                #[cfg(feature = "x11")]
                crate::x11::apply_wm_state(&win, layer.get());
            });
        } else {
            let win = self.window.clone();
            let ct = self.click_through.clone();
            self.window.connect_map(move |_| {
                if ct.get() {
                    set_empty_input_region(&win);
                } else {
                    restore_input_region(&win);
                }
            });
        }
    }

    /// Attach a hover controller that toggles the `.dimmed` CSS class.
    ///
    /// Only used in Wayland mode. Fires when the input region is non-empty
    /// (i.e., when `dim_on_hover > 0` and click-through is disabled).
    fn setup_hover_controller(&self) {
        let hover = gtk4::EventControllerMotion::new();
        let panel_enter = self.panel.clone();
        hover.connect_enter(move |_, _, _| {
            panel_enter.add_css_class("dimmed");
        });
        let panel_leave = self.panel.clone();
        hover.connect_leave(move |_| {
            panel_leave.remove_css_class("dimmed");
        });
        self.window.add_controller(hover);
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

        // CSS — widget-level opacity so both background and text are affected
        let weight = if config.bold { "bold" } else { "normal" };
        let css = format!(
            r#"
            window {{
                background: transparent;
            }}
            .overlay-panel {{
                background: black;
                opacity: {opacity};
                border-radius: {BORDER_RADIUS_PX}px;
                padding: {PADDING_VERT_PX}px {PADDING_HORIZ_PX}px;
                transition: opacity {dim_on_hover}ms ease-in-out;
            }}
            .overlay-panel.dimmed {{
                opacity: 0;
            }}
            .overlay-text {{
                color: {color};
                font-size: {size}px;
                font-weight: {weight};
                font-family: "{family}";
            }}
            "#,
            opacity = config.panel_opacity,
            dim_on_hover = config.dim_on_hover,
            color = config.text_color,
            size = config.font_size,
            family = config.font_family,
        );
        self.css_provider.load_from_string(&css);

        // In X11 mode click-through is always active; in Wayland mode it
        // depends on dim_on_hover.
        let enable_click_through = self.x11_mode || config.dim_on_hover == 0;
        self.click_through.set(enable_click_through);
        self.dim_on_hover_ms.set(config.dim_on_hover);

        // Update input region on realized windows (initial state is handled
        // by the connect_map callback).
        if !self.x11_mode && self.window.is_realized() {
            if enable_click_through {
                self.panel.remove_css_class("dimmed");
                set_empty_input_region(&self.window);
            } else {
                restore_input_region(&self.window);
            }
        }

        // X11 hover polling
        self.update_hover_timer();

        // Layer
        self.layer.set(config.layer);
        if self.x11_mode {
            #[cfg(feature = "x11")]
            if self.window.is_realized() {
                crate::x11::apply_wm_state(&self.window, config.layer);
            }
        } else {
            self.window.set_layer(match config.layer {
                OverlayLayer::Bottom => Layer::Bottom,
                OverlayLayer::Top => Layer::Top,
                OverlayLayer::Overlay => Layer::Overlay,
            });
        }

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

    /// Start or stop the X11 hover polling timer based on the current
    /// `dim_on_hover_ms` value. No-op in Wayland mode.
    fn update_hover_timer(&self) {
        #[cfg(feature = "x11")]
        if self.x11_mode {
            if let Some(id) = self.hover_timer.borrow_mut().take() {
                id.remove();
            }
            self.panel.remove_css_class("dimmed");

            if self.dim_on_hover_ms.get() > 0 && self.window.is_realized() {
                let panel = self.panel.clone();
                let window = self.window.clone();
                let id = gtk4::glib::timeout_add_local(
                    Duration::from_millis(HOVER_POLL_MS),
                    move || {
                        let is_over = crate::x11::is_pointer_over_window(&window).unwrap_or(false);
                        if is_over {
                            panel.add_css_class("dimmed");
                        } else {
                            panel.remove_css_class("dimmed");
                        }
                        gtk4::glib::ControlFlow::Continue
                    },
                );
                *self.hover_timer.borrow_mut() = Some(id);
            }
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
        if self.click_through.get() {
            set_empty_input_region(&self.window);
        } else {
            restore_input_region(&self.window);
        }
        self.update_hover_timer();
    }

    pub fn hide(&self) {
        self.window.set_visible(false);
        self.panel.remove_css_class("dimmed");

        // Stop X11 hover polling while hidden
        #[cfg(feature = "x11")]
        if self.x11_mode {
            if let Some(id) = self.hover_timer.borrow_mut().take() {
                id.remove();
            }
        }
    }
}

fn set_empty_input_region(window: &gtk4::ApplicationWindow) {
    if let Some(surface) = window.surface() {
        let empty = gtk4::cairo::Region::create();
        surface.set_input_region(&empty);
    }
}

fn restore_input_region(window: &gtk4::ApplicationWindow) {
    if let Some(surface) = window.surface() {
        let rect = gtk4::cairo::RectangleInt::new(0, 0, 10_000, 10_000);
        let full = gtk4::cairo::Region::create_rectangle(&rect);
        surface.set_input_region(&full);
    }
}
