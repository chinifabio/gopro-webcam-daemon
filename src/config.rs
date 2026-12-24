use std::path::PathBuf;
use std::time::Duration;

use tracing::warn;

pub const DEFAULT_RES: u8 = 12; // Open GoPro WebcamResolution::RES_1080
pub const DEFAULT_FOV: u8 = 0; // Open GoPro WebcamFOV::WIDE
pub const DEFAULT_PROTOCOL: &str = "TS"; // Open GoPro WebcamProtocol::TS (MPEG-TS over UDP)
pub const DEFAULT_UDP_PORT: u16 = 8554;
pub const DEFAULT_PIXEL_FORMAT: &str = "yuv420p";
pub const DEFAULT_KEEPALIVE_SECS: u64 = 5;
pub const DEFAULT_KEEPALIVE_MAX_FAILURES: u32 = 3;
pub const DEFAULT_HTTP_TIMEOUT_SECS: u64 = 3;
pub const DEFAULT_CONFIGURE_RETRIES: u32 = 5;
pub const DEFAULT_CONFIGURE_BACKOFF_MS: u64 = 500;
pub const DEFAULT_FFMPEG_SHUTDOWN_TIMEOUT_SECS: u64 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub res: u8,
    pub fov: u8,
    pub protocol: String,
    pub udp_port: u16,
    pub video_device: Option<PathBuf>,
    pub pixel_format: String,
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
            protocol: DEFAULT_PROTOCOL.to_string(),
            udp_port: DEFAULT_UDP_PORT,
            video_device: None,
            pixel_format: DEFAULT_PIXEL_FORMAT.to_string(),
            keepalive_interval: Duration::from_secs(DEFAULT_KEEPALIVE_SECS),
            keepalive_max_failures: DEFAULT_KEEPALIVE_MAX_FAILURES,
            http_timeout: Duration::from_secs(DEFAULT_HTTP_TIMEOUT_SECS),
            configure_retries: DEFAULT_CONFIGURE_RETRIES,
            configure_backoff: Duration::from_millis(DEFAULT_CONFIGURE_BACKOFF_MS),
            ffmpeg_shutdown_timeout: Duration::from_secs(DEFAULT_FFMPEG_SHUTDOWN_TIMEOUT_SECS),
        }
    }
}

impl Config {
    pub fn from_env() -> Self {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    pub fn from_lookup<F>(lookup: F) -> Self
    where
        F: Fn(&str) -> Option<String>,
    {
        let mut cfg = Self::default();

        if let Some(v) = parse_env(&lookup, "GOPRO_RES") {
            cfg.res = v;
        }
        if let Some(v) = parse_env(&lookup, "GOPRO_FOV") {
            cfg.fov = v;
        }
        if let Some(v) = lookup("GOPRO_PROTOCOL")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            cfg.protocol = v;
        }
        if let Some(v) = parse_env(&lookup, "GOPRO_UDP_PORT") {
            cfg.udp_port = v;
        }
        if let Some(v) = lookup("GOPRO_VIDEO_DEVICE")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            cfg.video_device = Some(PathBuf::from(v));
        }
        if let Some(v) = lookup("GOPRO_PIX_FMT")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            cfg.pixel_format = v;
        }
        if let Some(secs) = parse_env::<u64>(&lookup, "GOPRO_KEEPALIVE_SECS") {
            if secs > 0 {
                cfg.keepalive_interval = Duration::from_secs(secs);
            } else {
                warn!("Ignoring GOPRO_KEEPALIVE_SECS=0; keeping default");
            }
        }

        cfg
    }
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
            warn!(env = key, value = trimmed, "Invalid numeric env var; using default");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn defaults_match_mvp() {
        let cfg = Config::from_lookup(|_| None);
        assert_eq!(cfg.res, 12);
        assert_eq!(cfg.fov, 0);
        assert_eq!(cfg.protocol, "TS");
        assert_eq!(cfg.udp_port, 8554);
        assert_eq!(cfg.video_device, None);
        assert_eq!(cfg.pixel_format, "yuv420p");
        assert_eq!(cfg.keepalive_interval, Duration::from_secs(5));
        assert_eq!(cfg.keepalive_max_failures, 3);
        assert_eq!(cfg.configure_retries, 5);
        assert_eq!(cfg.configure_backoff, Duration::from_millis(500));
    }

    #[test]
    fn env_overrides_work() {
        let mut map = HashMap::new();
        map.insert("GOPRO_RES", "7");
        map.insert("GOPRO_FOV", "4");
        map.insert("GOPRO_PROTOCOL", "RTSP");
        map.insert("GOPRO_UDP_PORT", "9000");
        map.insert("GOPRO_VIDEO_DEVICE", "/dev/video10");
        map.insert("GOPRO_PIX_FMT", "yuyv422");
        map.insert("GOPRO_KEEPALIVE_SECS", "10");

        let cfg = Config::from_lookup(|k| map.get(k).map(|v| (*v).to_string()));
        assert_eq!(cfg.res, 7);
        assert_eq!(cfg.fov, 4);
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
        map.insert("GOPRO_UDP_PORT", "99999");
        map.insert("GOPRO_KEEPALIVE_SECS", "0");
        map.insert("GOPRO_VIDEO_DEVICE", "   ");

        let cfg = Config::from_lookup(|k| map.get(k).map(|v| (*v).to_string()));
        assert_eq!(cfg.res, DEFAULT_RES);
        assert_eq!(cfg.udp_port, DEFAULT_UDP_PORT);
        assert_eq!(cfg.keepalive_interval, Duration::from_secs(DEFAULT_KEEPALIVE_SECS));
        assert_eq!(cfg.video_device, None);
    }
}
