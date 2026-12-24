use std::fmt;
use std::net::Ipv4Addr;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use tracing::{debug, warn};

use crate::gopro_strategy::{CameraInfo, HttpCommand, PORT_LEGACY_HTTP, PORT_OPEN_GOPRO};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebcamStatus {
    Off,
    Idle,
    HighPowerPreview,
    LowPowerPreview,
    Unknown(i32),
}

impl WebcamStatus {
    pub fn from_code(code: i32) -> Self {
        match code {
            0 => Self::Off,
            1 => Self::Idle,
            2 => Self::HighPowerPreview,
            3 => Self::LowPowerPreview,
            other => Self::Unknown(other),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct WebcamResponse {
    pub status: Option<i32>,
    pub error: Option<i32>,
}

#[derive(Debug)]
pub struct ApiError(pub String);

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for ApiError {}

/// Parses camera hardware info from either `/gopro/camera/info` (root-level or
/// nested under `"info"`) or legacy `/gp/gpControl/info`.
pub fn parse_camera_info(body: &str) -> Result<CameraInfo, ApiError> {
    let value: Value = serde_json::from_str(body)
        .map_err(|e| ApiError(format!("Invalid camera info JSON: {e}")))?;

    let root = value.get("info").unwrap_or(&value);

    let model_number = root.get("model_number").and_then(|v| match v {
        Value::Number(n) => n.as_u64().and_then(|u| u32::try_from(u).ok()),
        Value::String(s) => s.trim().parse::<u32>().ok(),
        _ => None,
    });

    let model_name = root
        .get("model_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let firmware_version = root
        .get("firmware_version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    Ok(CameraInfo {
        model_number,
        model_name,
        firmware_version,
    })
}

#[derive(Clone)]
pub struct GoProHttpClient {
    client: reqwest::Client,
}

impl GoProHttpClient {
    pub fn new(timeout: Duration) -> Result<Self, ApiError> {
        let client = reqwest::Client::builder()
            .timeout(timeout)
            .no_proxy()
            .build()
            .map_err(|e| ApiError(format!("Failed to build HTTP client: {e}")))?;
        Ok(Self { client })
    }

    fn url(camera_ip: Ipv4Addr, port: u16, path_and_query: &str) -> String {
        format!("http://{camera_ip}:{port}{path_and_query}")
    }

    async fn get_text(&self, url: &str) -> Result<String, ApiError> {
        let resp = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|e| ApiError(format!("GET {url} failed: {e}")))?;

        let status = resp.status();
        let body = resp
            .text()
            .await
            .map_err(|e| ApiError(format!("Reading {url} body failed: {e}")))?;

        if !status.is_success() {
            return Err(ApiError(format!(
                "GET {url} returned HTTP {status}: {body}"
            )));
        }

        if !body.trim().is_empty()
            && let Ok(parsed) = serde_json::from_str::<WebcamResponse>(&body)
            && let Some(err_code) = parsed.error
            && err_code != 0
        {
            return Err(ApiError(format!(
                "GET {url} returned camera error {err_code}: {body}"
            )));
        }

        Ok(body)
    }

    pub async fn webcam_status_with_endpoints(
        &self,
        camera_ip: Ipv4Addr,
        endpoints: &[(u16, String)],
    ) -> Result<WebcamStatus, ApiError> {
        let mut last_err = ApiError("No status endpoints configured".to_string());

        for (port, path) in endpoints {
            let url = Self::url(camera_ip, *port, path);
            match self.get_text(&url).await {
                Ok(body) => {
                    let parsed: WebcamResponse = serde_json::from_str(&body)
                        .map_err(|e| ApiError(format!("Invalid JSON from {url}: {e} ({body})")))?;
                    return Ok(parsed
                        .status
                        .map(WebcamStatus::from_code)
                        .unwrap_or(WebcamStatus::Unknown(-1)));
                }
                Err(err) => {
                    debug!(%url, error = %err, "Webcam status probe failed");
                    last_err = err;
                }
            }
        }

        Err(last_err)
    }

    pub async fn camera_info(&self, camera_ip: Ipv4Addr) -> Option<CameraInfo> {
        let endpoints = [
            (PORT_OPEN_GOPRO, "/gopro/camera/info"),
            (PORT_OPEN_GOPRO, "/gp/gpControl/info"),
            (PORT_LEGACY_HTTP, "/gp/gpControl/info"),
        ];

        for (port, path) in endpoints {
            let url = Self::url(camera_ip, port, path);
            match self.get_text(&url).await {
                Ok(body) => match parse_camera_info(&body) {
                    Ok(info) => {
                        debug!(%url, ?info, "Detected GoPro camera info");
                        return Some(info);
                    }
                    Err(err) => debug!(%url, error = %err, "Failed to parse camera info"),
                },
                Err(err) => debug!(%url, error = %err, "Camera info endpoint failed"),
            }
        }

        None
    }

    pub async fn execute_command(
        &self,
        camera_ip: Ipv4Addr,
        cmd: &HttpCommand,
    ) -> Result<(String, String), ApiError> {
        let primary_url = Self::url(camera_ip, cmd.port, &cmd.path_and_query);
        match self.get_text(&primary_url).await {
            Ok(body) => Ok((primary_url, body)),
            Err(primary_err) => {
                if let Some((fb_port, ref fb_path)) = cmd.fallback {
                    let fb_url = Self::url(camera_ip, fb_port, fb_path);
                    debug!(
                        description = cmd.description,
                        primary = %primary_url,
                        fallback = %fb_url,
                        error = %primary_err,
                        "Primary command failed; trying fallback"
                    );
                    let body = self.get_text(&fb_url).await?;
                    Ok((fb_url, body))
                } else {
                    Err(primary_err)
                }
            }
        }
    }

    pub async fn best_effort_command(
        &self,
        camera_ip: Ipv4Addr,
        cmd: &HttpCommand,
        timeout: Duration,
    ) {
        match tokio::time::timeout(timeout, self.execute_command(camera_ip, cmd)).await {
            Ok(Ok((url, body))) => {
                debug!(%camera_ip, description = cmd.description, %url, body = body.trim(), "Command succeeded");
            }
            Ok(Err(err)) => {
                warn!(%camera_ip, description = cmd.description, error = %err, "Best-effort command failed");
            }
            Err(_) => {
                warn!(%camera_ip, description = cmd.description, "Best-effort command timed out");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_camera_info_root_string_model_number() {
        let json = r#"{
            "model_number": "62",
            "model_name": "HERO12 Black",
            "firmware_version": "H23.01.01.99.54"
        }"#;
        let info = parse_camera_info(json).unwrap();
        assert_eq!(info.model_number, Some(62));
        assert_eq!(info.model_name.as_deref(), Some("HERO12 Black"));
        assert_eq!(info.firmware_version.as_deref(), Some("H23.01.01.99.54"));
    }

    #[test]
    fn parses_camera_info_nested_and_numeric() {
        let json = r#"{
            "info": {
                "model_number": 55,
                "model_name": "HERO9 Black",
                "firmware_version": "HD9.01.01.72.00"
            }
        }"#;
        let info = parse_camera_info(json).unwrap();
        assert_eq!(info.model_number, Some(55));
        assert_eq!(info.model_name.as_deref(), Some("HERO9 Black"));
        assert_eq!(info.firmware_version.as_deref(), Some("HD9.01.01.72.00"));
    }
}
