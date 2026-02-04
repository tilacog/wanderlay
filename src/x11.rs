use gtk4::prelude::*;
use x11rb::connection::Connection;
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{self, ConnectionExt as _};
use x11rb::wrapper::ConnectionExt as _;

use crate::config::{OverlayConfig, Position};

/// `_NET_WM_STATE` action: add the specified property.
const NET_WM_STATE_ADD: u32 = 1;
/// Source indication for EWMH client messages: normal application.
const SOURCE_APPLICATION: u32 = 1;

/// Configure an overlay window using X11 properties for dock-like behavior.
///
/// This sets `_NET_WM_WINDOW_TYPE` to `DOCK` (always visible, no taskbar entry),
/// adds `_NET_WM_STATE_ABOVE` and `_NET_WM_STATE_STICKY` via EWMH client messages,
/// sets an empty input shape for click-through, and positions the window according
/// to the overlay configuration.
pub fn configure_overlay_window(window: &gtk4::ApplicationWindow, config: &OverlayConfig) {
    let Some(surface) = window.surface() else {
        eprintln!("wanderlay: x11: window has no surface yet");
        return;
    };

    let Ok(x11_surface) = surface.downcast::<gdk4_x11::X11Surface>() else {
        eprintln!("wanderlay: x11: surface is not an X11Surface");
        return;
    };

    let display = x11_surface.display();
    let Ok(x11_display) = display.downcast::<gdk4_x11::X11Display>() else {
        eprintln!("wanderlay: x11: display is not an X11Display");
        return;
    };

    // gdk4_x11::X11Surface::xid() returns libc::c_ulong (u64 on 64-bit).
    // X11 window IDs are always 32-bit values stored in a 64-bit field on
    // 64-bit systems, so truncation is expected and correct.
    #[allow(clippy::cast_possible_truncation)]
    let xid = x11_surface.xid() as u32;

    #[allow(clippy::cast_possible_truncation)]
    let root = x11_display.xrootwindow() as u32;

    let Ok((conn, _screen_num)) = x11rb::connect(None) else {
        eprintln!("wanderlay: x11: failed to connect to X server");
        return;
    };

    set_window_type_dock(&conn, xid);
    set_wm_state_above_sticky(&conn, xid, root);
    set_empty_input_shape(&conn, xid);
    position_window(&conn, xid, window, config);

    if let Err(e) = conn.flush() {
        eprintln!("wanderlay: x11: failed to flush connection: {e}");
    }
}

/// Set `_NET_WM_WINDOW_TYPE` to `_NET_WM_WINDOW_TYPE_DOCK`.
fn set_window_type_dock(conn: &impl Connection, xid: u32) {
    let Some(wm_type) = intern(conn, b"_NET_WM_WINDOW_TYPE") else {
        return;
    };
    let Some(dock) = intern(conn, b"_NET_WM_WINDOW_TYPE_DOCK") else {
        return;
    };

    if let Err(e) = conn.change_property32(
        xproto::PropMode::REPLACE,
        xid,
        wm_type,
        xproto::AtomEnum::ATOM,
        &[dock],
    ) {
        eprintln!("wanderlay: x11: failed to set _NET_WM_WINDOW_TYPE: {e}");
    }
}

/// Send `_NET_WM_STATE` client messages to add `ABOVE` and `STICKY` states.
fn set_wm_state_above_sticky(conn: &impl Connection, xid: u32, root: u32) {
    let Some(wm_state) = intern(conn, b"_NET_WM_STATE") else {
        return;
    };
    let Some(above) = intern(conn, b"_NET_WM_STATE_ABOVE") else {
        return;
    };
    let Some(sticky) = intern(conn, b"_NET_WM_STATE_STICKY") else {
        return;
    };

    // _NET_WM_STATE client message: data.l[0] = _NET_WM_STATE_ADD (1),
    // data.l[1] = first property, data.l[2] = second property (optional),
    // data.l[3] = source indication (1 = normal application).
    let data = [NET_WM_STATE_ADD, above, sticky, SOURCE_APPLICATION, 0];
    let event = xproto::ClientMessageEvent::new(32, xid, wm_state, data);

    let mask = xproto::EventMask::SUBSTRUCTURE_REDIRECT | xproto::EventMask::SUBSTRUCTURE_NOTIFY;

    if let Err(e) = conn.send_event(false, root, mask, event) {
        eprintln!("wanderlay: x11: failed to send _NET_WM_STATE message: {e}");
    }
}

