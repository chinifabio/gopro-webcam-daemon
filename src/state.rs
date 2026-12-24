use std::net::Ipv4Addr;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraSession {
    pub ifindex: u32,
    pub ifname: String,
    pub host_ip: Ipv4Addr,
    pub camera_ip: Ipv4Addr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TeardownReason {
    InterfaceDetached,
    ConfigureFailed(String),
    FfmpegExited(String),
    KeepAliveFailed,
    DaemonShutdown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DaemonState {
    Disconnected,
    Configuring(CameraSession),
    Streaming {
        session: CameraSession,
        video_device: PathBuf,
    },
    Teardown {
        session: CameraSession,
        reason: TeardownReason,
        camera_reachable: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateEvent {
    GoProAttached(CameraSession),
    InterfaceDetached { ifindex: u32 },
    Configured { video_device: PathBuf },
    ConfigureFailed(String),
    FfmpegExited(String),
    KeepAliveFailed,
    TeardownCompleted,
    ShutdownRequested,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitionOutcome {
    pub next_state: DaemonState,
    pub should_exit: bool,
    pub changed: bool,
}

pub fn transition(state: DaemonState, event: StateEvent) -> TransitionOutcome {
    match (state, event) {
        (DaemonState::Disconnected, StateEvent::GoProAttached(session)) => TransitionOutcome {
            next_state: DaemonState::Configuring(session),
            should_exit: false,
            changed: true,
        },
        (DaemonState::Disconnected, StateEvent::ShutdownRequested) => TransitionOutcome {
            next_state: DaemonState::Disconnected,
            should_exit: true,
            changed: false,
        },
        (DaemonState::Configuring(session), StateEvent::InterfaceDetached { ifindex })
            if ifindex == session.ifindex =>
        {
            TransitionOutcome {
                next_state: DaemonState::Teardown {
                    session,
                    reason: TeardownReason::InterfaceDetached,
                    camera_reachable: false,
                },
                should_exit: false,
                changed: true,
            }
        }
        (DaemonState::Configuring(session), StateEvent::Configured { video_device }) => {
            TransitionOutcome {
                next_state: DaemonState::Streaming {
                    session,
                    video_device,
                },
                should_exit: false,
                changed: true,
            }
        }
        (DaemonState::Configuring(session), StateEvent::ConfigureFailed(err)) => {
            TransitionOutcome {
                next_state: DaemonState::Teardown {
                    session,
                    reason: TeardownReason::ConfigureFailed(err),
                    camera_reachable: true,
                },
                should_exit: false,
                changed: true,
            }
        }
        (DaemonState::Configuring(session), StateEvent::ShutdownRequested) => TransitionOutcome {
            next_state: DaemonState::Teardown {
                session,
                reason: TeardownReason::DaemonShutdown,
                camera_reachable: true,
            },
            should_exit: false,
            changed: true,
        },
        (DaemonState::Streaming { session, .. }, StateEvent::InterfaceDetached { ifindex })
            if ifindex == session.ifindex =>
        {
            TransitionOutcome {
                next_state: DaemonState::Teardown {
                    session,
                    reason: TeardownReason::InterfaceDetached,
                    camera_reachable: false,
                },
                should_exit: false,
                changed: true,
            }
        }
        (DaemonState::Streaming { session, .. }, StateEvent::FfmpegExited(msg)) => {
            TransitionOutcome {
                next_state: DaemonState::Teardown {
                    session,
                    reason: TeardownReason::FfmpegExited(msg),
                    camera_reachable: true,
                },
                should_exit: false,
                changed: true,
            }
        }
        (DaemonState::Streaming { session, .. }, StateEvent::KeepAliveFailed) => {
            TransitionOutcome {
                next_state: DaemonState::Teardown {
                    session,
                    reason: TeardownReason::KeepAliveFailed,
                    camera_reachable: true,
                },
                should_exit: false,
                changed: true,
            }
        }
        (DaemonState::Streaming { session, .. }, StateEvent::ShutdownRequested) => {
            TransitionOutcome {
                next_state: DaemonState::Teardown {
                    session,
                    reason: TeardownReason::DaemonShutdown,
                    camera_reachable: true,
                },
                should_exit: false,
                changed: true,
            }
        }
        (DaemonState::Teardown { reason, .. }, StateEvent::TeardownCompleted) => {
            TransitionOutcome {
                next_state: DaemonState::Disconnected,
                should_exit: matches!(reason, TeardownReason::DaemonShutdown),
                changed: true,
            }
        }
        (current, _) => TransitionOutcome {
            next_state: current,
            should_exit: false,
            changed: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_session(ifindex: u32) -> CameraSession {
        CameraSession {
            ifindex,
            ifname: format!("usb{ifindex}"),
            host_ip: Ipv4Addr::new(172, 25, 123, 50),
            camera_ip: Ipv4Addr::new(172, 25, 123, 51),
        }
    }

    #[test]
    fn happy_path_lifecycle() {
        let s = sample_session(7);
        let t1 = transition(
            DaemonState::Disconnected,
            StateEvent::GoProAttached(s.clone()),
        );
        assert!(t1.changed);
        assert!(!t1.should_exit);
        assert_eq!(t1.next_state, DaemonState::Configuring(s.clone()));

        let t2 = transition(
            t1.next_state,
            StateEvent::Configured {
                video_device: PathBuf::from("/dev/video0"),
            },
        );
        assert!(t2.changed);
        assert_eq!(
            t2.next_state,
            DaemonState::Streaming {
                session: s.clone(),
                video_device: PathBuf::from("/dev/video0"),
            }
        );

        let t3 = transition(t2.next_state, StateEvent::InterfaceDetached { ifindex: 7 });
        assert!(t3.changed);
        assert_eq!(
            t3.next_state,
            DaemonState::Teardown {
                session: s,
                reason: TeardownReason::InterfaceDetached,
                camera_reachable: false,
            }
        );

        let t4 = transition(t3.next_state, StateEvent::TeardownCompleted);
        assert!(t4.changed);
        assert!(!t4.should_exit);
        assert_eq!(t4.next_state, DaemonState::Disconnected);
    }

    #[test]
    fn detach_during_configuring_marks_camera_unreachable() {
        let s = sample_session(3);
        let t = transition(
            DaemonState::Configuring(s.clone()),
            StateEvent::InterfaceDetached { ifindex: 3 },
        );
        assert_eq!(
            t.next_state,
            DaemonState::Teardown {
                session: s,
                reason: TeardownReason::InterfaceDetached,
                camera_reachable: false,
            }
        );
    }

    #[test]
    fn configure_failure_enters_teardown() {
        let s = sample_session(3);
        let t = transition(
            DaemonState::Configuring(s.clone()),
            StateEvent::ConfigureFailed("timeout".into()),
        );
        assert_eq!(
            t.next_state,
            DaemonState::Teardown {
                session: s,
                reason: TeardownReason::ConfigureFailed("timeout".into()),
                camera_reachable: true,
            }
        );
        let done = transition(t.next_state, StateEvent::TeardownCompleted);
        assert_eq!(done.next_state, DaemonState::Disconnected);
        assert!(!done.should_exit);
    }

    #[test]
    fn ffmpeg_exit_and_keepalive_failure_trigger_teardown() {
        let s = sample_session(5);
        let streaming = DaemonState::Streaming {
            session: s.clone(),
            video_device: PathBuf::from("/dev/video0"),
        };

        let t_ff = transition(streaming.clone(), StateEvent::FfmpegExited("code 1".into()));
        assert_eq!(
            t_ff.next_state,
            DaemonState::Teardown {
                session: s.clone(),
                reason: TeardownReason::FfmpegExited("code 1".into()),
                camera_reachable: true,
            }
        );

        let t_ka = transition(streaming, StateEvent::KeepAliveFailed);
        assert_eq!(
            t_ka.next_state,
            DaemonState::Teardown {
                session: s,
                reason: TeardownReason::KeepAliveFailed,
                camera_reachable: true,
            }
        );
    }

    #[test]
    fn ignores_unrelated_detach_and_duplicate_attach() {
        let s = sample_session(5);
        let cfg = DaemonState::Configuring(s.clone());
        assert!(!transition(cfg.clone(), StateEvent::InterfaceDetached { ifindex: 99 }).changed);
        assert!(!transition(cfg, StateEvent::GoProAttached(sample_session(6))).changed);

        let streaming = DaemonState::Streaming {
            session: s,
            video_device: PathBuf::from("/dev/video0"),
        };
        assert!(
            !transition(
                streaming.clone(),
                StateEvent::InterfaceDetached { ifindex: 99 }
            )
            .changed
        );
        assert!(!transition(streaming, StateEvent::GoProAttached(sample_session(5))).changed);
    }

    #[test]
    fn shutdown_exits_cleanly_from_every_state() {
        let t_disc = transition(DaemonState::Disconnected, StateEvent::ShutdownRequested);
        assert!(t_disc.should_exit);
        assert_eq!(t_disc.next_state, DaemonState::Disconnected);

        let s = sample_session(2);
        for state in [
            DaemonState::Configuring(s.clone()),
            DaemonState::Streaming {
                session: s,
                video_device: PathBuf::from("/dev/video0"),
            },
        ] {
            let t_sd = transition(state, StateEvent::ShutdownRequested);
            assert!(t_sd.changed);
            assert!(!t_sd.should_exit);
            let t_done = transition(t_sd.next_state, StateEvent::TeardownCompleted);
            assert!(t_done.should_exit);
            assert_eq!(t_done.next_state, DaemonState::Disconnected);
        }
    }
}
