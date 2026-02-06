use crate::config::{OverlayConfig, Position};
use gtk4::prelude::*;
use x11rb::connection::Connection;
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{self, ConnectionExt as _};
use x11rb::wrapper::ConnectionExt as _;

/// `PPosition` flag for `WM_NORMAL_HINTS` — tells the WM the program
/// specified a position that should be respected.
const P_POSITION: u32 = 1 << 2;

/// Number of 32-bit fields in the ICCCM `WM_SIZE_HINTS` structure.
const WM_SIZE_HINTS_LEN: usize = 18;

/// Configure an overlay window using X11 properties.
///
/// Called at realize time (before mapping) so the WM sees our state atoms
/// and position hints when it processes the map request.
pub fn configure_overlay_window(window: &gtk4::ApplicationWindow, config: &OverlayConfig) {
    let Some((conn, xid, _root)) = connect_for_window(window) else {
        return;
    };

    set_wm_state_property(&conn, xid);
    set_position_hint(&conn, xid);
    set_empty_input_shape(&conn, xid);
    position_window(&conn, xid, window, config);

    if let Err(e) = conn.flush() {
        eprintln!("wanderlay: x11: failed to flush connection: {e}");
    }
}

/// Send `_NET_WM_STATE` client messages to add ABOVE, STICKY, `SKIP_TASKBAR`,
/// and `SKIP_PAGER` states on an already-mapped window.
///
/// Setting the property directly (as `set_wm_state_property` does) works for
/// unmapped windows per the EWMH spec, but GTK4 overwrites `_NET_WM_STATE`
/// during its own map sequence.  Sending client messages after mapping is the
/// reliable path — the WM processes them as state-change requests.
pub fn apply_wm_state(window: &gtk4::ApplicationWindow) {
    let Some((conn, xid, root)) = connect_for_window(window) else {
        return;
    };

    let Some(wm_state) = intern(&conn, b"_NET_WM_STATE") else {
        return;
    };

    let atom_names: &[&[u8]] = &[
        b"_NET_WM_STATE_ABOVE",
        b"_NET_WM_STATE_STICKY",
        b"_NET_WM_STATE_SKIP_TASKBAR",
        b"_NET_WM_STATE_SKIP_PAGER",
    ];

    let mask = xproto::EventMask::SUBSTRUCTURE_REDIRECT | xproto::EventMask::SUBSTRUCTURE_NOTIFY;

    for name in atom_names {
        let Some(atom) = intern(&conn, name) else {
            continue;
        };

        // _NET_WM_STATE_ADD = 1, source indication = 1 (application)
        let data: [u32; 5] = [1, atom, 0, 1, 0];
        let event = xproto::ClientMessageEvent::new(32, xid, wm_state, data);

        if let Err(e) = conn.send_event(false, root, mask, event) {
            eprintln!("wanderlay: x11: failed to send _NET_WM_STATE message: {e}");
        }
    }

    if let Err(e) = conn.flush() {
        eprintln!("wanderlay: x11: failed to flush connection: {e}");
    }
}

/// Reposition an already-mapped overlay window via `_NET_MOVERESIZE_WINDOW`.
pub fn reposition_overlay_window(window: &gtk4::ApplicationWindow, config: &OverlayConfig) {
    let Some((conn, xid, root)) = connect_for_window(window) else {
        return;
    };

    moveresize_window(&conn, xid, root, window, config);

    if let Err(e) = conn.flush() {
        eprintln!("wanderlay: x11: failed to flush connection: {e}");
    }
}

/// Open an X11 connection and extract the window's xid and root window id.
fn connect_for_window(window: &gtk4::ApplicationWindow) -> Option<(impl Connection, u32, u32)> {
    let surface = window.surface().or_else(|| {
        eprintln!("wanderlay: x11: window has no surface yet");
        None
    })?;

    let x11_surface = surface
        .downcast::<gdk4_x11::X11Surface>()
        .ok()
        .or_else(|| {
            eprintln!("wanderlay: x11: surface is not an X11Surface");
            None
        })?;

    let display = x11_surface.display();
    let x11_display = display
        .downcast::<gdk4_x11::X11Display>()
        .ok()
        .or_else(|| {
            eprintln!("wanderlay: x11: display is not an X11Display");
            None
        })?;

    // gdk4_x11::X11Surface::xid() returns libc::c_ulong (u64 on 64-bit).
    // X11 window IDs are always 32-bit values stored in a 64-bit field on
    // 64-bit systems, so truncation is expected and correct.
    #[allow(clippy::cast_possible_truncation)]
    let xid = x11_surface.xid() as u32;

    #[allow(clippy::cast_possible_truncation)]
    let root = x11_display.xrootwindow() as u32;

    let (conn, _screen_num) = x11rb::connect(None).ok().or_else(|| {
        eprintln!("wanderlay: x11: failed to connect to X server");
        None
    })?;

    Some((conn, xid, root))
}