/// Set an empty input shape on the window so all clicks pass through.
fn set_empty_input_shape(conn: &impl Connection, xid: u32) {
    // Setting the input shape to an empty list of rectangles makes the
    // entire window click-through.
    if let Err(e) = conn.shape_rectangles(
        shape::SO::SET,
        shape::SK::INPUT,
        xproto::ClipOrdering::UNSORTED,
        xid,
        0,
        0,
        &[],
    ) {
        eprintln!("wanderlay: x11: failed to set empty input shape: {e}");
    }
}

/// Position the window on screen according to the overlay config.
fn position_window(
    conn: &impl Connection,
    xid: u32,
    window: &gtk4::ApplicationWindow,
    config: &OverlayConfig,
) {
    let Some(display) = gtk4::gdk::Display::default() else {
        return;
    };

    // Get the monitor geometry for positioning
    let monitors = display.monitors();
    let (mon_x, mon_y, mon_w, mon_h) = if let Some(obj) = monitors.item(0)
        && let Ok(monitor) = obj.downcast::<gtk4::gdk::Monitor>()
    {
        let geo = monitor.geometry();
        (geo.x(), geo.y(), geo.width(), geo.height())
    } else {
        (0, 0, 1920, 1080)
    };

    // Get the natural size of the window content
    let (win_w, win_h) = window.default_size();
    // If the window hasn't reported a size yet, use its allocated size
    let win_w = if win_w > 0 { win_w } else { window.width() };
    let win_h = if win_h > 0 { win_h } else { window.height() };

    let (x, y) = compute_position(config, mon_x, mon_y, mon_w, mon_h, win_w, win_h);

    let values = xproto::ConfigureWindowAux::new().x(x).y(y);

    if let Err(e) = conn.configure_window(xid, &values) {
        eprintln!("wanderlay: x11: failed to position window: {e}");
    }
}

/// Compute the target (x, y) position for the overlay based on config.
fn compute_position(
    config: &OverlayConfig,
    mon_x: i32,
    mon_y: i32,
    mon_w: i32,
    mon_h: i32,
    win_w: i32,
    win_h: i32,
) -> (i32, i32) {
    match config.position {
        Position::TopLeft => (mon_x + config.margin_left, mon_y + config.margin_top),
        Position::TopRight => (
            mon_x + mon_w - win_w - config.margin_right,
            mon_y + config.margin_top,
        ),
        Position::BottomLeft => (
            mon_x + config.margin_left,
            mon_y + mon_h - win_h - config.margin_bottom,
        ),
        Position::BottomRight => (
            mon_x + mon_w - win_w - config.margin_right,
            mon_y + mon_h - win_h - config.margin_bottom,
        ),
        Position::Custom => (mon_x + config.x, mon_y + config.y),
    }
}

/// Intern an atom, returning `None` and logging a warning on failure.
fn intern(conn: &impl Connection, name: &[u8]) -> Option<u32> {
    match conn.intern_atom(false, name) {
        Ok(cookie) => match cookie.reply() {
            Ok(reply) => Some(reply.atom),
            Err(e) => {
                eprintln!(
                    "wanderlay: x11: failed to intern atom '{}': {e}",
                    String::from_utf8_lossy(name)
                );
                None
            }
        },
        Err(e) => {
            eprintln!(
                "wanderlay: x11: failed to intern atom '{}': {e}",
                String::from_utf8_lossy(name)
            );
            None
        }
    }
}
