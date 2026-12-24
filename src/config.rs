use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use tracing::warn;

pub const DEFAULT_RES: WebcamResolution = WebcamResolution::Res1080p;
pub const DEFAULT_FOV: WebcamFov = WebcamFov::Wide;
pub const DEFAULT_STRATEGY: StrategySelection = StrategySelection::Auto;
pub const DEFAULT_PROTOCOL: &str = "TS"; // Open GoPro WebcamProtocol::TS (MPEG-TS over UDP)
pub const DEFAULT_UDP_PORT: u16 = 8554;
pub const DEFAULT_PIXEL_FORMAT: &str = "yuv420p";
pub const DEFAULT_KEEPALIVE_SECS: u64 = 5;
pub const DEFAULT_KEEPALIVE_MAX_FAILURES: u32 = 3;
pub const DEFAULT_HTTP_TIMEOUT_SECS: u64 = 3;
pub const DEFAULT_CONFIGURE_RETRIES: u32 = 5;
pub const DEFAULT_CONFIGURE_BACKOFF_MS: u64 = 500;
pub const DEFAULT_FFMPEG_SHUTDOWN_TIMEOUT_SECS: u64 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebcamResolution {
    Res480p,
    Res720p,
    Res1080p,
    Raw(u8),
}

impl WebcamResolution {
    pub fn from_num(n: u16) -> Result<Self, ConfigError> {
        match n {
            4 | 480 => Ok(Self::Res480p),
            7 | 720 => Ok(Self::Res720p),
            12 | 1080 => Ok(Self::Res1080p),
            0..=255 => Ok(Self::Raw(n as u8)),
            other => Err(ConfigError(format!(
                "Invalid gopro.resolution '{other}'. Expected 480p/720p/1080p or a 0..=255 enum code."
            ))),
        }
    }

