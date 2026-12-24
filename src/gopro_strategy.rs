use std::time::Duration;

use crate::config::{StrategySelection, WebcamFov, WebcamResolution};
use crate::gopro_api::WebcamStatus;

pub const PORT_OPEN_GOPRO: u16 = 8080;
pub const PORT_LEGACY_HTTP: u16 = 80;
const POST_START_SETTINGS_DELAY: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CameraInfo {
    pub model_number: Option<u32>,
    pub model_name: Option<String>,
    pub firmware_version: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraModel {
    Hero8,
    Hero9,
    Hero10,
    Hero11,
    Hero12,
    Hero13,
    Unknown,
}

impl CameraModel {
    pub fn from_info(info: &CameraInfo) -> Self {
        if let Some(num) = info.model_number {
            match num {
                50 => return Self::Hero8,
                55 => return Self::Hero9,
                57 => return Self::Hero10,
                58 | 60 => return Self::Hero11,
                62 => return Self::Hero12,
                65 => return Self::Hero13,
                _ => {}
            }
        }

        if let Some(ref name) = info.model_name {
            let lower = name.to_ascii_lowercase();
            if lower.contains("hero13") || lower.contains("hero 13") {
                return Self::Hero13;
            }
            if lower.contains("hero12") || lower.contains("hero 12") {
                return Self::Hero12;
            }
            if lower.contains("hero11") || lower.contains("hero 11") {
                return Self::Hero11;
            }
            if lower.contains("hero10") || lower.contains("hero 10") {
                return Self::Hero10;
            }
            if lower.contains("hero9") || lower.contains("hero 9") {
                return Self::Hero9;
            }
            if lower.contains("hero8") || lower.contains("hero 8") {
                return Self::Hero8;
            }
        }

        Self::Unknown
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamParams {
    pub resolution: WebcamResolution,
    pub fov: WebcamFov,
    pub protocol: String,
    pub udp_port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpCommand {
    pub port: u16,
    pub path_and_query: String,
    pub fallback: Option<(u16, String)>,
    pub best_effort: bool,
    pub delay_before: Duration,
    pub description: &'static str,
}

pub trait GoProStrategy: Send + Sync {
    fn name(&self) -> &'static str;
    fn status_endpoints(&self) -> Vec<(u16, String)>;
    fn reset_commands(&self, current_status: WebcamStatus) -> Vec<HttpCommand>;
    fn start_commands(&self, params: &StreamParams) -> Vec<HttpCommand>;
    fn stop_command(&self) -> HttpCommand;
    fn keep_alive_command(&self) -> HttpCommand;
}

pub fn open_gopro_res_code(res: WebcamResolution) -> u8 {
    match res {
        WebcamResolution::Res480p => 4,
        WebcamResolution::Res720p => 7,
        WebcamResolution::Res1080p => 12,
        WebcamResolution::Raw(n) => n,
    }
}

pub fn connect_res_value(res: WebcamResolution) -> u16 {
    match res {
        WebcamResolution::Res480p => 480,
        WebcamResolution::Res720p => 720,
        WebcamResolution::Res1080p => 1080,
        WebcamResolution::Raw(n) => n as u16,
    }
}

pub fn open_gopro_fov_code(fov: WebcamFov) -> u8 {
    match fov {
        WebcamFov::Wide => 0,
        WebcamFov::Narrow => 2,
        WebcamFov::SuperView => 3,
        WebcamFov::Linear => 4,
        WebcamFov::Raw(n) => n,
    }
}

pub fn connect_fov_code(fov: WebcamFov) -> u8 {
    match fov {
        WebcamFov::Wide => 0,
        WebcamFov::SuperView => 3,
        WebcamFov::Linear => 4,
        WebcamFov::Narrow => 6,
        WebcamFov::Raw(n) => n,
    }
}

fn open_gopro_reset_commands(current_status: WebcamStatus) -> Vec<HttpCommand> {
    let mut cmds = Vec::new();
    match current_status {
        WebcamStatus::Off => return cmds,
        WebcamStatus::HighPowerPreview | WebcamStatus::LowPowerPreview => {
            cmds.push(HttpCommand {
                port: PORT_OPEN_GOPRO,
                path_and_query: "/gopro/webcam/stop".to_string(),
                fallback: None,
                best_effort: true,
                delay_before: Duration::ZERO,
                description: "stop previous webcam stream",
            });
        }
        WebcamStatus::Idle | WebcamStatus::Unknown(_) => {}
    }
    cmds.push(HttpCommand {
        port: PORT_OPEN_GOPRO,
        path_and_query: "/gopro/webcam/exit".to_string(),
        fallback: None,
        best_effort: true,
        delay_before: Duration::ZERO,
        description: "exit previous webcam mode",
    });
    cmds
}

fn open_gopro_start_url(params: &StreamParams) -> String {
    let res = open_gopro_res_code(params.resolution);
    let fov = open_gopro_fov_code(params.fov);
    format!(
        "/gopro/webcam/start?res={res}&fov={fov}&protocol={}&port={}",
        params.protocol, params.udp_port
    )
}

/// Strategy for HERO9 Black (model #55).
/// Older HERO9 firmware often ignores `fov` passed solely to `/gopro/webcam/start`,
/// so this strategy sets setting 43 (Webcam Digital Lenses) before start and applies
/// `/gp/gpWebcam/SETTINGS?fov=...` (GoPro Connect FOV codes) after start.
pub struct Hero9Strategy;

impl GoProStrategy for Hero9Strategy {
    fn name(&self) -> &'static str {
        "hero9"
    }

    fn status_endpoints(&self) -> Vec<(u16, String)> {
        vec![
            (PORT_OPEN_GOPRO, "/gopro/webcam/status".to_string()),
            (PORT_OPEN_GOPRO, "/gp/gpWebcam/STATUS".to_string()),
        ]
    }

    fn reset_commands(&self, current_status: WebcamStatus) -> Vec<HttpCommand> {
        open_gopro_reset_commands(current_status)
    }

    fn start_commands(&self, params: &StreamParams) -> Vec<HttpCommand> {
        let og_fov = open_gopro_fov_code(params.fov);
        let connect_fov = connect_fov_code(params.fov);
        vec![
            HttpCommand {
                port: PORT_OPEN_GOPRO,
                path_and_query: format!("/gopro/camera/setting?setting=43&option={og_fov}"),
                fallback: Some((
                    PORT_OPEN_GOPRO,
                    format!("/gp/gpControl/setting/43/{og_fov}"),
                )),
                best_effort: true,
                delay_before: Duration::ZERO,
                description: "set webcam digital lens (setting 43)",
            },
            HttpCommand {
                port: PORT_OPEN_GOPRO,
                path_and_query: open_gopro_start_url(params),
                fallback: None,
                best_effort: false,
                delay_before: Duration::ZERO,
                description: "start webcam stream",
            },
            HttpCommand {
                port: PORT_OPEN_GOPRO,
                path_and_query: format!("/gp/gpWebcam/SETTINGS?fov={connect_fov}"),
                fallback: Some((
                    PORT_LEGACY_HTTP,
                    format!("/gp/gpWebcam/SETTINGS?fov={connect_fov}"),
                )),
                best_effort: true,
                delay_before: POST_START_SETTINGS_DELAY,
                description: "apply HERO9 GoPro Connect FOV setting",
            },
        ]
    }

    fn stop_command(&self) -> HttpCommand {
        HttpCommand {
            port: PORT_OPEN_GOPRO,
            path_and_query: "/gopro/webcam/stop".to_string(),
            fallback: Some((PORT_OPEN_GOPRO, "/gp/gpWebcam/STOP".to_string())),
            best_effort: true,
            delay_before: Duration::ZERO,
            description: "stop webcam stream",
        }
    }

    fn keep_alive_command(&self) -> HttpCommand {
        HttpCommand {
            port: PORT_OPEN_GOPRO,
            path_and_query: "/gopro/camera/keep_alive".to_string(),
            fallback: None,
            best_effort: false,
            delay_before: Duration::ZERO,
            description: "keep camera alive",
        }
    }
}

/// Strategy for HERO8 Black (model #50) using the legacy `/gp/gpWebcam/*` endpoints.
pub struct Hero8Strategy;

impl GoProStrategy for Hero8Strategy {
    fn name(&self) -> &'static str {
        "hero8"
    }

    fn status_endpoints(&self) -> Vec<(u16, String)> {
        vec![
            (PORT_OPEN_GOPRO, "/gp/gpWebcam/STATUS".to_string()),
            (PORT_LEGACY_HTTP, "/gp/gpWebcam/STATUS".to_string()),
        ]
    }

    fn reset_commands(&self, current_status: WebcamStatus) -> Vec<HttpCommand> {
        let mut cmds = Vec::new();
        match current_status {
            WebcamStatus::Off => return cmds,
            WebcamStatus::HighPowerPreview | WebcamStatus::LowPowerPreview => {
                cmds.push(HttpCommand {
                    port: PORT_OPEN_GOPRO,
                    path_and_query: "/gp/gpWebcam/STOP".to_string(),
                    fallback: Some((PORT_LEGACY_HTTP, "/gp/gpWebcam/STOP".to_string())),
                    best_effort: true,
                    delay_before: Duration::ZERO,
                    description: "stop previous legacy webcam stream",
                });
            }
            WebcamStatus::Idle | WebcamStatus::Unknown(_) => {}
        }
        cmds.push(HttpCommand {
            port: PORT_OPEN_GOPRO,
            path_and_query: "/gp/gpWebcam/EXIT".to_string(),
            fallback: Some((PORT_LEGACY_HTTP, "/gp/gpWebcam/EXIT".to_string())),
            best_effort: true,
            delay_before: Duration::ZERO,
            description: "exit previous legacy webcam mode",
        });
        cmds
    }

    fn start_commands(&self, params: &StreamParams) -> Vec<HttpCommand> {
        let connect_res = connect_res_value(params.resolution);
        let connect_fov = connect_fov_code(params.fov);
        vec![
            HttpCommand {
                port: PORT_OPEN_GOPRO,
                path_and_query: format!("/gp/gpWebcam/SETTINGS?fov={connect_fov}"),
                fallback: Some((
                    PORT_LEGACY_HTTP,
                    format!("/gp/gpWebcam/SETTINGS?fov={connect_fov}"),
                )),
                best_effort: true,
                delay_before: Duration::ZERO,
                description: "pre-set HERO8 GoPro Connect FOV",
            },
            HttpCommand {
                port: PORT_OPEN_GOPRO,
                path_and_query: format!("/gp/gpWebcam/START?res={connect_res}"),
                fallback: Some((
                    PORT_LEGACY_HTTP,
                    format!("/gp/gpWebcam/START?res={connect_res}"),
                )),
                best_effort: false,
                delay_before: Duration::ZERO,
                description: "start HERO8 legacy webcam stream",
            },
            HttpCommand {
                port: PORT_OPEN_GOPRO,
                path_and_query: format!("/gp/gpWebcam/SETTINGS?fov={connect_fov}"),
                fallback: Some((
                    PORT_LEGACY_HTTP,
                    format!("/gp/gpWebcam/SETTINGS?fov={connect_fov}"),
                )),
                best_effort: true,
                delay_before: POST_START_SETTINGS_DELAY,
                description: "apply HERO8 GoPro Connect FOV after start",
            },
        ]
    }

    fn stop_command(&self) -> HttpCommand {
        HttpCommand {
            port: PORT_OPEN_GOPRO,
            path_and_query: "/gp/gpWebcam/STOP".to_string(),
            fallback: Some((PORT_LEGACY_HTTP, "/gp/gpWebcam/STOP".to_string())),
            best_effort: true,
            delay_before: Duration::ZERO,
            description: "stop HERO8 legacy webcam stream",
        }
    }

    fn keep_alive_command(&self) -> HttpCommand {
        HttpCommand {
            port: PORT_OPEN_GOPRO,
            path_and_query: "/gp/gpWebcam/STATUS".to_string(),
            fallback: Some((PORT_LEGACY_HTTP, "/gp/gpWebcam/STATUS".to_string())),
            best_effort: false,
            delay_before: Duration::ZERO,
            description: "poll HERO8 webcam status keep-alive",
        }
    }
}

/// Strategy for HERO10 Black (#57) and HERO11 Black (#58/#60).
/// Sets Open GoPro setting 43 (Webcam Digital Lenses) before `/gopro/webcam/start`.
pub struct Hero10And11Strategy;

impl GoProStrategy for Hero10And11Strategy {
    fn name(&self) -> &'static str {
        "hero10_11"
    }

    fn status_endpoints(&self) -> Vec<(u16, String)> {
        vec![(PORT_OPEN_GOPRO, "/gopro/webcam/status".to_string())]
    }

    fn reset_commands(&self, current_status: WebcamStatus) -> Vec<HttpCommand> {
        open_gopro_reset_commands(current_status)
    }

    fn start_commands(&self, params: &StreamParams) -> Vec<HttpCommand> {
        let og_fov = open_gopro_fov_code(params.fov);
        vec![
            HttpCommand {
                port: PORT_OPEN_GOPRO,
                path_and_query: format!("/gopro/camera/setting?setting=43&option={og_fov}"),
                fallback: None,
                best_effort: true,
                delay_before: Duration::ZERO,
                description: "set webcam digital lens (setting 43)",
            },
            HttpCommand {
                port: PORT_OPEN_GOPRO,
                path_and_query: open_gopro_start_url(params),
                fallback: None,
                best_effort: false,
                delay_before: Duration::ZERO,
                description: "start webcam stream",
            },
        ]
    }

    fn stop_command(&self) -> HttpCommand {
        HttpCommand {
            port: PORT_OPEN_GOPRO,
            path_and_query: "/gopro/webcam/stop".to_string(),
            fallback: None,
            best_effort: true,
            delay_before: Duration::ZERO,
            description: "stop webcam stream",
        }
    }

    fn keep_alive_command(&self) -> HttpCommand {
        HttpCommand {
            port: PORT_OPEN_GOPRO,
            path_and_query: "/gopro/camera/keep_alive".to_string(),
            fallback: None,
            best_effort: false,
            delay_before: Duration::ZERO,
            description: "keep camera alive",
        }
    }
}

/// Standard Open GoPro v2.0 strategy for HERO12, HERO13, and unknown models.
pub struct OpenGoProV2Strategy;

impl GoProStrategy for OpenGoProV2Strategy {
    fn name(&self) -> &'static str {
        "open_gopro_v2"
    }

    fn status_endpoints(&self) -> Vec<(u16, String)> {
        vec![(PORT_OPEN_GOPRO, "/gopro/webcam/status".to_string())]
    }

    fn reset_commands(&self, current_status: WebcamStatus) -> Vec<HttpCommand> {
        open_gopro_reset_commands(current_status)
    }

    fn start_commands(&self, params: &StreamParams) -> Vec<HttpCommand> {
        vec![HttpCommand {
            port: PORT_OPEN_GOPRO,
            path_and_query: open_gopro_start_url(params),
            fallback: None,
            best_effort: false,
            delay_before: Duration::ZERO,
            description: "start webcam stream",
        }]
    }

    fn stop_command(&self) -> HttpCommand {
        HttpCommand {
            port: PORT_OPEN_GOPRO,
            path_and_query: "/gopro/webcam/stop".to_string(),
            fallback: None,
            best_effort: true,
            delay_before: Duration::ZERO,
            description: "stop webcam stream",
        }
    }

    fn keep_alive_command(&self) -> HttpCommand {
        HttpCommand {
            port: PORT_OPEN_GOPRO,
            path_and_query: "/gopro/camera/keep_alive".to_string(),
            fallback: None,
            best_effort: false,
            delay_before: Duration::ZERO,
            description: "keep camera alive",
        }
    }
}

