use crate::net::storage;
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell, ffi::OsStr, io, os::windows::ffi::OsStrExt, ptr::null_mut, time::Duration,
};
use windows_sys::{Win32::System::Registry::*, w};

pub const MIN_WIDGET_PERCENT: u16 = 50;
pub const MAX_WIDGET_PERCENT: u16 = 150;
pub const MIN_GRAPH_SECONDS: u32 = 5;
pub const MAX_GRAPH_SECONDS: u32 = 120;

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
pub enum Unit {
    #[default]
    Auto,
    Kilobytes,
    Megabytes,
    Megabits,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub silent: bool,
    pub show_widget: bool,
    pub recover: bool,
    pub adapter: Option<String>,
    pub down: bool,
    pub up: bool,
    pub ping: bool,
    pub host: String,
    pub theme: Theme,
    pub opacity: u8,
    pub graph: bool,
    pub widget_graph_seconds: u32,
    pub full_graph_seconds: u32,
    pub down_color: u32,
    pub up_color: u32,
    pub text_size: u16,
    pub width: u16,
    pub widget_percent: u16,
    pub sample_ms: u32,
    pub unit: Unit,
    pub ping_seconds: u32,
    pub paused: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            silent: true,
            show_widget: true,
            recover: true,
            adapter: None,
            down: true,
            up: true,
            ping: true,
            host: "1.1.1.1".into(),
            theme: Theme::Dark,
            opacity: 90,
            graph: true,
            widget_graph_seconds: 15,
            full_graph_seconds: 60,
            down_color: 0x49e390,
            up_color: 0x58a9ff,
            text_size: 11,
            width: 150,
            widget_percent: 75,
            sample_ms: 1000,
            unit: Unit::Auto,
            ping_seconds: 5,
            paused: false,
        }
    }
}

thread_local! {
    pub static CONFIG: RefCell<Config> = RefCell::new(Config::load());
}

impl Config {
    fn load() -> Self {
        let mut config: Self = storage::read("settings.json").unwrap_or_default();
        config.opacity = config.opacity.clamp(30, 100);
        config.text_size = config.text_size.clamp(9, 13);
        config.width = config.width.clamp(140, 360);
        config.widget_percent = config
            .widget_percent
            .clamp(MIN_WIDGET_PERCENT, MAX_WIDGET_PERCENT);
        config.widget_graph_seconds = config
            .widget_graph_seconds
            .clamp(MIN_GRAPH_SECONDS, MAX_GRAPH_SECONDS);
        config.full_graph_seconds = config
            .full_graph_seconds
            .clamp(MIN_GRAPH_SECONDS, MAX_GRAPH_SECONDS);
        config.ping_seconds = config.ping_seconds.clamp(2, 120);
        if ![500, 1000, 2000, 5000].contains(&config.sample_ms) {
            config.sample_ms = 1000;
        }
        if config.host.trim().is_empty() {
            config.host = Self::default().host;
        }
        config
    }

    pub fn save(&self) -> io::Result<()> {
        storage::write("settings.json", self)
    }

    pub fn widget_window(&self) -> Duration {
        Duration::from_secs(u64::from(self.widget_graph_seconds))
    }

    pub fn full_window(&self) -> Duration {
        Duration::from_secs(u64::from(self.full_graph_seconds))
    }

    pub fn present_speed(&self, speed: f64) -> String {
        match self.unit {
            Unit::Auto => crate::net::network::speed(speed),
            Unit::Kilobytes => format!("{:.1} KB/s", speed / 1_000.0),
            Unit::Megabytes => format!("{:.2} MB/s", speed / 1_000_000.0),
            Unit::Megabits => format!("{:.2} Mbps", speed * 8.0 / 1_000_000.0),
        }
    }

    pub fn light(&self) -> bool {
        match self.theme {
            Theme::Dark => false,
            Theme::Light => true,
            Theme::System => {
                let mut value = 0u32;
                let mut size = std::mem::size_of::<u32>() as u32;
                let status = unsafe {
                    RegGetValueW(
                        HKEY_CURRENT_USER,
                        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                        w!("SystemUsesLightTheme"),
                        RRF_RT_REG_DWORD,
                        null_mut(),
                        (&mut value as *mut u32).cast(),
                        &mut size,
                    )
                };
                status == 0 && value != 0
            }
        }
    }
}

pub fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

pub fn color(value: u32) -> u32 {
    ((value & 0xff) << 16) | (value & 0x00ff00) | ((value >> 16) & 0xff)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_preferences_keep_the_current_widget_and_graph_defaults() {
        let previous: Config = serde_json::from_str(r#"{"width":210,"graph":false}"#).unwrap();
        assert_eq!(previous.width, 210);
        assert!(!previous.graph);
        assert_eq!(previous.widget_percent, 75);
        assert_eq!(previous.widget_window(), Duration::from_secs(15));
        assert_eq!(previous.full_window(), Duration::from_secs(60));
    }
}
