use configparser::ini::Ini;
use notify::{RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use crate::Command;

#[derive(Debug, Clone)]
pub enum Position {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Custom,
}

#[derive(Debug, Clone)]
pub struct OverlayConfig {
    pub text: String,
    pub font_family: String,
    pub font_size: i32,
    pub text_color: String,
    pub bold: bool,
    pub panel_opacity: f64,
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
            font_family: String::from("monospace"),
            font_size: 28,
            text_color: String::from("#FFFFFF"),
            bold: true,
            panel_opacity: 0.35,
            position: Position::TopRight,
            margin_top: 16,
            margin_right: 16,
            margin_bottom: 16,
            margin_left: 16,
            x: 0,
            y: 0,
        }
    }
}

impl OverlayConfig {
    pub fn load(path: &Path) -> Self {
        let mut defaults = Self::default();

        if !path.exists() {
            return defaults;
        }

        let mut ini = Ini::new();
        if ini.load(path).is_err() {
            eprintln!("wanderlay: failed to parse config: {}", path.display());
            return defaults;
        }

        // Text: textFile takes priority over text
        if let Some(text_file) = ini.get("General", "textFile") {
            let expanded = expand_home(&text_file);
            if let Ok(content) = std::fs::read_to_string(&expanded) {
                defaults.text = content.trim_end_matches('\n').to_string();
            }
        } else if let Some(text) = ini.get("General", "text") {
            defaults.text = text.replace("\\n", "\n");
        }

        if let Some(v) = ini.get("General", "fontFamily") {
            defaults.font_family = v;
        }
        if let Some(v) = ini.getint("General", "fontSize").ok().flatten() {
            defaults.font_size = v as i32;
        }
        if let Some(v) = ini.get("General", "textColor") {
            defaults.text_color = v;
        }
        if let Some(v) = ini.getbool("General", "bold").ok().flatten() {
            defaults.bold = v;
        }
        if let Some(v) = ini.getfloat("General", "panelOpacity").ok().flatten() {
            defaults.panel_opacity = v;
        }
        if let Some(v) = ini.get("General", "position") {
            defaults.position = match v.trim().to_lowercase().as_str() {
                "top-left" => Position::TopLeft,
                "top-right" => Position::TopRight,
                "bottom-left" => Position::BottomLeft,
                "bottom-right" => Position::BottomRight,
                "custom" => Position::Custom,
                _ => Position::TopRight,
            };
        }
        if let Some(v) = ini.getint("General", "marginTop").ok().flatten() {
            defaults.margin_top = v as i32;
        }
        if let Some(v) = ini.getint("General", "marginRight").ok().flatten() {
            defaults.margin_right = v as i32;
        }
        if let Some(v) = ini.getint("General", "marginBottom").ok().flatten() {
            defaults.margin_bottom = v as i32;
        }
        if let Some(v) = ini.getint("General", "marginLeft").ok().flatten() {
            defaults.margin_left = v as i32;
        }
        if let Some(v) = ini.getint("General", "x").ok().flatten() {
            defaults.x = v as i32;
        }
        if let Some(v) = ini.getint("General", "y").ok().flatten() {
            defaults.y = v as i32;
        }

        defaults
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

pub fn watch(path: PathBuf, sender: Sender<Command>) {
    let dir = path.parent().map(|p| p.to_path_buf());

    std::thread::spawn(move || {
        let tx = sender;
        let mut watcher =
            notify::recommended_watcher(move |res: Result<notify::Event, notify::Error>| {
                if let Ok(event) = res {
                    if event.kind.is_modify() || event.kind.is_create() {
                        let _ = tx.send(Command::Reload);
                    }
                }
            })
            .expect("failed to create file watcher");

        if path.exists() {
            let _ = watcher.watch(&path, RecursiveMode::NonRecursive);
        }
        if let Some(ref dir) = dir {
            let _ = watcher.watch(dir, RecursiveMode::NonRecursive);
        }

        // Keep watcher alive
        loop {
            std::thread::park();
        }
    });
}

fn dirs_config_path() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        return PathBuf::from(xdg);
    }
    let mut home = PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| String::from("/")));
    home.push(".config");
    home
}

fn expand_home(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        let home = std::env::var("HOME").unwrap_or_else(|_| String::from("/"));
        PathBuf::from(home).join(rest)
    } else {
        PathBuf::from(path)
    }
}
