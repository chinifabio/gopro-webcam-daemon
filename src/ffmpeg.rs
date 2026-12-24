use std::io;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};

pub struct FfmpegProcess {
    pub child: Child,
    stderr_task: JoinHandle<()>,
}

pub fn build_ffmpeg_args(udp_port: u16, pixel_format: &str, video_device: &Path) -> Vec<String> {
    vec![
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "warning".to_string(),
        "-fflags".to_string(),
        "nobuffer".to_string(),
        "-flags".to_string(),
        "low_delay".to_string(),
        "-probesize".to_string(),
        "32768".to_string(),
        "-analyzeduration".to_string(),
        "500000".to_string(),
        "-i".to_string(),
        format!("udp://0.0.0.0:{udp_port}?overrun_nonfatal=1&fifo_size=50000000"),
        "-an".to_string(),
        "-pix_fmt".to_string(),
        pixel_format.to_string(),
        "-f".to_string(),
        "v4l2".to_string(),
        video_device.to_string_lossy().to_string(),
    ]
}

pub fn spawn_ffmpeg(
    udp_port: u16,
    pixel_format: &str,
    video_device: &Path,
) -> io::Result<FfmpegProcess> {
    let args = build_ffmpeg_args(udp_port, pixel_format, video_device);
    info!(device = %video_device.display(), udp_port, %pixel_format, "Spawning ffmpeg");

    let mut child = Command::new("ffmpeg")
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;

    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| io::Error::other("ffmpeg stderr pipe missing"))?;

    let stderr_task = tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                warn!(target: "ffmpeg", "{trimmed}");
            }
        }
    });

    Ok(FfmpegProcess { child, stderr_task })
}

impl FfmpegProcess {
    /// Sends `SIGTERM`, waits up to `timeout`, and falls back to `SIGKILL`.
    pub async fn terminate(mut self, timeout: Duration) {
        if matches!(self.child.try_wait(), Ok(None)) {
            if let Some(pid) = self.child.id()
                && pid > 0
            {
                debug!(pid, "Sending SIGTERM to ffmpeg");
                // SAFETY: pid is a positive PID owned by our active child process.
                let rc = unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
                if rc != 0 {
                    warn!(pid, err = %io::Error::last_os_error(), "SIGTERM to ffmpeg failed");
                }
            }

            match tokio::time::timeout(timeout, self.child.wait()).await {
                Ok(Ok(status)) => info!(%status, "ffmpeg exited gracefully"),
                Ok(Err(err)) => warn!(error = %err, "Error waiting for ffmpeg after SIGTERM"),
                Err(_) => {
                    warn!(timeout_ms = timeout.as_millis() as u64, "ffmpeg did not exit on SIGTERM; sending SIGKILL");
                    let _ = self.child.kill().await;
                    let _ = self.child.wait().await;
                }
            }
        }

        let _ = tokio::time::timeout(Duration::from_millis(500), self.stderr_task).await;
    }
}
