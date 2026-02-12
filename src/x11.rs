use crate::config::{OverlayConfig, OverlayLayer, Position};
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

/// EWMH state atoms applied regardless of layer.
const BASE_WM_STATE_ATOMS: &[&[u8]] = &[
    b"_NET_WM_STATE_STICKY",
    b"_NET_WM_STATE_SKIP_TASKBAR",
    b"_NET_WM_STATE_SKIP_PAGER",
];

/// Configure an overlay window using X11 properties.
///
/// Called at realize time (before mapping) so the WM sees our state atoms
/// and position hints when it processes the map request.
pub fn configure_overlay_window(window: &gtk4::ApplicationWindow, config: &OverlayConfig) {
    let Some((conn, xid, _root)) = connect_for_window(window) else {
        return;
    };

    set_wm_state_property(&conn, xid, config.layer);
    set_position_hint(&conn, xid);
    set_empty_input_shape(&conn, xid);
    position_window(&conn, xid, window, config);

    if let Err(e) = conn.flush() {
        eprintln!("wanderlay: x11: failed to flush connection: {e}");
    }
}

/// Check whether the mouse pointer is currently within the overlay window bounds.
///
/// Opens a fresh X11 connection to query the pointer and window geometry.
/// Returns `None` if any X11 call fails.
pub fn is_pointer_over_window(window: &gtk4::ApplicationWindow) -> Option<bool> {
    let (conn, xid, root) = connect_for_window(window)?;

    let ptr = conn.query_pointer(root).ok()?.reply().ok()?;
    let coords = conn
        .translate_coordinates(xid, root, 0, 0)
        .ok()?
        .reply()
        .ok()?;
    let geo = conn.get_geometry(xid).ok()?.reply().ok()?;

    let win_x = i32::from(coords.dst_x);
    let win_y = i32::from(coords.dst_y);
    let win_w = i32::from(geo.width);
    let win_h = i32::from(geo.height);
    let ptr_x = i32::from(ptr.root_x);
    let ptr_y = i32::from(ptr.root_y);

    Some(ptr_x >= win_x && ptr_x < win_x + win_w && ptr_y >= win_y && ptr_y < win_y + win_h)
}

/// Send `_NET_WM_STATE` client messages to apply the correct stacking and
/// base state atoms on an already-mapped window.
///
/// Setting the property directly (as `set_wm_state_property` does) works for
/// unmapped windows per the EWMH spec, but GTK4 overwrites `_NET_WM_STATE`
/// during its own map sequence.  Sending client messages after mapping is the
/// reliable path — the WM processes them as state-change requests.
pub fn apply_wm_state(window: &gtk4::ApplicationWindow, layer: OverlayLayer) {
    let Some((conn, xid, root)) = connect_for_window(window) else {
        return;
    };

    let Some(wm_state) = intern(&conn, b"_NET_WM_STATE") else {
        return;
    };

    let mask = xproto::EventMask::SUBSTRUCTURE_REDIRECT | xproto::EventMask::SUBSTRUCTURE_NOTIFY;

    for name in BASE_WM_STATE_ATOMS {
        send_wm_state_msg(&conn, xid, root, wm_state, mask, name, true);
    }

    // Add the stacking atom for the requested layer, remove the opposite.
    let below = layer == OverlayLayer::Bottom;
    send_wm_state_msg(
        &conn,
        xid,
        root,
        wm_state,
        mask,
        b"_NET_WM_STATE_ABOVE",
        !below,
    );
    send_wm_state_msg(
        &conn,
        xid,
        root,
        wm_state,
        mask,
        b"_NET_WM_STATE_BELOW",
        below,
    );

    if let Err(e) = conn.flush() {
        eprintln!("wanderlay: x11: failed to flush connection: {e}");
    }
}

/// Send a single `_NET_WM_STATE` add/remove client message.
fn send_wm_state_msg(
    conn: &impl Connection,
    xid: u32,
    root: u32,
    wm_state: u32,
    mask: xproto::EventMask,
    atom_name: &[u8],
    add: bool,
) {
    let Some(atom) = intern(conn, atom_name) else {
        return;
    };
    // action: 0 = REMOVE, 1 = ADD; source indication = 1 (application)
    let action = u32::from(add);
    let data: [u32; 5] = [action, atom, 0, 1, 0];
    let event = xproto::ClientMessageEvent::new(32, xid, wm_state, data);
    if let Err(e) = conn.send_event(false, root, mask, event) {
        eprintln!("wanderlay: x11: failed to send _NET_WM_STATE message: {e}");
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

    // Same truncation rationale as xid above — root window IDs are 32-bit.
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
fn set_wm_state_property(conn: &impl Connection, xid: u32, layer: OverlayLayer) {
    let Some(wm_state) = intern(conn, b"_NET_WM_STATE") else {
        return;
    };

    let stacking_atom: &[u8] = match layer {
        OverlayLayer::Bottom => b"_NET_WM_STATE_BELOW",
        OverlayLayer::Top | OverlayLayer::Overlay => b"_NET_WM_STATE_ABOVE",
    };

    let atoms: Vec<u32> = BASE_WM_STATE_ATOMS
        .iter()
        .copied()
        .chain(std::iter::once(stacking_atom))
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
    let atom = conn
        .intern_atom(false, name)
        .ok()
        .and_then(|cookie| cookie.reply().ok())
        .map(|reply| reply.atom);

    if atom.is_none() {
        eprintln!(
            "wanderlay: x11: failed to intern atom '{}'",
            String::from_utf8_lossy(name)
        );
    }

    atom
}