/// Set `_NET_WM_STATE` as a property on an unmapped window.
///
/// For unmapped windows the EWMH spec says to set the property directly
/// (not via client messages). The WM reads this when processing the map request.
fn set_wm_state_property(conn: &impl Connection, xid: u32) {
    let Some(wm_state) = intern(conn, b"_NET_WM_STATE") else {
        return;
    };

    let atom_names: &[&[u8]] = &[
        b"_NET_WM_STATE_ABOVE",
        b"_NET_WM_STATE_STICKY",
        b"_NET_WM_STATE_SKIP_TASKBAR",
        b"_NET_WM_STATE_SKIP_PAGER",
    ];

    let atoms: Vec<u32> = atom_names
        .iter()
        .filter_map(|name| intern(conn, name))
        .collect();

    if let Err(e) = conn.change_property32(
        xproto::PropMode::REPLACE,
        xid,
        wm_state,
        xproto::AtomEnum::ATOM,
        &atoms,
    ) {
        eprintln!("wanderlay: x11: failed to set _NET_WM_STATE property: {e}");
    }
}

/// Set `WM_NORMAL_HINTS` with the `PPosition` flag so the WM respects our
/// position instead of applying its own placement algorithm.
fn set_position_hint(conn: &impl Connection, xid: u32) {
    let Some(wm_normal_hints) = intern(conn, b"WM_NORMAL_HINTS") else {
        return;
    };
    let Some(wm_size_hints) = intern(conn, b"WM_SIZE_HINTS") else {
        return;
    };

    let mut hints = [0u32; WM_SIZE_HINTS_LEN];
    hints[0] = P_POSITION; // flags field

    if let Err(e) = conn.change_property32(
        xproto::PropMode::REPLACE,
        xid,
        wm_normal_hints,
        wm_size_hints,
        &hints,
    ) {
        eprintln!("wanderlay: x11: failed to set WM_NORMAL_HINTS: {e}");
    }
}

/// Set an empty input shape on the window so all clicks pass through.
fn set_empty_input_shape(conn: &impl Connection, xid: u32) {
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

/// Position the window on screen via `ConfigureWindow`.
///
/// Used before mapping when the WM hasn't taken over yet.
fn position_window(
    conn: &impl Connection,
    xid: u32,
    window: &gtk4::ApplicationWindow,
    config: &OverlayConfig,
) {
    let (x, y) = compute_window_position(window, config);
    let values = xproto::ConfigureWindowAux::new().x(x).y(y);

    if let Err(e) = conn.configure_window(xid, &values) {
        eprintln!("wanderlay: x11: failed to position window: {e}");
    }
}

/// Move a mapped window via `_NET_MOVERESIZE_WINDOW` EWMH client message.
///
/// More reliable than `ConfigureWindow` for already-managed windows since
/// the WM processes the request through its normal move/resize path.
fn moveresize_window(
    conn: &impl Connection,
    xid: u32,
    root: u32,
    window: &gtk4::ApplicationWindow,
    config: &OverlayConfig,
) {
    let Some(moveresize) = intern(conn, b"_NET_MOVERESIZE_WINDOW") else {
        return;
    };

    let (x, y) = compute_window_position(window, config);

    // Gravity NorthWest (1) | x specified (bit 8) | y specified (bit 9)
    // | source = application (1 << 12)
    let flags: u32 = 1 | (1 << 8) | (1 << 9) | (1 << 12);

    #[allow(clippy::cast_sign_loss)]
    let data = [flags, x as u32, y as u32, 0, 0];
    let event = xproto::ClientMessageEvent::new(32, xid, moveresize, data);

    let mask = xproto::EventMask::SUBSTRUCTURE_REDIRECT | xproto::EventMask::SUBSTRUCTURE_NOTIFY;

    if let Err(e) = conn.send_event(false, root, mask, event) {
        eprintln!("wanderlay: x11: failed to send _NET_MOVERESIZE_WINDOW: {e}");
    }
}

/// Compute the target (x, y) position for the overlay based on config
/// and monitor geometry.
fn compute_window_position(window: &gtk4::ApplicationWindow, config: &OverlayConfig) -> (i32, i32) {
    let Some(display) = gtk4::gdk::Display::default() else {
        return (0, 0);
    };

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
    let win_w = if win_w > 0 { win_w } else { window.width() };
    let win_h = if win_h > 0 { win_h } else { window.height() };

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
