use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use serde::Deserialize;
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
const DEFAULT_DIM_ON_HOVER: u32 = 0;
const DEFAULT_MARGIN: i32 = 16;
const FALLBACK_HOME: &str = "/tmp/wanderlay-fallback";

/// Which Wayland layer-shell layer to place the overlay on.
///
/// Maps directly to [`gtk4_layer_shell::Layer`] variants.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OverlayLayer {
    /// Below normal windows. Used for desktop widgets or wallpapers.
    Bottom,
    /// Above normal windows but below fullscreen overlays. Used for panels and notifications.
    Top,
    /// The topmost layer, above everything including fullscreen windows.
    #[default]
    Overlay,
}

impl FromStr for OverlayLayer {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        if s.eq_ignore_ascii_case("bottom") {
            Ok(Self::Bottom)
        } else if s.eq_ignore_ascii_case("top") {
            Ok(Self::Top)
        } else if s.eq_ignore_ascii_case("overlay") {
            Ok(Self::Overlay)
        } else {
            Err(())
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

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case")]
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
        let s = s.trim();
        if s.eq_ignore_ascii_case("top-left") {
            Ok(Self::TopLeft)
        } else if s.eq_ignore_ascii_case("top-right") {
            Ok(Self::TopRight)
        } else if s.eq_ignore_ascii_case("bottom-left") {
            Ok(Self::BottomLeft)
        } else if s.eq_ignore_ascii_case("bottom-right") {
            Ok(Self::BottomRight)
        } else if s.eq_ignore_ascii_case("custom") {
            Ok(Self::Custom)
        } else {
            Err(())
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

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct OverlayConfig {
    pub text: String,
    #[serde(default, rename = "textFile")]
    text_file_raw: Option<String>,
    pub font_family: String,
    pub font_size: i32,
    pub text_color: String,
    pub bold: bool,
    pub panel_opacity: f64,
    pub dim_on_hover: u32,
    pub layer: OverlayLayer,
    pub position: Position,
    pub margin_top: i32,
    pub margin_right: i32,
    pub margin_bottom: i32,
    pub margin_left: i32,
    pub x: i32,
    pub y: i32,
    #[serde(skip)]
    pub text_file: Option<PathBuf>,
    #[serde(skip)]
    pub warnings: Vec<String>,
}

impl Default for OverlayConfig {
    fn default() -> Self {
        Self {
            text: String::new(),
            text_file_raw: None,
            font_family: String::from(DEFAULT_FONT_FAMILY),
            font_size: DEFAULT_FONT_SIZE,
            text_color: String::from(DEFAULT_TEXT_COLOR),
            bold: true,
            panel_opacity: DEFAULT_PANEL_OPACITY,
            dim_on_hover: DEFAULT_DIM_ON_HOVER,
            layer: OverlayLayer::default(),
            position: Position::default(),
            margin_top: DEFAULT_MARGIN,
            margin_right: DEFAULT_MARGIN,
            margin_bottom: DEFAULT_MARGIN,
            margin_left: DEFAULT_MARGIN,
            x: 0,
            y: 0,
            text_file: None,
            warnings: Vec::new(),
        }
    }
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
        let Ok(content) = std::fs::read_to_string(path) else {
            return Self::default();
        };

        let mut cfg: Self = match toml::from_str(&content) {
            Ok(c) => c,
            Err(e) => {
                let mut cfg = Self::default();
                cfg.warnings.push(format!("failed to parse config: {e}"));
                eprintln!("wanderlay: failed to parse config: {e}");
                return cfg;
            }
        };

        // textFile takes priority over text
        if let Some(raw_path) = cfg.text_file_raw.take() {
            let expanded = expand_home(&raw_path);
            if let Ok(file_content) = std::fs::read_to_string(&expanded) {
                cfg.text = file_content.trim_end_matches('\n').to_string();
                cfg.text_file = Some(expanded);
            }
        }

        // Validate and clamp parsed values
        cfg.font_size = cfg.font_size.clamp(1, 1000);
        cfg.panel_opacity = cfg.panel_opacity.clamp(0.0, 1.0);
        cfg.dim_on_hover = cfg.dim_on_hover.clamp(0, 10_000);
        cfg.margin_top = cfg.margin_top.clamp(0, 10000);
        cfg.margin_right = cfg.margin_right.clamp(0, 10000);
        cfg.margin_bottom = cfg.margin_bottom.clamp(0, 10000);
        cfg.margin_left = cfg.margin_left.clamp(0, 10000);
        cfg.x = cfg.x.clamp(0, 10000);
        cfg.y = cfg.y.clamp(0, 10000);

        if !is_valid_css_color(&cfg.text_color) {
            cfg.warnings.push(format!(
                "invalid textColor '{}', using default '{DEFAULT_TEXT_COLOR}'",
                cfg.text_color
            ));
            cfg.text_color = String::from(DEFAULT_TEXT_COLOR);
        }

        for w in &cfg.warnings {
            eprintln!("wanderlay: {w}");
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
    p.push("config.toml");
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
            if let Err(e) = watcher.watch(&config_path, RecursiveMode::NonRecursive) {
                eprintln!("wanderlay: failed to watch config file: {e}");
            }
        }
        if let Some(ref dir) = config_dir {
            if let Err(e) = watcher.watch(dir, RecursiveMode::NonRecursive) {
                eprintln!("wanderlay: failed to watch config directory: {e}");
            }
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
    if let Some(config) = dirs::config_dir() {
        return config;
    }
    // Last resort: fall back to $HOME/.config
    let home = std::env::var("HOME").unwrap_or_else(|_| {
        eprintln!("wanderlay: $HOME is not set, using {FALLBACK_HOME} as config base");
        String::from(FALLBACK_HOME)
    });
    PathBuf::from(home).join(".config")
}

fn expand_home(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        let home = dirs::home_dir().unwrap_or_else(|| {
            PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| String::from(FALLBACK_HOME)))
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
        assert_eq!(cfg.dim_on_hover, 0);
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
        let cfg = OverlayConfig::load(Path::new("/tmp/wanderlay-test-nonexistent-12345"));
        let def = OverlayConfig::default();
        assert_eq!(cfg.font_size, def.font_size);
        assert_eq!(cfg.text_color, def.text_color);
        assert_eq!(cfg.position, def.position);
        assert!((cfg.panel_opacity - def.panel_opacity).abs() < f64::EPSILON);
    }

    #[test]
    fn load_valid_toml_parses_correctly() {
        let dir = std::env::temp_dir();
        let path = dir.join("wanderlay-test-valid.toml");
        let content = r##"
text = "hello\nworld"
fontFamily = "serif"
fontSize = 42
textColor = "#FF0000"
bold = false
panelOpacity = 0.8
layer = "bottom"
position = "bottom-left"
marginTop = 10
marginRight = 20
marginBottom = 30
marginLeft = 40
x = 100
y = 200
"##;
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
        assert!(cfg.warnings.is_empty());
    }

    #[test]
    fn config_path_respects_env_var() {
        let key = "WANDERLAY_CONFIG";
        let original = std::env::var(key).ok();

        // SAFETY: this test is run single-threaded (cargo test runs each test
        // function sequentially within a process; no other thread reads this
        // env var concurrently in test context).
        unsafe { std::env::set_var(key, "/custom/path/config.toml") };
        let p = config_path();
        assert_eq!(p, PathBuf::from("/custom/path/config.toml"));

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
        let path = dir.join("wanderlay-test-fontsize.toml");

        // fontSize too large
        std::fs::write(&path, "fontSize = 9999\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert_eq!(cfg.font_size, 1000);

        // fontSize too small
        std::fs::write(&path, "fontSize = -5\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert_eq!(cfg.font_size, 1);

        // fontSize zero
        std::fs::write(&path, "fontSize = 0\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert_eq!(cfg.font_size, 1);

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn validation_clamps_opacity() {
        let dir = std::env::temp_dir();
        let path = dir.join("wanderlay-test-opacity.toml");

        std::fs::write(&path, "panelOpacity = 2.5\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert!((cfg.panel_opacity - 1.0).abs() < f64::EPSILON);

        std::fs::write(&path, "panelOpacity = -0.5\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert!((cfg.panel_opacity - 0.0).abs() < f64::EPSILON);

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn validation_resets_invalid_color() {
        let dir = std::env::temp_dir();
        let path = dir.join("wanderlay-test-color.toml");

        // Invalid: not a hex color and not alphabetic
        std::fs::write(&path, "textColor = \"123abc\"\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert_eq!(cfg.text_color, DEFAULT_TEXT_COLOR);
        assert!(cfg.warnings.iter().any(|w| w.contains("textColor")));

        // Invalid: hex with wrong length
        std::fs::write(&path, "textColor = \"#12345\"\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert_eq!(cfg.text_color, DEFAULT_TEXT_COLOR);
        assert!(cfg.warnings.iter().any(|w| w.contains("textColor")));

        // Valid hex colors
        std::fs::write(&path, "textColor = \"#FFF\"\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert_eq!(cfg.text_color, "#FFF");

        std::fs::write(&path, "textColor = \"#AABB00CC\"\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert_eq!(cfg.text_color, "#AABB00CC");

        // Valid named color
        std::fs::write(&path, "textColor = \"red\"\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert_eq!(cfg.text_color, "red");

        // Empty string is invalid
        std::fs::write(&path, "textColor = \"\"\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert_eq!(cfg.text_color, DEFAULT_TEXT_COLOR);

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn validation_clamps_dim_on_hover() {
        let dir = std::env::temp_dir();
        let path = dir.join("wanderlay-test-dim-on-hover.toml");

        std::fs::write(&path, "dimOnHover = 99999\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert_eq!(cfg.dim_on_hover, 10_000);

        std::fs::write(&path, "dimOnHover = 500\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        assert_eq!(cfg.dim_on_hover, 500);

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn validation_clamps_margins() {
        let dir = std::env::temp_dir();
        let path = dir.join("wanderlay-test-margins.toml");

        std::fs::write(&path, "marginTop = 99999\nmarginLeft = -10\n").unwrap();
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
        let config_path = dir.join("wanderlay-test-textfile.toml");

        std::fs::write(&text_path, "hello from file\n").unwrap();
        let content = format!("textFile = \"{}\"\n", text_path.display());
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
        let config_path = dir.join("wanderlay-test-textfile-noexist.toml");

        std::fs::write(
            &config_path,
            "textFile = \"/tmp/wanderlay-nonexistent-file-12345.txt\"\n",
        )
        .unwrap();

        let cfg = OverlayConfig::load(&config_path);

        std::fs::remove_file(&config_path).ok();

        assert_eq!(cfg.text, "");
        assert_eq!(cfg.text_file, None);
    }

    #[test]
    fn unknown_keys_produce_warnings() {
        let dir = std::env::temp_dir();
        let path = dir.join("wanderlay-test-unknown-keys.toml");

        std::fs::write(&path, "overlayLayer = \"bottom\"\nfooBar = 42\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        std::fs::remove_file(&path).ok();

        assert_eq!(cfg.warnings.len(), 1);
        assert!(cfg.warnings[0].contains("unknown field"));
    }

    #[test]
    fn valid_keys_produce_no_warnings() {
        let dir = std::env::temp_dir();
        let path = dir.join("wanderlay-test-valid-keys.toml");

        std::fs::write(&path, "fontSize = 20\nposition = \"top-left\"\n").unwrap();
        let cfg = OverlayConfig::load(&path);
        std::fs::remove_file(&path).ok();

        assert!(cfg.warnings.is_empty());
    }
}
