use configparser::ini::Ini;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::mpsc;

use crate::Command;

// Default configuration values
const DEFAULT_FONT_FAMILY: &str = "monospace";
const DEFAULT_FONT_SIZE: i32 = 28;
const DEFAULT_TEXT_COLOR: &str = "#FFFFFF";
const DEFAULT_PANEL_OPACITY: f64 = 0.35;
const DEFAULT_MARGIN: i32 = 16;
const CONFIG_SECTION: &str = "General";

#[derive(Debug, Clone, Default, PartialEq)]
pub enum OverlayLayer {
    Bottom,
    Top,
    #[default]
    Overlay,
}

impl FromStr for OverlayLayer {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_lowercase().as_str() {
            "bottom" => Ok(Self::Bottom),
            "top" => Ok(Self::Top),
            "overlay" => Ok(Self::Overlay),
            _ => Err(()),
        }
    }
}

impl fmt::Display for OverlayLayer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bottom => write!(f, "bottom"),
            Self::Top => write!(f, "top"),
            Self::Overlay => write!(f, "overlay"),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Position {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
    Custom,
}

impl FromStr for Position {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_lowercase().as_str() {
            "top-left" => Ok(Self::TopLeft),
            "top-right" => Ok(Self::TopRight),
            "bottom-left" => Ok(Self::BottomLeft),
            "bottom-right" => Ok(Self::BottomRight),
            "custom" => Ok(Self::Custom),
            _ => Err(()),
        }
    }
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TopLeft => write!(f, "top-left"),
            Self::TopRight => write!(f, "top-right"),
            Self::BottomLeft => write!(f, "bottom-left"),
            Self::BottomRight => write!(f, "bottom-right"),
            Self::Custom => write!(f, "custom"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct OverlayConfig {
    pub text: String,
    pub text_file: Option<PathBuf>,
    pub font_family: String,
    pub font_size: i32,
    pub text_color: String,
    pub bold: bool,
    pub panel_opacity: f64,
    pub layer: OverlayLayer,
    pub position: Position,
    pub margin_top: i32,
    pub margin_right: i32,
    pub margin_bottom: i32,
    pub margin_left: i32,
    pub x: i32,
    pub y: i32,
}

impl Default for OverlayConfig {
    fn default() -> Self {
        Self {
            text: String::new(),
            text_file: None,
            font_family: String::from(DEFAULT_FONT_FAMILY),
            font_size: DEFAULT_FONT_SIZE,
            text_color: String::from(DEFAULT_TEXT_COLOR),
            bold: true,
            panel_opacity: DEFAULT_PANEL_OPACITY,
            layer: OverlayLayer::default(),
            position: Position::default(),
            margin_top: DEFAULT_MARGIN,
            margin_right: DEFAULT_MARGIN,
            margin_bottom: DEFAULT_MARGIN,
            margin_left: DEFAULT_MARGIN,
            x: 0,
            y: 0,
        }
    }
}

/// Helper to extract an `i32` from configparser, converting its `Result<Option<i64>, _>` to
/// a plain `Option<i32>` via saturating conversion.
fn get_int(ini: &Ini, key: &str) -> Option<i32> {
    ini.getint(CONFIG_SECTION, key)
        .ok()
        .flatten()
        .map(|v| i32::try_from(v.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or(0))
}

/// Helper to extract a `bool` from configparser.
fn get_bool(ini: &Ini, key: &str) -> Option<bool> {
    ini.getbool(CONFIG_SECTION, key).ok().flatten()
}

/// Helper to extract an `f64` from configparser.
fn get_float(ini: &Ini, key: &str) -> Option<f64> {
    ini.getfloat(CONFIG_SECTION, key).ok().flatten()
}

/// Returns true if `color` looks like a valid CSS color value.
///
/// Accepts:
/// - Hex colors: `#` followed by exactly 3, 4, 6, or 8 hex digits
/// - Named colors: a non-empty string of ASCII alphabetic characters
fn is_valid_css_color(color: &str) -> bool {
    if let Some(hex) = color.strip_prefix('#') {
        let len = hex.len();
        (len == 3 || len == 4 || len == 6 || len == 8) && hex.chars().all(|c| c.is_ascii_hexdigit())
    } else {
        !color.is_empty() && color.chars().all(|c| c.is_ascii_alphabetic())
    }
}

impl OverlayConfig {
    pub fn load(path: &Path) -> Self {
        let mut cfg = Self::default();

        if !path.exists() {
            return cfg;
        }

        let mut ini = Ini::new();
        // Don't treat '#' as a comment character — it's used in hex color values
        ini.set_comment_symbols(&[';']);
        if ini.load(path).is_err() {
            eprintln!("wanderlay: failed to parse config: {}", path.display());
            return cfg;
        }

        // Text: textFile takes priority over text
        if let Some(text_file) = ini.get(CONFIG_SECTION, "textFile") {
            let expanded = expand_home(&text_file);
            if let Ok(content) = std::fs::read_to_string(&expanded) {
                cfg.text = content.trim_end_matches('\n').to_string();
                cfg.text_file = Some(expanded);
            }
        } else if let Some(text) = ini.get(CONFIG_SECTION, "text") {
            cfg.text = text.replace("\\n", "\n");
        }

        if let Some(v) = ini.get(CONFIG_SECTION, "fontFamily") {
            cfg.font_family = v;
        }
        if let Some(v) = get_int(&ini, "fontSize") {
            cfg.font_size = v;
        }
        if let Some(v) = ini.get(CONFIG_SECTION, "textColor") {
            cfg.text_color = v;
        }
        if let Some(v) = get_bool(&ini, "bold") {
            cfg.bold = v;
        }
        if let Some(v) = get_float(&ini, "panelOpacity") {
            cfg.panel_opacity = v;
        }
        if let Some(v) = ini.get(CONFIG_SECTION, "layer") {
            cfg.layer = v.parse().unwrap_or_default();
        }
        if let Some(v) = ini.get(CONFIG_SECTION, "position") {
            cfg.position = v.parse().unwrap_or_default();
        }
        if let Some(v) = get_int(&ini, "marginTop") {
            cfg.margin_top = v;
        }
        if let Some(v) = get_int(&ini, "marginRight") {
            cfg.margin_right = v;
        }
        if let Some(v) = get_int(&ini, "marginBottom") {
            cfg.margin_bottom = v;
        }
        if let Some(v) = get_int(&ini, "marginLeft") {
            cfg.margin_left = v;
        }
        if let Some(v) = get_int(&ini, "x") {
            cfg.x = v;
        }
        if let Some(v) = get_int(&ini, "y") {
            cfg.y = v;
        }

        // Validate and clamp parsed values
        cfg.font_size = cfg.font_size.clamp(1, 1000);
        cfg.panel_opacity = cfg.panel_opacity.clamp(0.0, 1.0);
        cfg.margin_top = cfg.margin_top.clamp(0, 10000);
        cfg.margin_right = cfg.margin_right.clamp(0, 10000);
        cfg.margin_bottom = cfg.margin_bottom.clamp(0, 10000);
        cfg.margin_left = cfg.margin_left.clamp(0, 10000);
        cfg.x = cfg.x.clamp(0, 10000);
        cfg.y = cfg.y.clamp(0, 10000);

        if !is_valid_css_color(&cfg.text_color) {
            eprintln!(
                "wanderlay: invalid text_color '{}', resetting to default '{DEFAULT_TEXT_COLOR}'",
                cfg.text_color
            );
            cfg.text_color = String::from(DEFAULT_TEXT_COLOR);
        }

        cfg
    }
}

pub fn config_path() -> PathBuf {
    if let Ok(p) = std::env::var("WANDERLAY_CONFIG") {
        return PathBuf::from(p);
    }
    let mut p = dirs_config_path();
    p.push("wanderlay");
    p.push("config.ini");
    p
}

pub fn watch(
    config_path: PathBuf,
    text_file: Option<PathBuf>,
    sender: async_channel::Sender<Command>,
) -> mpsc::Sender<Option<PathBuf>> {
    let (control_tx, control_rx) = mpsc::channel::<Option<PathBuf>>();
    let config_dir = config_path.parent().map(Path::to_path_buf);

    std::thread::spawn(move || {
        let mut watcher =
            notify::recommended_watcher(move |res: Result<notify::Event, notify::Error>| {
                if let Ok(event) = res
                    && (event.kind.is_modify() || event.kind.is_create())
                {
                    let _ = sender.try_send(Command::Reload);
                }
            })
            .expect("failed to create file watcher");

        if config_path.exists() {
            let _ = watcher.watch(&config_path, RecursiveMode::NonRecursive);
        }
        if let Some(ref dir) = config_dir {
            let _ = watcher.watch(dir, RecursiveMode::NonRecursive);
        }

        let mut watched_text_file: Option<PathBuf> = None;
        update_text_file_watch(&mut watcher, &mut watched_text_file, text_file);

        // Block on the control channel instead of a condvar. This keeps the
        // watcher alive and lets the GTK thread update which text file is
        // watched after config reloads.
        while let Ok(new_path) = control_rx.recv() {
            update_text_file_watch(&mut watcher, &mut watched_text_file, new_path);
        }
    });

    control_tx
}

fn update_text_file_watch(
    watcher: &mut RecommendedWatcher,
    current: &mut Option<PathBuf>,
    new_path: Option<PathBuf>,
) {
    if let Some(old) = current.as_deref() {
        let _ = watcher.unwatch(old);
    }
    if let Some(path) = &new_path
        && path.exists()
    {
        let _ = watcher.watch(path, RecursiveMode::NonRecursive);
    }
    *current = new_path;
}

fn dirs_config_path() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        return PathBuf::from(xdg);
    }
    if let Some(config) = dirs::config_dir() {
        return config;
    }
    // Last resort: fall back to $HOME/.config
    let home = std::env::var("HOME").unwrap_or_else(|_| {
        eprintln!("wanderlay: $HOME is not set, using /tmp/wanderlay-fallback as config base");
        String::from("/tmp/wanderlay-fallback")
    });
    PathBuf::from(home).join(".config")
}

