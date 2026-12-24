use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};

use crate::config::Config;
use crate::ffmpeg::{self, FfmpegProcess};
use crate::gopro_api::{GoProHttpClient, WebcamStatus};
use crate::net_detect::{self, NetEvent};
use crate::state::{CameraSession, DaemonState, StateEvent, transition};
use crate::video;

pub async fn run(config: Config) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    video::warn_if_exclusive_caps_disabled();

    let api = GoProHttpClient::new(config.http_timeout)?;
    let (net_tx, mut net_rx) = mpsc::channel::<NetEvent>(32);
    let monitor_cancel = CancellationToken::new();
    net_detect::spawn_netlink_monitor(net_tx, monitor_cancel.clone())?;

    let mut sigterm = signal(SignalKind::terminate())?;
    let mut state = DaemonState::Disconnected;
    let mut active_ffmpeg: Option<FfmpegProcess> = None;
    let mut session_cancel: Option<CancellationToken> = None;

    info!(
        res = config.res,
        fov = config.fov,
        protocol = %config.protocol,
        udp_port = config.udp_port,
        pixel_format = %config.pixel_format,
        "gopro-webcam-daemon started (state=Disconnected)"
    );

    loop {
        match state {
            DaemonState::Disconnected => {
                let event = tokio::select! {
                    _ = tokio::signal::ctrl_c() => {
                        info!("Received SIGINT");
                        StateEvent::ShutdownRequested
                    }
                    _ = sigterm.recv() => {
                        info!("Received SIGTERM");
                        StateEvent::ShutdownRequested
                    }
                    msg = net_rx.recv() => match msg {
                        Some(NetEvent::GoProAttached { ifindex, ifname, host_ip, camera_ip }) => {
                            StateEvent::GoProAttached(CameraSession {
                                ifindex,
                                ifname,
                                host_ip,
                                camera_ip,
                            })
                        }
                        Some(NetEvent::InterfaceDetached { .. }) => continue,
                        None => {
                            error!("rtnetlink event channel closed");
                            StateEvent::ShutdownRequested
                        }
                    }
                };

                let out = transition(state, event);
                state = out.next_state;
                if out.should_exit {
                    break;
                }
            }

            DaemonState::Configuring(ref session) => {
                let cancel = CancellationToken::new();
                session_cancel = Some(cancel.clone());
                info!(
                    ifname = %session.ifname,
                    camera_ip = %session.camera_ip,
                    "State -> Configuring"
                );

                let (cfg_tx, mut cfg_rx) = oneshot::channel::<Result<PathBuf, String>>();
                let api_clone = api.clone();
                let cfg_clone = config.clone();
                let camera_ip = session.camera_ip;
                let task_cancel = cancel.clone();

                tokio::spawn(async move {
                    let result = configure_camera(&api_clone, &cfg_clone, camera_ip, task_cancel).await;
                    let _ = cfg_tx.send(result);
                });

                let event = loop {
                    tokio::select! {
                        _ = tokio::signal::ctrl_c() => {
                            info!("Received SIGINT during Configuring");
                            cancel.cancel();
                            break StateEvent::ShutdownRequested;
                        }
                        _ = sigterm.recv() => {
                            info!("Received SIGTERM during Configuring");
                            cancel.cancel();
                            break StateEvent::ShutdownRequested;
                        }
                        res = &mut cfg_rx => {
                            break match res {
                                Ok(Ok(video_device)) => StateEvent::Configured { video_device },
                                Ok(Err(err)) => StateEvent::ConfigureFailed(err),
                                Err(_) => StateEvent::ConfigureFailed("Configure task aborted".into()),
                            };
                        }
                        msg = net_rx.recv() => match msg {
                            Some(NetEvent::InterfaceDetached { ifindex, reason }) => {
                                if ifindex == session.ifindex {
                                    info!(ifindex, %reason, "GoPro detached during Configuring");
                                    cancel.cancel();
                                    break StateEvent::InterfaceDetached { ifindex };
                                }
                            }
                            Some(NetEvent::GoProAttached { .. }) => {}
                            None => {
                                cancel.cancel();
                                break StateEvent::ShutdownRequested;
                            }
                        }
                    }
                };

                let out = transition(state, event);
                state = out.next_state;
                if out.should_exit {
                    break;
                }
            }

            DaemonState::Streaming {
                ref session,
                ref video_device,
            } => {
                info!(
                    ifname = %session.ifname,
                    camera_ip = %session.camera_ip,
                    device = %video_device.display(),
                    "State -> Streaming"
                );

                let mut proc = match ffmpeg::spawn_ffmpeg(
                    config.udp_port,
                    &config.pixel_format,
                    video_device,
                ) {
                    Ok(p) => p,
                    Err(err) => {
                        error!(error = %err, "Failed to spawn ffmpeg");
                        let out = transition(
                            state,
                            StateEvent::FfmpegExited(format!("spawn error: {err}")),
                        );
                        state = out.next_state;
                        continue;
                    }
                };

                let ka_cancel = CancellationToken::new();
                session_cancel = Some(ka_cancel.clone());
                let (ka_fail_tx, mut ka_fail_rx) = oneshot::channel::<()>();

                let ka_api = api.clone();
                let ka_ip = session.camera_ip;
                let ka_interval = config.keepalive_interval;
                let ka_max_failures = config.keepalive_max_failures;
                let ka_token = ka_cancel.clone();

                tokio::spawn(async move {
                    let mut ticker = tokio::time::interval(ka_interval);
                    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                    ticker.tick().await; // skip immediate tick right after start
                    let mut failures: u32 = 0;

                    loop {
                        tokio::select! {
                            _ = ka_token.cancelled() => break,
                            _ = ticker.tick() => {
                                match ka_api.keep_alive(ka_ip).await {
                                    Ok(()) => {
                                        failures = 0;
                                    }
                                    Err(err) => {
                                        failures += 1;
                                        warn!(
                                            %ka_ip,
                                            failures,
                                            max = ka_max_failures,
                                            error = %err,
                                            "GoPro keep_alive failed"
                                        );
                                        if failures >= ka_max_failures {
                                            let _ = ka_fail_tx.send(());
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    }
                });

                let event = loop {
                    tokio::select! {
                        _ = tokio::signal::ctrl_c() => {
                            info!("Received SIGINT during Streaming");
                            break StateEvent::ShutdownRequested;
                        }
                        _ = sigterm.recv() => {
                            info!("Received SIGTERM during Streaming");
                            break StateEvent::ShutdownRequested;
                        }
                        status = proc.child.wait() => {
                            let msg = match status {
                                Ok(s) => format!("exit status {s}"),
                                Err(e) => format!("wait error: {e}"),
                            };
                            warn!(%msg, "ffmpeg exited unexpectedly");
                            break StateEvent::FfmpegExited(msg);
                        }
                        Ok(()) = &mut ka_fail_rx => {
                            warn!("Repeated keep_alive failures; entering Teardown");
                            break StateEvent::KeepAliveFailed;
                        }
                        msg = net_rx.recv() => match msg {
                            Some(NetEvent::InterfaceDetached { ifindex, reason }) => {
                                if ifindex == session.ifindex {
                                    info!(ifindex, %reason, "GoPro detached during Streaming");
                                    break StateEvent::InterfaceDetached { ifindex };
                                }
                            }
                            Some(NetEvent::GoProAttached { .. }) => {}
                            None => break StateEvent::ShutdownRequested,
                        }
                    }
                };

                active_ffmpeg = Some(proc);
                let out = transition(state, event);
                state = out.next_state;
                if out.should_exit {
                    break;
                }
            }

            DaemonState::Teardown {
                ref session,
                ref reason,
                camera_reachable,
            } => {
                info!(
                    ifname = %session.ifname,
                    camera_ip = %session.camera_ip,
                    ?reason,
                    camera_reachable,
                    "State -> Teardown"
                );

                if let Some(cancel) = session_cancel.take() {
                    cancel.cancel();
                }

                if let Some(proc) = active_ffmpeg.take() {
                    proc.terminate(config.ffmpeg_shutdown_timeout).await;
                }

                if camera_reachable {
                    api.best_effort_stop(session.camera_ip, Duration::from_secs(2))
                        .await;
                }

                let out = transition(state, StateEvent::TeardownCompleted);
                state = out.next_state;
                if out.should_exit {
                    break;
                }
                info!("State -> Disconnected");
            }
        }
    }

    monitor_cancel.cancel();
    info!("gopro-webcam-daemon exiting cleanly");
    Ok(())
}

async fn configure_camera(
    api: &GoProHttpClient,
    config: &Config,
    camera_ip: std::net::Ipv4Addr,
    cancel: CancellationToken,
) -> Result<PathBuf, String> {
    let mut last_err = String::new();
    let mut status = None;

    for attempt in 1..=config.configure_retries {
        if cancel.is_cancelled() {
            return Err("cancelled".to_string());
        }
        match api.webcam_status(camera_ip).await {
            Ok(s) => {
                info!(%camera_ip, attempt, status = ?s, "GoPro HTTP API is ready");
                status = Some(s);
                break;
            }
            Err(err) => {
                last_err = err.to_string();
                warn!(
                    %camera_ip,
                    attempt,
                    max = config.configure_retries,
                    error = %err,
                    "Waiting for GoPro HTTP API readiness"
                );
                if attempt < config.configure_retries {
                    tokio::select! {
                        _ = cancel.cancelled() => return Err("cancelled".to_string()),
                        _ = tokio::time::sleep(config.configure_backoff) => {}
                    }
                }
            }
        }
    }

    let Some(current_status) = status else {
        return Err(format!(
            "GoPro HTTP API did not become ready after {} attempts: {last_err}",
            config.configure_retries
        ));
    };

    if current_status != WebcamStatus::Off {
        info!(%camera_ip, ?current_status, "Camera not in Off state; resetting webcam session");
        if matches!(
            current_status,
            WebcamStatus::HighPowerPreview | WebcamStatus::LowPowerPreview
        ) && let Err(err) = api.webcam_stop(camera_ip).await
        {
            warn!(%camera_ip, error = %err, "Failed to stop previous webcam stream");
        }
        if let Err(err) = api.webcam_exit(camera_ip).await {
            warn!(%camera_ip, error = %err, "Failed to exit previous webcam mode");
        }
        tokio::select! {
            _ = cancel.cancelled() => return Err("cancelled".to_string()),
            _ = tokio::time::sleep(Duration::from_millis(250)) => {}
        }
    }

    let video_dev = video::discover_loopback_device(
        Path::new(video::SYS_CLASS_V4L_PATH),
        Path::new(video::DEV_PATH),
        config.video_device.as_deref(),
    )
    .map_err(|e| e.to_string())?;

    video::check_rw_access(&video_dev.path).map_err(|e| e.to_string())?;
    info!(device = %video_dev.path.display(), name = %video_dev.name, "Selected v4l2loopback device");

    if cancel.is_cancelled() {
        return Err("cancelled".to_string());
    }

    api.webcam_start(
        camera_ip,
        config.res,
        config.fov,
        &config.protocol,
        config.udp_port,
    )
    .await
    .map_err(|e| e.to_string())?;

    Ok(video_dev.path)
}