/// Endpoints probed during initial HTTP readiness check when `strategy = "auto"`.
pub fn auto_probe_status_endpoints() -> Vec<(u16, String)> {
    vec![
        (PORT_OPEN_GOPRO, "/gopro/webcam/status".to_string()),
        (PORT_OPEN_GOPRO, "/gp/gpWebcam/STATUS".to_string()),
        (PORT_LEGACY_HTTP, "/gp/gpWebcam/STATUS".to_string()),
    ]
}

pub fn select_strategy(
    detected: CameraModel,
    selection: StrategySelection,
) -> Box<dyn GoProStrategy> {
    match selection {
        StrategySelection::Hero8 => Box::new(Hero8Strategy),
        StrategySelection::Hero9 => Box::new(Hero9Strategy),
        StrategySelection::Hero10 | StrategySelection::Hero11 => Box::new(Hero10And11Strategy),
        StrategySelection::Hero12 | StrategySelection::Hero13 | StrategySelection::OpenGoProV2 => {
            Box::new(OpenGoProV2Strategy)
        }
        StrategySelection::Auto => match detected {
            CameraModel::Hero8 => Box::new(Hero8Strategy),
            CameraModel::Hero9 => Box::new(Hero9Strategy),
            CameraModel::Hero10 | CameraModel::Hero11 => Box::new(Hero10And11Strategy),
            CameraModel::Hero12 | CameraModel::Hero13 | CameraModel::Unknown => {
                Box::new(OpenGoProV2Strategy)
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(fov: WebcamFov) -> StreamParams {
        StreamParams {
            resolution: WebcamResolution::Res1080p,
            fov,
            protocol: "TS".to_string(),
            udp_port: 8554,
        }
    }

    #[test]
    fn detects_models_by_number_and_name() {
        assert_eq!(
            CameraModel::from_info(&CameraInfo {
                model_number: Some(55),
                ..Default::default()
            }),
            CameraModel::Hero9
        );
        assert_eq!(
            CameraModel::from_info(&CameraInfo {
                model_number: Some(57),
                ..Default::default()
            }),
            CameraModel::Hero10
        );
        assert_eq!(
            CameraModel::from_info(&CameraInfo {
                model_number: Some(58),
                ..Default::default()
            }),
            CameraModel::Hero11
        );
        assert_eq!(
            CameraModel::from_info(&CameraInfo {
                model_number: Some(62),
                ..Default::default()
            }),
            CameraModel::Hero12
        );
        assert_eq!(
            CameraModel::from_info(&CameraInfo {
                model_number: Some(65),
                ..Default::default()
            }),
            CameraModel::Hero13
        );
        assert_eq!(
            CameraModel::from_info(&CameraInfo {
                model_number: Some(50),
                ..Default::default()
            }),
            CameraModel::Hero8
        );
        assert_eq!(
            CameraModel::from_info(&CameraInfo {
                model_name: Some("HERO11 Black Mini".to_string()),
                ..Default::default()
            }),
            CameraModel::Hero11
        );
        assert_eq!(
            CameraModel::from_info(&CameraInfo {
                model_name: Some("HERO9 Black".to_string()),
                ..Default::default()
            }),
            CameraModel::Hero9
        );
        assert_eq!(
            CameraModel::from_info(&CameraInfo::default()),
            CameraModel::Unknown
        );
    }

    #[test]
    fn selects_strategy_auto_and_override() {
        assert_eq!(
            select_strategy(CameraModel::Hero8, StrategySelection::Auto).name(),
            "hero8"
        );
        assert_eq!(
            select_strategy(CameraModel::Hero9, StrategySelection::Auto).name(),
            "hero9"
        );
        assert_eq!(
            select_strategy(CameraModel::Hero10, StrategySelection::Auto).name(),
            "hero10_11"
        );
        assert_eq!(
            select_strategy(CameraModel::Hero11, StrategySelection::Auto).name(),
            "hero10_11"
        );
        assert_eq!(
            select_strategy(CameraModel::Hero12, StrategySelection::Auto).name(),
            "open_gopro_v2"
        );
        assert_eq!(
            select_strategy(CameraModel::Unknown, StrategySelection::Auto).name(),
            "open_gopro_v2"
        );
        assert_eq!(
            select_strategy(CameraModel::Hero12, StrategySelection::Hero9).name(),
            "hero9"
        );
    }

    #[test]
    fn hero9_strategy_uses_setting_43_and_post_start_gpwebcam_settings() {
        let strat = Hero9Strategy;

        let linear_cmds = strat.start_commands(&params(WebcamFov::Linear));
        assert_eq!(linear_cmds.len(), 3);
        assert_eq!(
            linear_cmds[0].path_and_query,
            "/gopro/camera/setting?setting=43&option=4"
        );
        assert_eq!(
            linear_cmds[0].fallback,
            Some((8080, "/gp/gpControl/setting/43/4".to_string()))
        );
        assert!(linear_cmds[0].best_effort);
        assert_eq!(
            linear_cmds[1].path_and_query,
            "/gopro/webcam/start?res=12&fov=4&protocol=TS&port=8554"
        );
        assert!(!linear_cmds[1].best_effort);
        assert_eq!(
            linear_cmds[2].path_and_query,
            "/gp/gpWebcam/SETTINGS?fov=4"
        );
        assert_eq!(
            linear_cmds[2].fallback,
            Some((80, "/gp/gpWebcam/SETTINGS?fov=4".to_string()))
        );
        assert_eq!(linear_cmds[2].delay_before, Duration::from_millis(250));

        let narrow_cmds = strat.start_commands(&params(WebcamFov::Narrow));
        assert_eq!(
            narrow_cmds[0].path_and_query,
            "/gopro/camera/setting?setting=43&option=2"
        );
        assert_eq!(
            narrow_cmds[2].path_and_query,
            "/gp/gpWebcam/SETTINGS?fov=6"
        );
    }

    #[test]
    fn hero8_strategy_uses_legacy_endpoints() {
        let strat = Hero8Strategy;
        let cmds = strat.start_commands(&params(WebcamFov::Narrow));
        assert_eq!(cmds.len(), 3);
        assert_eq!(cmds[0].path_and_query, "/gp/gpWebcam/SETTINGS?fov=6");
        assert_eq!(cmds[1].path_and_query, "/gp/gpWebcam/START?res=1080");
        assert!(!cmds[1].best_effort);
        assert_eq!(cmds[2].path_and_query, "/gp/gpWebcam/SETTINGS?fov=6");
        assert_eq!(strat.keep_alive_command().path_and_query, "/gp/gpWebcam/STATUS");
        assert_eq!(strat.stop_command().path_and_query, "/gp/gpWebcam/STOP");
    }

    #[test]
    fn hero10_11_and_open_gopro_v2_strategies() {
        let h10 = Hero10And11Strategy;
        let h10_cmds = h10.start_commands(&params(WebcamFov::Linear));
        assert_eq!(h10_cmds.len(), 2);
        assert_eq!(
            h10_cmds[0].path_and_query,
            "/gopro/camera/setting?setting=43&option=4"
        );
        assert_eq!(
            h10_cmds[1].path_and_query,
            "/gopro/webcam/start?res=12&fov=4&protocol=TS&port=8554"
        );

        let v2 = OpenGoProV2Strategy;
        let v2_cmds = v2.start_commands(&params(WebcamFov::Wide));
        assert_eq!(v2_cmds.len(), 1);
        assert_eq!(
            v2_cmds[0].path_and_query,
            "/gopro/webcam/start?res=12&fov=0&protocol=TS&port=8554"
        );
    }
}