fn expand_home(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        let home = dirs::home_dir().unwrap_or_else(|| {
            PathBuf::from(
                std::env::var("HOME").unwrap_or_else(|_| String::from("/tmp/wanderlay-fallback")),
            )
        });
        home.join(rest)
    } else {
        PathBuf::from(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_has_expected_values() {
        let cfg = OverlayConfig::default();
        assert_eq!(cfg.text, "");
        assert_eq!(cfg.text_file, None);
        assert_eq!(cfg.font_family, "monospace");
        assert_eq!(cfg.font_size, 28);
        assert_eq!(cfg.text_color, "#FFFFFF");
        assert!(cfg.bold);
        assert!((cfg.panel_opacity - 0.35).abs() < f64::EPSILON);
        assert_eq!(cfg.layer, OverlayLayer::Overlay);
        assert_eq!(cfg.position, Position::TopRight);
        assert_eq!(cfg.margin_top, 16);
        assert_eq!(cfg.margin_right, 16);
        assert_eq!(cfg.margin_bottom, 16);
        assert_eq!(cfg.margin_left, 16);
        assert_eq!(cfg.x, 0);
        assert_eq!(cfg.y, 0);
    }

    #[test]
    fn position_from_str_parses_all_variants() {
        assert_eq!("top-left".parse::<Position>(), Ok(Position::TopLeft));
        assert_eq!("top-right".parse::<Position>(), Ok(Position::TopRight));
        assert_eq!("bottom-left".parse::<Position>(), Ok(Position::BottomLeft));
        assert_eq!(
            "bottom-right".parse::<Position>(),
            Ok(Position::BottomRight)
        );
        assert_eq!("custom".parse::<Position>(), Ok(Position::Custom));
    }

    #[test]
    fn position_from_str_is_case_insensitive() {
        assert_eq!("TOP-LEFT".parse::<Position>(), Ok(Position::TopLeft));
        assert_eq!("Top-Right".parse::<Position>(), Ok(Position::TopRight));
    }

    #[test]
    fn position_from_str_rejects_unknown() {
        assert!("center".parse::<Position>().is_err());
        assert!("".parse::<Position>().is_err());
        assert!("topleft".parse::<Position>().is_err());
    }

    #[test]
    fn position_display_roundtrips_with_from_str() {
        let variants = [
            Position::TopLeft,
            Position::TopRight,
            Position::BottomLeft,
            Position::BottomRight,
            Position::Custom,
        ];
        for pos in &variants {
            let s = pos.to_string();
            let parsed: Position = s.parse().unwrap();
            assert_eq!(&parsed, pos);
        }
    }

    #[test]
    fn overlay_layer_from_str_parses_all_variants() {
        assert_eq!("bottom".parse::<OverlayLayer>(), Ok(OverlayLayer::Bottom));
        assert_eq!("top".parse::<OverlayLayer>(), Ok(OverlayLayer::Top));
        assert_eq!("overlay".parse::<OverlayLayer>(), Ok(OverlayLayer::Overlay));
    }

    #[test]
    fn overlay_layer_from_str_is_case_insensitive() {
        assert_eq!("BOTTOM".parse::<OverlayLayer>(), Ok(OverlayLayer::Bottom));
        assert_eq!("Top".parse::<OverlayLayer>(), Ok(OverlayLayer::Top));
        assert_eq!("OVERLAY".parse::<OverlayLayer>(), Ok(OverlayLayer::Overlay));
    }

    #[test]
    fn overlay_layer_from_str_rejects_unknown() {
        assert!("background".parse::<OverlayLayer>().is_err());
        assert!("".parse::<OverlayLayer>().is_err());
        assert!("above".parse::<OverlayLayer>().is_err());
    }

    #[test]
    fn overlay_layer_display_roundtrips_with_from_str() {
        let variants = [
            OverlayLayer::Bottom,
            OverlayLayer::Top,
            OverlayLayer::Overlay,
        ];
        for layer in &variants {
            let s = layer.to_string();
            let parsed: OverlayLayer = s.parse().unwrap();
            assert_eq!(&parsed, layer);
        }
    }

    #[test]
    fn load_nonexistent_path_returns_defaults() {
        let cfg = OverlayConfig::load(Path::new("/tmp/wanderlay-test-nonexistent-12345.ini"));
        let def = OverlayConfig::default();
        assert_eq!(cfg.font_size, def.font_size);
        assert_eq!(cfg.text_color, def.text_color);
        assert_eq!(cfg.position, def.position);
        assert!((cfg.panel_opacity - def.panel_opacity).abs() < f64::EPSILON);
    }

    #[test]
    fn load_valid_ini_parses_correctly() {
        let dir = std::env::temp_dir();
        let path = dir.join("wanderlay-test-valid.ini");
        let content = "\
[General]
text = hello\\nworld
fontFamily = serif
fontSize = 42
textColor = #FF0000
bold = false
panelOpacity = 0.8
layer = bottom
position = bottom-left
marginTop = 10
marginRight = 20
marginBottom = 30
marginLeft = 40
x = 100
y = 200
";
        std::fs::write(&path, content).unwrap();
        let cfg = OverlayConfig::load(&path);
        std::fs::remove_file(&path).ok();

        assert_eq!(cfg.text, "hello\nworld");
        assert_eq!(cfg.text_file, None);
        assert_eq!(cfg.font_family, "serif");
        assert_eq!(cfg.font_size, 42);
        assert_eq!(cfg.text_color, "#FF0000");
        assert!(!cfg.bold);
        assert!((cfg.panel_opacity - 0.8).abs() < f64::EPSILON);
        assert_eq!(cfg.layer, OverlayLayer::Bottom);
        assert_eq!(cfg.position, Position::BottomLeft);
        assert_eq!(cfg.margin_top, 10);
        assert_eq!(cfg.margin_right, 20);
        assert_eq!(cfg.margin_bottom, 30);
        assert_eq!(cfg.margin_left, 40);
        assert_eq!(cfg.x, 100);
        assert_eq!(cfg.y, 200);
    }

    #[test]
    fn config_path_respects_env_var() {
        let key = "WANDERLAY_CONFIG";
        let original = std::env::var(key).ok();

        // SAFETY: this test is run single-threaded (cargo test runs each test
        // function sequentially within a process; no other thread reads this
        // env var concurrently in test context).
        unsafe { std::env::set_var(key, "/custom/path/config.ini") };
        let p = config_path();
        assert_eq!(p, PathBuf::from("/custom/path/config.ini"));

        // Restore
        unsafe {
            match original {
                Some(v) => std::env::set_var(key, v),
                None => std::env::remove_var(key),
            }
        }
    }

    #[test]
    fn expand_home_expands_tilde() {
        // expand_home should expand ~/foo using the home directory
        let result = expand_home("~/foo/bar");
        // It should not start with "~/"
        assert!(!result.to_string_lossy().starts_with("~/"));
        // It should end with "foo/bar"
        assert!(result.to_string_lossy().ends_with("foo/bar"));
    }

    #[test]
    fn expand_home_passes_through_absolute_path() {
        let result = expand_home("/absolute/path");
        assert_eq!(result, PathBuf::from("/absolute/path"));
    }

    #[test]
    fn expand_home_passes_through_relative_path() {
        let result = expand_home("relative/path");
        assert_eq!(result, PathBuf::from("relative/path"));
    }

    #[test]
    fn validation_clamps_font_size() {
        let dir = std::env::temp_dir();
        let path = dir.join("wanderlay-test-fontsize.ini");

        // fontSize too large
        std::fs::write(&path, "[General]\nfontSize = 9999\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert_eq!(cfg.font_size, 1000);

        // fontSize too small
        std::fs::write(&path, "[General]\nfontSize = -5\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert_eq!(cfg.font_size, 1);

        // fontSize zero
        std::fs::write(&path, "[General]\nfontSize = 0\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert_eq!(cfg.font_size, 1);

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn validation_clamps_opacity() {
        let dir = std::env::temp_dir();
        let path = dir.join("wanderlay-test-opacity.ini");

        std::fs::write(&path, "[General]\npanelOpacity = 2.5\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert!((cfg.panel_opacity - 1.0).abs() < f64::EPSILON);

        std::fs::write(&path, "[General]\npanelOpacity = -0.5\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert!((cfg.panel_opacity - 0.0).abs() < f64::EPSILON);

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn validation_resets_invalid_color() {
        let dir = std::env::temp_dir();
        let path = dir.join("wanderlay-test-color.ini");

        // Invalid: not a hex color and not alphabetic
        std::fs::write(&path, "[General]\ntextColor = 123abc\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert_eq!(cfg.text_color, DEFAULT_TEXT_COLOR);

        // Invalid: hex with wrong length
        std::fs::write(&path, "[General]\ntextColor = #12345\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert_eq!(cfg.text_color, DEFAULT_TEXT_COLOR);

        // Valid hex colors
        std::fs::write(&path, "[General]\ntextColor = #FFF\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert_eq!(cfg.text_color, "#FFF");

        std::fs::write(&path, "[General]\ntextColor = #AABB00CC\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert_eq!(cfg.text_color, "#AABB00CC");

        // Valid named color
        std::fs::write(&path, "[General]\ntextColor = red\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert_eq!(cfg.text_color, "red");

        // Empty string is invalid
        std::fs::write(&path, "[General]\ntextColor = \n").unwrap();
        let cfg = OverlayConfig::load(&path);
        // configparser may return None for empty value, so default is used
        // Either way the result should be valid
        assert!(is_valid_css_color(&cfg.text_color));

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn validation_clamps_margins() {
        let dir = std::env::temp_dir();
        let path = dir.join("wanderlay-test-margins.ini");

        std::fs::write(&path, "[General]\nmarginTop = 99999\nmarginLeft = -10\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert_eq!(cfg.margin_top, 10000);
        assert_eq!(cfg.margin_left, 0);

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn is_valid_css_color_accepts_valid() {
        assert!(is_valid_css_color("#FFF"));
        assert!(is_valid_css_color("#FFFF"));
        assert!(is_valid_css_color("#FF00FF"));
        assert!(is_valid_css_color("#FF00FF00"));
        assert!(is_valid_css_color("red"));
        assert!(is_valid_css_color("cornflowerblue"));
    }

    #[test]
    fn is_valid_css_color_rejects_invalid() {
        assert!(!is_valid_css_color(""));
        assert!(!is_valid_css_color("#"));
        assert!(!is_valid_css_color("#12"));
        assert!(!is_valid_css_color("#12345"));
        assert!(!is_valid_css_color("#GGGGGG"));
        assert!(!is_valid_css_color("123"));
        assert!(!is_valid_css_color("red1"));
    }

    #[test]
    fn load_text_file_sets_path_and_content() {
        let dir = std::env::temp_dir();
        let text_path = dir.join("wanderlay-test-textfile.txt");
        let config_path = dir.join("wanderlay-test-textfile.ini");

        std::fs::write(&text_path, "hello from file\n").unwrap();
        let content = format!("[General]\ntextFile = {}\n", text_path.display());
        std::fs::write(&config_path, content).unwrap();

        let cfg = OverlayConfig::load(&config_path);

        std::fs::remove_file(&text_path).ok();
        std::fs::remove_file(&config_path).ok();

        assert_eq!(cfg.text, "hello from file");
        assert_eq!(cfg.text_file, Some(text_path));
    }

    #[test]
    fn load_text_file_nonexistent_leaves_none() {
        let dir = std::env::temp_dir();
        let config_path = dir.join("wanderlay-test-textfile-noexist.ini");

        std::fs::write(
            &config_path,
            "[General]\ntextFile = /tmp/wanderlay-nonexistent-file-12345.txt\n",
        )
        .unwrap();

        let cfg = OverlayConfig::load(&config_path);

        std::fs::remove_file(&config_path).ok();

        assert_eq!(cfg.text, "");
        assert_eq!(cfg.text_file, None);
    }
}
