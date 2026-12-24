use std::io;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};

use crate::config::Config;

pub struct FfmpegProcess {
    pub child: Child,
    stderr_task: JoinHandle<()>,
}

fn build_video_filters(config: &Config) -> Vec<String> {
    let mut filters = Vec::new();
    if let Some((w, h)) = config.video_scale {
        filters.push(format!("scale={w}:{h}"));
    }
    if config.video_hflip {
        filters.push("hflip".to_string());
    }
    if config.video_vflip {
        filters.push("vflip".to_string());
    }
    if let Some(fps) = config.video_fps {
        filters.push(format!("fps={fps}"));
    }
    if let Some(ref extra) = config.video_extra_vf {
        filters.push(extra.clone());
    }
    filters
}

pub fn build_ffmpeg_args(config: &Config, video_device: &Path) -> Vec<String> {
    let mut args = vec![
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "warning".to_string(),
        "-fflags".to_string(),
        "+nobuffer+discardcorrupt".to_string(),
        "-flags".to_string(),
        "low_delay".to_string(),
        "-max_delay".to_string(),
        "0".to_string(),
        // Upper bounds only: probing stops as soon as the first keyframe's SPS/PPS arrives.
        "-probesize".to_string(),
        "2000000".to_string(),
        "-analyzeduration".to_string(),
        "2000000".to_string(),
        // Single-threaded decoding avoids frame-threading queues that add hundreds of ms of lag.
        "-threads".to_string(),
        "1".to_string(),
    ];

    if config.protocol.eq_ignore_ascii_case("TS") {
        args.push("-f".to_string());
        args.push("mpegts".to_string());
    }

    args.push("-i".to_string());
    args.push(format!(
        "udp://0.0.0.0:{}?fifo_size=0&buffer_size=262144",
        config.udp_port
    ));
    args.push("-an".to_string());

    let filters = build_video_filters(config);
    if !filters.is_empty() {
        args.push("-vf".to_string());
        args.push(filters.join(","));
    }

    args.push("-fps_mode".to_string());
    args.push("passthrough".to_string());
    args.push("-pix_fmt".to_string());
    args.push(config.pixel_format.clone());
    args.push("-f".to_string());
    args.push("v4l2".to_string());
    args.push(video_device.to_string_lossy().to_string());
    args
}

pub fn spawn_ffmpeg(config: &Config, video_device: &Path) -> io::Result<FfmpegProcess> {
    let args = build_ffmpeg_args(config, video_device);
    info!(
        device = %video_device.display(),
        udp_port = config.udp_port,
        pixel_format = %config.pixel_format,
        "Spawning ffmpeg"
    );
    debug!(?args, "ffmpeg arguments");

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
                    warn!(
                        timeout_ms = timeout.as_millis() as u64,
                        "ffmpeg did not exit on SIGTERM; sending SIGKILL"
                    );
                    let _ = self.child.kill().await;
                    let _ = self.child.wait().await;
                }
            }
        }

        let _ = tokio::time::timeout(Duration::from_millis(500), self.stderr_task).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omits_vf_when_no_filters_configured() {
        let cfg = Config::default();
        let args = build_ffmpeg_args(&cfg, Path::new("/dev/video0"));
        assert!(!args.iter().any(|a| a == "-vf"));
        assert_eq!(args.last().map(String::as_str), Some("/dev/video0"));
    }

    #[test]
    fn includes_low_latency_flags_for_ts_stream() {
        let cfg = Config::default();
        let args = build_ffmpeg_args(&cfg, Path::new("/dev/video0"));
        let i_pos = args.iter().position(|a| a == "-i").expect("missing -i");

        let assert_pair_before_input = |flag: &str, value: &str| {
            let pos = args
                .iter()
                .position(|a| a == flag)
                .unwrap_or_else(|| panic!("missing {flag}"));
            assert!(pos < i_pos, "{flag} must appear before -i");
            assert_eq!(args[pos + 1], value);
        };

        assert!(!args.iter().any(|a| a == "-avioflags"));
        assert_pair_before_input("-fflags", "+nobuffer+discardcorrupt");
        assert_pair_before_input("-flags", "low_delay");
        assert_pair_before_input("-max_delay", "0");
        assert_pair_before_input("-probesize", "2000000");
        assert_pair_before_input("-analyzeduration", "2000000");
        assert_pair_before_input("-threads", "1");
        assert_pair_before_input("-f", "mpegts");
        assert_eq!(
            args[i_pos + 1],
            "udp://0.0.0.0:8554?fifo_size=0&buffer_size=262144"
        );

        let fps_pos = args
            .iter()
            .position(|a| a == "-fps_mode")
            .expect("missing -fps_mode");
        assert_eq!(args[fps_pos + 1], "passthrough");
    }

    #[test]
    fn builds_full_video_filter_chain_in_order() {
        let cfg = Config {
            video_scale: Some((1280, 720)),
            video_hflip: true,
            video_vflip: true,
            video_fps: Some(30),
            video_extra_vf: Some("eq=brightness=0.05".to_string()),
            ..Config::default()
        };
        let args = build_ffmpeg_args(&cfg, Path::new("/dev/video2"));
        let vf_pos = args.iter().position(|a| a == "-vf").expect("missing -vf");
        assert_eq!(
            args[vf_pos + 1],
            "scale=1280:720,hflip,vflip,fps=30,eq=brightness=0.05"
        );
        let an_pos = args.iter().position(|a| a == "-an").expect("missing -an");
        let pix_pos = args
            .iter()
            .position(|a| a == "-pix_fmt")
            .expect("missing -pix_fmt");
        assert!(an_pos < vf_pos && vf_pos < pix_pos);
    }
}
