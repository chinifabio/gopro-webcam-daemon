use std::fmt;
use std::net::Ipv4Addr;
use std::time::Duration;

use serde::Deserialize;
use tracing::{debug, warn};

const GOPRO_HTTP_PORT: u16 = 8080;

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

    fn base_url(camera_ip: Ipv4Addr) -> String {
        format!("http://{camera_ip}:{GOPRO_HTTP_PORT}")
    }

    pub async fn webcam_status(&self, camera_ip: Ipv4Addr) -> Result<WebcamStatus, ApiError> {
        let url = format!("{}/gopro/webcam/status", Self::base_url(camera_ip));
        let resp = self
            .client
            .get(&url)
            .send()
            .await
            .map_err(|e| ApiError(format!("GET {url} failed: {e}")))?;

        let status = resp.status();
        let body = resp
            .text()
            .await
            .map_err(|e| ApiError(format!("Reading {url} body failed: {e}")))?;

        if !status.is_success() {
            return Err(ApiError(format!("GET {url} returned HTTP {status}: {body}")));
        }

        let parsed: WebcamResponse = serde_json::from_str(&body)
            .map_err(|e| ApiError(format!("Invalid JSON from {url}: {e} ({body})")))?;
        if let Some(err_code) = parsed.error
            && err_code != 0
        {
            return Err(ApiError(format!("GET {url} returned camera error {err_code}")));
        }
        Ok(parsed
            .status
            .map(WebcamStatus::from_code)
            .unwrap_or(WebcamStatus::Unknown(-1)))
    }

    async fn get_ok(&self, url: &str) -> Result<(), ApiError> {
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
            return Err(ApiError(format!("GET {url} returned HTTP {status}: {body}")));
        }

        if !body.trim().is_empty()
            && let Ok(parsed) = serde_json::from_str::<WebcamResponse>(&body)
            && let Some(err_code) = parsed.error
            && err_code != 0
        {
            return Err(ApiError(format!("GET {url} returned camera error {err_code}")));
        }

        Ok(())
    }

    pub async fn webcam_stop(&self, camera_ip: Ipv4Addr) -> Result<(), ApiError> {
        let url = format!("{}/gopro/webcam/stop", Self::base_url(camera_ip));
        self.get_ok(&url).await
    }

    pub async fn webcam_exit(&self, camera_ip: Ipv4Addr) -> Result<(), ApiError> {
        let url = format!("{}/gopro/webcam/exit", Self::base_url(camera_ip));
        self.get_ok(&url).await
    }

    pub async fn webcam_start(
        &self,
        camera_ip: Ipv4Addr,
        res: u8,
        fov: u8,
        protocol: &str,
        port: u16,
    ) -> Result<(), ApiError> {
        let url = format!(
            "{}/gopro/webcam/start?res={res}&fov={fov}&protocol={protocol}&port={port}",
            Self::base_url(camera_ip)
        );
        self.get_ok(&url).await
    }

    pub async fn keep_alive(&self, camera_ip: Ipv4Addr) -> Result<(), ApiError> {
        let url = format!("{}/gopro/camera/keep_alive", Self::base_url(camera_ip));
        self.get_ok(&url).await
    }

    pub async fn best_effort_stop(&self, camera_ip: Ipv4Addr, timeout: Duration) {
        match tokio::time::timeout(timeout, self.webcam_stop(camera_ip)).await {
            Ok(Ok(())) => debug!(%camera_ip, "Sent /gopro/webcam/stop"),
            Ok(Err(err)) => warn!(%camera_ip, error = %err, "Best-effort /gopro/webcam/stop failed"),
            Err(_) => warn!(%camera_ip, "Best-effort /gopro/webcam/stop timed out"),
        }
    }
}