    pub fn from_str_value(s: &str) -> Result<Self, ConfigError> {
        let lower = s.trim().to_ascii_lowercase();
        match lower.as_str() {
            "480p" | "480" | "4" => Ok(Self::Res480p),
            "720p" | "720" | "7" => Ok(Self::Res720p),
            "1080p" | "1080" | "12" => Ok(Self::Res1080p),
            _ => match lower.parse::<u16>() {
                Ok(n) => Self::from_num(n),
                Err(_) => Err(ConfigError(format!(
                    "Invalid gopro.resolution '{s}'. Expected '480p', '720p', '1080p', or a 0..=255 enum code."
                ))),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebcamFov {
    Wide,
    Narrow,
    SuperView,
    Linear,
    Raw(u8),
}

impl WebcamFov {
    pub fn from_num(n: u8) -> Self {
        match n {
            0 => Self::Wide,
            2 => Self::Narrow,
            3 => Self::SuperView,
            4 => Self::Linear,
            other => Self::Raw(other),
        }
    }

    pub fn from_str_value(s: &str) -> Result<Self, ConfigError> {
        let lower = s.trim().to_ascii_lowercase();
        match lower.as_str() {
            "wide" => Ok(Self::Wide),
            "narrow" => Ok(Self::Narrow),
            "superview" => Ok(Self::SuperView),
            "linear" => Ok(Self::Linear),
            _ => lower.parse::<u8>().map(Self::from_num).map_err(|_| {
                ConfigError(format!(
                    "Invalid gopro.fov '{s}'. Expected 'wide', 'narrow', 'superview', 'linear', or a 0..=255 enum code."
                ))
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrategySelection {
    Auto,
    Hero8,
    Hero9,
    Hero10,
    Hero11,
    Hero12,
    Hero13,
    OpenGoProV2,
}

impl StrategySelection {
    pub fn from_str_value(s: &str) -> Result<Self, ConfigError> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "hero8" => Ok(Self::Hero8),
            "hero9" => Ok(Self::Hero9),
            "hero10" => Ok(Self::Hero10),
            "hero11" => Ok(Self::Hero11),
            "hero12" => Ok(Self::Hero12),
            "hero13" => Ok(Self::Hero13),
            "open_gopro" | "open_gopro_v2" => Ok(Self::OpenGoProV2),
            _ => Err(ConfigError(format!(
                "Invalid gopro.strategy '{s}'. Expected 'auto', 'hero8', 'hero9', 'hero10', 'hero11', 'hero12', 'hero13', or 'open_gopro'."
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for ConfigError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub res: WebcamResolution,
    pub fov: WebcamFov,
    pub strategy: StrategySelection,
    pub protocol: String,
    pub udp_port: u16,
    pub video_device: Option<PathBuf>,
    pub pixel_format: String,
    pub video_scale: Option<(u32, u32)>,
    pub video_fps: Option<u32>,
    pub video_hflip: bool,
    pub video_vflip: bool,
    pub video_extra_vf: Option<String>,
    pub keepalive_interval: Duration,
    pub keepalive_max_failures: u32,
    pub http_timeout: Duration,
    pub configure_retries: u32,
    pub configure_backoff: Duration,
    pub ffmpeg_shutdown_timeout: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            res: DEFAULT_RES,
            fov: DEFAULT_FOV,
            strategy: DEFAULT_STRATEGY,
            protocol: DEFAULT_PROTOCOL.to_string(),
            udp_port: DEFAULT_UDP_PORT,
            video_device: None,
            pixel_format: DEFAULT_PIXEL_FORMAT.to_string(),
            video_scale: None,
            video_fps: None,
            video_hflip: false,
            video_vflip: false,
            video_extra_vf: None,
            keepalive_interval: Duration::from_secs(DEFAULT_KEEPALIVE_SECS),
            keepalive_max_failures: DEFAULT_KEEPALIVE_MAX_FAILURES,
            http_timeout: Duration::from_secs(DEFAULT_HTTP_TIMEOUT_SECS),
            configure_retries: DEFAULT_CONFIGURE_RETRIES,
            configure_backoff: Duration::from_millis(DEFAULT_CONFIGURE_BACKOFF_MS),
            ffmpeg_shutdown_timeout: Duration::from_secs(DEFAULT_FFMPEG_SHUTDOWN_TIMEOUT_SECS),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct TomlConfig {
    #[serde(default)]
    gopro: TomlGoProConfig,
    #[serde(default)]
    video: TomlVideoConfig,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct TomlGoProConfig {
    resolution: Option<StringOrU16>,
    fov: Option<StringOrU8>,
    strategy: Option<String>,
    protocol: Option<String>,
    udp_port: Option<u16>,
    keepalive_secs: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct TomlVideoConfig {
    device: Option<PathBuf>,
    pixel_format: Option<String>,
    scale: Option<String>,
    fps: Option<u32>,
    hflip: Option<bool>,
    vflip: Option<bool>,
    extra_vf: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum StringOrU16 {
    Str(String),
    Num(u16),
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum StringOrU8 {
    Str(String),
    Num(u8),
}

pub fn default_config_path<F>(lookup: &F) -> Option<PathBuf>
where
    F: Fn(&str) -> Option<String>,
{
    if let Some(xdg) = lookup("XDG_CONFIG_HOME")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        return Some(PathBuf::from(xdg).join("gopro-webcam/config.toml"));
    }
    lookup("HOME")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(|home| PathBuf::from(home).join(".config/gopro-webcam/config.toml"))
}

impl Config {
    pub fn load() -> Result<(Self, Option<PathBuf>), ConfigError> {
        Self::load_with_lookup(|key| std::env::var(key).ok())
    }

    pub fn load_with_lookup<F>(lookup: F) -> Result<(Self, Option<PathBuf>), ConfigError>
    where
        F: Fn(&str) -> Option<String>,
    {
        let explicit_path = lookup("GOPRO_CONFIG")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);

        let (mut cfg, loaded_path) = match explicit_path {
            Some(path) => {
                let raw = fs::read_to_string(&path).map_err(|e| {
                    ConfigError(format!(
                        "Failed to read GOPRO_CONFIG {}: {e}",
                        path.display()
                    ))
                })?;
                let parsed = Self::from_toml_str(&raw).map_err(|e| {
                    ConfigError(format!("Invalid config file {}: {e}", path.display()))
                })?;
                (parsed, Some(path))
            }
            None => match default_config_path(&lookup) {
                Some(path) if path.exists() => {
                    let raw = fs::read_to_string(&path).map_err(|e| {
                        ConfigError(format!("Failed to read config {}: {e}", path.display()))
                    })?;
                    let parsed = Self::from_toml_str(&raw).map_err(|e| {
                        ConfigError(format!("Invalid config file {}: {e}", path.display()))
                    })?;
                    (parsed, Some(path))
                }
                _ => (Self::default(), None),
            },
        };

        cfg.apply_env_overrides(&lookup);
        Ok((cfg, loaded_path))
    }

    pub fn from_toml_str(input: &str) -> Result<Self, ConfigError> {
        let parsed: TomlConfig =
            toml::from_str(input).map_err(|e| ConfigError(format!("TOML parse error: {e}")))?;

        let mut cfg = Self::default();

        if let Some(res) = parsed.gopro.resolution {
            cfg.res = match res {
                StringOrU16::Str(s) => WebcamResolution::from_str_value(&s)?,
                StringOrU16::Num(n) => WebcamResolution::from_num(n)?,
            };
        }

        if let Some(fov) = parsed.gopro.fov {
            cfg.fov = match fov {
                StringOrU8::Str(s) => WebcamFov::from_str_value(&s)?,
                StringOrU8::Num(n) => WebcamFov::from_num(n),
            };
        }

        if let Some(strategy) = parsed.gopro.strategy {
            cfg.strategy = StrategySelection::from_str_value(&strategy)?;
        }

        if let Some(protocol) = parsed.gopro.protocol {
            cfg.protocol = parse_protocol(&protocol)?;
        }

        if let Some(port) = parsed.gopro.udp_port {
            if port == 0 {
                return Err(ConfigError(
                    "gopro.udp_port must be greater than 0".to_string(),
                ));
            }
            cfg.udp_port = port;
        }

        if let Some(secs) = parsed.gopro.keepalive_secs {
            if secs == 0 {
                return Err(ConfigError(
                    "gopro.keepalive_secs must be greater than 0".to_string(),
                ));
            }
            cfg.keepalive_interval = Duration::from_secs(secs);
        }

        if let Some(device) = parsed.video.device {
            let trimmed = device.to_string_lossy().trim().to_string();
            if !trimmed.is_empty() {
                cfg.video_device = Some(PathBuf::from(trimmed));
            }
        }

        if let Some(pix_fmt) = parsed.video.pixel_format {
            let trimmed = pix_fmt.trim();
            if trimmed.is_empty() {
                return Err(ConfigError(
                    "video.pixel_format must not be empty".to_string(),
                ));
            }
            cfg.pixel_format = trimmed.to_string();
        }

        if let Some(scale) = parsed.video.scale {
            let trimmed = scale.trim();
            if !trimmed.is_empty() {
                cfg.video_scale = Some(parse_scale(trimmed)?);
            }
        }

        if let Some(fps) = parsed.video.fps {
            if fps == 0 {
                return Err(ConfigError("video.fps must be greater than 0".to_string()));
            }
            cfg.video_fps = Some(fps);
        }

        if let Some(hflip) = parsed.video.hflip {
            cfg.video_hflip = hflip;
        }

        if let Some(vflip) = parsed.video.vflip {
            cfg.video_vflip = vflip;
        }

        if let Some(extra_vf) = parsed.video.extra_vf {
            let trimmed = extra_vf.trim();
            if !trimmed.is_empty() {
                cfg.video_extra_vf = Some(trimmed.to_string());
            }
        }

        Ok(cfg)
    }

    pub fn from_env() -> Self {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    pub fn from_lookup<F>(lookup: F) -> Self
    where
        F: Fn(&str) -> Option<String>,
    {
        let mut cfg = Self::default();
        cfg.apply_env_overrides(&lookup);
        cfg
    }

    fn apply_env_overrides<F>(&mut self, lookup: &F)
    where
        F: Fn(&str) -> Option<String>,
    {
        if let Some(raw) = lookup("GOPRO_RES")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            match WebcamResolution::from_str_value(&raw) {
                Ok(v) => self.res = v,
                Err(err) => {
                    warn!(env = "GOPRO_RES", value = %raw, error = %err, "Invalid env var; keeping current value")
                }
            }
        }

        if let Some(raw) = lookup("GOPRO_FOV")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            match WebcamFov::from_str_value(&raw) {
                Ok(v) => self.fov = v,
                Err(err) => {
                    warn!(env = "GOPRO_FOV", value = %raw, error = %err, "Invalid env var; keeping current value")
                }
            }
        }

        if let Some(raw) = lookup("GOPRO_STRATEGY")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            match StrategySelection::from_str_value(&raw) {
                Ok(v) => self.strategy = v,
                Err(err) => {
                    warn!(env = "GOPRO_STRATEGY", value = %raw, error = %err, "Invalid env var; keeping current value")
                }
            }
        }

        if let Some(raw) = lookup("GOPRO_PROTOCOL")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            self.protocol = raw;
        }

        if let Some(v) = parse_env(lookup, "GOPRO_UDP_PORT") {
            self.udp_port = v;
        }

        if let Some(v) = lookup("GOPRO_VIDEO_DEVICE")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            self.video_device = Some(PathBuf::from(v));
        }

        if let Some(v) = lookup("GOPRO_PIX_FMT")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            self.pixel_format = v;
        }

        if let Some(secs) = parse_env::<u64>(lookup, "GOPRO_KEEPALIVE_SECS") {
            if secs > 0 {
                self.keepalive_interval = Duration::from_secs(secs);
            } else {
                warn!("Ignoring GOPRO_KEEPALIVE_SECS=0; keeping current value");
            }
        }
    }

    pub fn load_file(path: &Path) -> Result<Self, ConfigError> {
        let raw = fs::read_to_string(path)
            .map_err(|e| ConfigError(format!("Failed to read {}: {e}", path.display())))?;
        Self::from_toml_str(&raw)
    }
}

fn parse_protocol(s: &str) -> Result<String, ConfigError> {
    let upper = s.trim().to_ascii_uppercase();
    match upper.as_str() {
        "TS" | "RTSP" => Ok(upper),
        _ => Err(ConfigError(format!(
            "Invalid gopro.protocol '{s}'. Expected 'TS' or 'RTSP'."
        ))),
    }
}

fn parse_scale(s: &str) -> Result<(u32, u32), ConfigError> {
    let normalized = s.trim().to_ascii_lowercase();
    let Some((w_str, h_str)) = normalized.split_once('x') else {
        return Err(ConfigError(format!(
            "Invalid video.scale '{s}'. Expected format 'WxH' (e.g. '1280x720')."
        )));
    };
    let w = w_str.trim().parse::<u32>().map_err(|_| {
        ConfigError(format!(
            "Invalid width in video.scale '{s}'. Expected format 'WxH' (e.g. '1280x720')."
        ))
    })?;
    let h = h_str.trim().parse::<u32>().map_err(|_| {
        ConfigError(format!(
            "Invalid height in video.scale '{s}'. Expected format 'WxH' (e.g. '1280x720')."
        ))
    })?;
    if w == 0 || h == 0 {
        return Err(ConfigError(format!(
            "Invalid video.scale '{s}'. Width and height must be greater than 0."
        )));
    }
    Ok((w, h))
}

fn parse_env<T>(lookup: &impl Fn(&str) -> Option<String>, key: &str) -> Option<T>
where
    T: std::str::FromStr,
{
    let raw = lookup(key)?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    match trimmed.parse::<T>() {
        Ok(val) => Some(val),
        Err(_) => {
            warn!(
                env = key,
                value = trimmed,
                "Invalid numeric env var; keeping current value"
            );
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use tempfile::TempDir;

    #[test]
    fn defaults_match_mvp() {
        let cfg = Config::from_lookup(|_| None);
        assert_eq!(cfg.res, WebcamResolution::Res1080p);
        assert_eq!(cfg.fov, WebcamFov::Wide);
        assert_eq!(cfg.strategy, StrategySelection::Auto);
        assert_eq!(cfg.protocol, "TS");
        assert_eq!(cfg.udp_port, 8554);
        assert_eq!(cfg.video_device, None);
        assert_eq!(cfg.pixel_format, "yuv420p");
        assert_eq!(cfg.video_scale, None);
        assert_eq!(cfg.video_fps, None);
        assert!(!cfg.video_hflip);
        assert!(!cfg.video_vflip);
        assert_eq!(cfg.video_extra_vf, None);
        assert_eq!(cfg.keepalive_interval, Duration::from_secs(5));
        assert_eq!(cfg.keepalive_max_failures, 3);
        assert_eq!(cfg.configure_retries, 5);
        assert_eq!(cfg.configure_backoff, Duration::from_millis(500));
    }

    #[test]
    fn example_toml_parses_to_defaults() {
        let example = include_str!("../config.example.toml");
        let cfg = Config::from_toml_str(example).expect("config.example.toml must be valid");
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn toml_full_friendly_names_parse() {
        let toml = r#"
[gopro]
resolution = "720p"
fov = "linear"
strategy = "hero9"
protocol = "ts"
udp_port = 9001
keepalive_secs = 8

[video]
device = "/dev/video10"
pixel_format = "yuyv422"
scale = "1280x720"
fps = 30
hflip = true
vflip = true
extra_vf = "eq=brightness=0.05"
"#;
        let cfg = Config::from_toml_str(toml).unwrap();
        assert_eq!(cfg.res, WebcamResolution::Res720p);
        assert_eq!(cfg.fov, WebcamFov::Linear);
        assert_eq!(cfg.strategy, StrategySelection::Hero9);
        assert_eq!(cfg.protocol, "TS");
        assert_eq!(cfg.udp_port, 9001);
        assert_eq!(cfg.keepalive_interval, Duration::from_secs(8));
        assert_eq!(cfg.video_device, Some(PathBuf::from("/dev/video10")));
        assert_eq!(cfg.pixel_format, "yuyv422");
        assert_eq!(cfg.video_scale, Some((1280, 720)));
        assert_eq!(cfg.video_fps, Some(30));
        assert!(cfg.video_hflip);
        assert!(cfg.video_vflip);
        assert_eq!(cfg.video_extra_vf.as_deref(), Some("eq=brightness=0.05"));
    }

    #[test]
    fn toml_raw_numeric_codes_parse() {
        let cfg = Config::from_toml_str(
            r#"
[gopro]
resolution = 1080
fov = 0
"#,
        )
        .unwrap();
        assert_eq!(cfg.res, WebcamResolution::Res1080p);
        assert_eq!(cfg.fov, WebcamFov::Wide);

        let cfg2 = Config::from_toml_str(
            r#"
[gopro]
resolution = 12
fov = 3
"#,
        )
        .unwrap();
        assert_eq!(cfg2.res, WebcamResolution::Res1080p);
        assert_eq!(cfg2.fov, WebcamFov::SuperView);

        let cfg3 = Config::from_toml_str(
            r#"
[gopro]
resolution = 99
fov = 99
"#,
        )
        .unwrap();
        assert_eq!(cfg3.res, WebcamResolution::Raw(99));
        assert_eq!(cfg3.fov, WebcamFov::Raw(99));
    }

    #[test]
    fn toml_empty_or_partial_uses_defaults() {
        assert_eq!(Config::from_toml_str("").unwrap(), Config::default());
        let partial = Config::from_toml_str("[video]\nhflip = true\n").unwrap();
        assert!(partial.video_hflip);
        assert_eq!(partial.res, DEFAULT_RES);
        assert_eq!(partial.strategy, StrategySelection::Auto);
        assert_eq!(partial.pixel_format, DEFAULT_PIXEL_FORMAT);
    }

    #[test]
    fn toml_rejects_unknown_fields_and_invalid_values() {
        let bad_cases = [
            "[gopro]\nunknown_key = 1\n",
            "[video]\nunknown_key = true\n",
            "[top_level_typo]\nfoo = 1\n",
            "[gopro]\nresolution = \"4k\"\n",
            "[gopro]\nresolution = 999\n",
            "[gopro]\nfov = \"fisheye\"\n",
            "[gopro]\nstrategy = \"hero7\"\n",
            "[gopro]\nprotocol = \"HLS\"\n",
            "[gopro]\nudp_port = 0\n",
            "[gopro]\nkeepalive_secs = 0\n",
            "[video]\nscale = \"bad\"\n",
            "[video]\nscale = \"1280x0\"\n",
            "[video]\nfps = 0\n",
            "[video]\npixel_format = \"   \"\n",
        ];
        for case in bad_cases {
            assert!(
                Config::from_toml_str(case).is_err(),
                "expected error for TOML:\n{case}"
            );
        }
    }

    #[test]
    fn missing_default_config_succeeds_and_missing_explicit_fails() {
        let dir = TempDir::new().unwrap();
        let xdg = dir.path().to_string_lossy().to_string();

        let (cfg, loaded) = Config::load_with_lookup(|k| match k {
            "XDG_CONFIG_HOME" => Some(xdg.clone()),
            _ => None,
        })
        .unwrap();
        assert_eq!(cfg, Config::default());
        assert_eq!(loaded, None);

        let missing = dir.path().join("does-not-exist.toml");
        let missing_str = missing.to_string_lossy().to_string();
        assert!(
            Config::load_with_lookup(|k| match k {
                "GOPRO_CONFIG" => Some(missing_str.clone()),
                _ => None,
            })
            .is_err()
        );
    }

    #[test]
    fn env_vars_override_toml_values() {
        let dir = TempDir::new().unwrap();
        let cfg_file = dir.path().join("config.toml");
        fs::write(
            &cfg_file,
            r#"
[gopro]
resolution = "720p"
fov = "linear"
strategy = "hero9"
protocol = "TS"
udp_port = 9000
keepalive_secs = 9

[video]
pixel_format = "yuyv422"
hflip = true
"#,
        )
        .unwrap();

        let cfg_path_str = cfg_file.to_string_lossy().to_string();
        let mut map = HashMap::new();
        map.insert("GOPRO_CONFIG", cfg_path_str.as_str());
        map.insert("GOPRO_RES", "1080p");
        map.insert("GOPRO_FOV", "wide");
        map.insert("GOPRO_STRATEGY", "open_gopro_v2");
        map.insert("GOPRO_PROTOCOL", "RTSP");
        map.insert("GOPRO_UDP_PORT", "8555");
        map.insert("GOPRO_VIDEO_DEVICE", "/dev/video11");
        map.insert("GOPRO_PIX_FMT", "yuv420p");
        map.insert("GOPRO_KEEPALIVE_SECS", "4");

        let (cfg, loaded) =
            Config::load_with_lookup(|k| map.get(k).map(|v| (*v).to_string())).unwrap();
        assert_eq!(loaded, Some(cfg_file));
        assert_eq!(cfg.res, WebcamResolution::Res1080p);
        assert_eq!(cfg.fov, WebcamFov::Wide);
        assert_eq!(cfg.strategy, StrategySelection::OpenGoProV2);
        assert_eq!(cfg.protocol, "RTSP");
        assert_eq!(cfg.udp_port, 8555);
        assert_eq!(cfg.video_device, Some(PathBuf::from("/dev/video11")));
        assert_eq!(cfg.pixel_format, "yuv420p");
        assert_eq!(cfg.keepalive_interval, Duration::from_secs(4));
        assert!(cfg.video_hflip);
    }

    #[test]
    fn env_overrides_work() {
        let mut map = HashMap::new();
        map.insert("GOPRO_RES", "7");
        map.insert("GOPRO_FOV", "4");
        map.insert("GOPRO_STRATEGY", "hero10");
        map.insert("GOPRO_PROTOCOL", "RTSP");
        map.insert("GOPRO_UDP_PORT", "9000");
        map.insert("GOPRO_VIDEO_DEVICE", "/dev/video10");
        map.insert("GOPRO_PIX_FMT", "yuyv422");
        map.insert("GOPRO_KEEPALIVE_SECS", "10");

        let cfg = Config::from_lookup(|k| map.get(k).map(|v| (*v).to_string()));
        assert_eq!(cfg.res, WebcamResolution::Res720p);
        assert_eq!(cfg.fov, WebcamFov::Linear);
        assert_eq!(cfg.strategy, StrategySelection::Hero10);
        assert_eq!(cfg.protocol, "RTSP");
        assert_eq!(cfg.udp_port, 9000);
        assert_eq!(cfg.video_device, Some(PathBuf::from("/dev/video10")));
        assert_eq!(cfg.pixel_format, "yuyv422");
        assert_eq!(cfg.keepalive_interval, Duration::from_secs(10));
    }

    #[test]
    fn invalid_values_fall_back_to_defaults() {
        let mut map = HashMap::new();
        map.insert("GOPRO_RES", "not-a-number");
        map.insert("GOPRO_STRATEGY", "invalid");
        map.insert("GOPRO_UDP_PORT", "99999");
        map.insert("GOPRO_KEEPALIVE_SECS", "0");
        map.insert("GOPRO_VIDEO_DEVICE", "   ");

        let cfg = Config::from_lookup(|k| map.get(k).map(|v| (*v).to_string()));
        assert_eq!(cfg.res, DEFAULT_RES);
        assert_eq!(cfg.strategy, DEFAULT_STRATEGY);
        assert_eq!(cfg.udp_port, DEFAULT_UDP_PORT);
        assert_eq!(
            cfg.keepalive_interval,
            Duration::from_secs(DEFAULT_KEEPALIVE_SECS)
        );
        assert_eq!(cfg.video_device, None);
    }
}
