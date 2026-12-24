use std::fmt;
use std::fs::{self, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use tracing::warn;

pub const SYS_EXCLUSIVE_CAPS_PATH: &str = "/sys/module/v4l2loopback/parameters/exclusive_caps";
pub const SYS_CLASS_V4L_PATH: &str = "/sys/class/video4linux";
pub const DEV_PATH: &str = "/dev";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExclusiveCapsStatus {
    Enabled(String),
    Disabled(String),
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredVideoDevice {
    pub path: PathBuf,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoError {
    NotFound(String),
    PermissionDenied { path: PathBuf, detail: String },
    Io { path: PathBuf, detail: String },
}

impl fmt::Display for VideoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(msg) => write!(f, "{msg}"),
            Self::PermissionDenied { path, detail } => {
                write!(
                    f,
                    "No read/write access to {} ({detail}). Check permissions / 'video' group membership.",
                    path.display()
                )
            }
            Self::Io { path, detail } => {
                write!(f, "Failed to open {}: {detail}", path.display())
            }
        }
    }
}

impl std::error::Error for VideoError {}

/// Parses `v4l2loopback`'s `exclusive_caps` parameter file, supporting both
/// single values (`1`, `Y`) and kernel comma-separated arrays (`Y,N,N,...`).
pub fn check_exclusive_caps_at(path: &Path) -> ExclusiveCapsStatus {
    let Ok(content) = fs::read_to_string(path) else {
        return ExclusiveCapsStatus::Missing;
    };
    let raw = content.trim().to_string();
    let enabled = raw
        .split(',')
        .any(|tok| matches!(tok.trim(), "Y" | "y" | "1"));
    if enabled {
        ExclusiveCapsStatus::Enabled(raw)
    } else {
        ExclusiveCapsStatus::Disabled(raw)
    }
}

/// Logs a clear warning at startup if `v4l2loopback` does not appear to be
/// configured with `exclusive_caps=1`.
pub fn warn_if_exclusive_caps_disabled() {
    match check_exclusive_caps_at(Path::new(SYS_EXCLUSIVE_CAPS_PATH)) {
        ExclusiveCapsStatus::Enabled(_) => {}
        ExclusiveCapsStatus::Disabled(val) => {
            warn!(
                exclusive_caps = %val,
                path = SYS_EXCLUSIVE_CAPS_PATH,
                "v4l2loopback is loaded without exclusive_caps=1; browsers/WebRTC may ignore the virtual camera. Reload with exclusive_caps=1."
            );
        }
        ExclusiveCapsStatus::Missing => {
            warn!(
                path = SYS_EXCLUSIVE_CAPS_PATH,
                "v4l2loopback exclusive_caps parameter not found; ensure v4l2loopback is loaded with exclusive_caps=1."
            );
        }
    }
}

fn parse_video_index(entry_name: &str) -> Option<u32> {
    let suffix = entry_name.strip_prefix("video")?;
    if suffix.is_empty() || !suffix.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    suffix.parse::<u32>().ok()
}

fn classify_loopback_priority(entry_path: &Path, name: &str) -> Option<u8> {
    let lower = name.to_ascii_lowercase();
    if lower.contains("gopro") {
        return Some(0);
    }
    if lower.contains("v4l2loopback")
        || lower.contains("loopback")
        || lower.contains("dummy video device")
    {
        return Some(1);
    }
    if let Ok(canonical) = fs::canonicalize(entry_path)
        && canonical
            .to_string_lossy()
            .contains("/devices/virtual/video4linux/")
    {
        return Some(2);
    }
    None
}

/// Discovers a `v4l2loopback` device node by inspecting `<sys_class_v4l_root>/video*/name`
/// (and virtual sysfs paths for custom `card_label`s), ignoring hardware cameras.
/// If `override_dev` is provided, it is returned directly.
pub fn discover_loopback_device(
    sys_class_v4l_root: &Path,
    dev_root: &Path,
    override_dev: Option<&Path>,
) -> Result<DiscoveredVideoDevice, VideoError> {
    if let Some(path) = override_dev {
        return Ok(DiscoveredVideoDevice {
            path: path.to_path_buf(),
            name: "GOPRO_VIDEO_DEVICE override".to_string(),
        });
    }

    let entries = fs::read_dir(sys_class_v4l_root).map_err(|e| {
        VideoError::NotFound(format!(
            "Cannot read {}: {e}",
            sys_class_v4l_root.display()
        ))
    })?;

    let mut candidates: Vec<(u8, u32, String)> = Vec::new();
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(name_str) = file_name.to_str() else {
            continue;
        };
        let Some(index) = parse_video_index(name_str) else {
            continue;
        };
        let entry_path = entry.path();
        let Ok(raw_label) = fs::read_to_string(entry_path.join("name")) else {
            continue;
        };
        let label = raw_label.trim().to_string();
        if let Some(priority) = classify_loopback_priority(&entry_path, &label) {
            candidates.push((priority, index, label));
        }
    }

    candidates.sort_by_key(|(priority, index, _)| (*priority, *index));
    if let Some((_, index, label)) = candidates.into_iter().next() {
        Ok(DiscoveredVideoDevice {
            path: dev_root.join(format!("video{index}")),
            name: label,
        })
    } else {
        Err(VideoError::NotFound(format!(
            "No v4l2loopback device found under {}. Load v4l2loopback or set GOPRO_VIDEO_DEVICE.",
            sys_class_v4l_root.display()
        )))
    }
}

/// Verifies read/write access to the video device node without blocking.
pub fn check_rw_access(path: &Path) -> Result<(), VideoError> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .map(|_| ())
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::PermissionDenied {
                VideoError::PermissionDenied {
                    path: path.to_path_buf(),
                    detail: err.to_string(),
                }
            } else {
                VideoError::Io {
                    path: path.to_path_buf(),
                    detail: err.to_string(),
                }
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use tempfile::TempDir;

    fn add_video_entry(sys_v4l: &Path, name: &str, label: &str) {
        let dir = sys_v4l.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("name"), format!("{label}\n")).unwrap();
    }

    #[test]
    fn prefers_gopro_over_generic_loopback_over_virtual() {
        let dir = TempDir::new().unwrap();
        let sys_v4l = dir.path().join("sys/class/video4linux");
        let virtual_target = dir.path().join("sys/devices/virtual/video4linux/video0");
        fs::create_dir_all(&sys_v4l).unwrap();
        fs::create_dir_all(&virtual_target).unwrap();
        fs::write(virtual_target.join("name"), "OBS Virtual Camera\n").unwrap();
        symlink(&virtual_target, sys_v4l.join("video0")).unwrap();

        add_video_entry(&sys_v4l, "video1", "Integrated Camera");
        add_video_entry(&sys_v4l, "video2", "Dummy video device (0x0000)");
        add_video_entry(&sys_v4l, "video10", "GoPro Webcam");

        let dev = discover_loopback_device(&sys_v4l, Path::new("/dev"), None).unwrap();
        assert_eq!(dev.path, PathBuf::from("/dev/video10"));
        assert_eq!(dev.name, "GoPro Webcam");
    }

    #[test]
    fn picks_lowest_numeric_index_within_same_priority() {
        let dir = TempDir::new().unwrap();
        let sys_v4l = dir.path().join("sys/class/video4linux");
        add_video_entry(&sys_v4l, "video10", "Dummy video device (0x0001)");
        add_video_entry(&sys_v4l, "video2", "Dummy video device (0x0000)");

        let dev = discover_loopback_device(&sys_v4l, Path::new("/dev"), None).unwrap();
        assert_eq!(dev.path, PathBuf::from("/dev/video2"));
    }

    #[test]
    fn detects_custom_labeled_virtual_loopback_device() {
        let dir = TempDir::new().unwrap();
        let sys_v4l = dir.path().join("sys/class/video4linux");
        let virtual_target = dir.path().join("sys/devices/virtual/video4linux/video5");
        fs::create_dir_all(&sys_v4l).unwrap();
        fs::create_dir_all(&virtual_target).unwrap();
        fs::write(virtual_target.join("name"), "OBS Virtual Camera\n").unwrap();
        symlink(&virtual_target, sys_v4l.join("video5")).unwrap();

        add_video_entry(&sys_v4l, "video1", "Integrated Camera");

        let dev = discover_loopback_device(&sys_v4l, Path::new("/dev"), None).unwrap();
        assert_eq!(dev.path, PathBuf::from("/dev/video5"));
        assert_eq!(dev.name, "OBS Virtual Camera");
    }

    #[test]
    fn ignores_hardware_only_devices() {
        let dir = TempDir::new().unwrap();
        let sys_v4l = dir.path().join("sys/class/video4linux");
        add_video_entry(&sys_v4l, "video0", "Integrated Camera: Integrated C");
        add_video_entry(&sys_v4l, "video1", "USB WebCam");

        assert!(discover_loopback_device(&sys_v4l, Path::new("/dev"), None).is_err());
    }

    #[test]
    fn honors_override_device() {
        let dir = TempDir::new().unwrap();
        let dev = discover_loopback_device(
            dir.path(),
            Path::new("/dev"),
            Some(Path::new("/dev/video42")),
        )
        .unwrap();
        assert_eq!(dev.path, PathBuf::from("/dev/video42"));
    }

    #[test]
    fn parses_exclusive_caps_formats() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("exclusive_caps");

        fs::write(&path, "Y,N,N,N,N,N,N,N\n").unwrap();
        assert!(matches!(
            check_exclusive_caps_at(&path),
            ExclusiveCapsStatus::Enabled(_)
        ));

        fs::write(&path, "1\n").unwrap();
        assert!(matches!(
            check_exclusive_caps_at(&path),
            ExclusiveCapsStatus::Enabled(_)
        ));

        fs::write(&path, "N,N,N\n").unwrap();
        assert!(matches!(
            check_exclusive_caps_at(&path),
            ExclusiveCapsStatus::Disabled(_)
        ));

        fs::write(&path, "0\n").unwrap();
        assert!(matches!(
            check_exclusive_caps_at(&path),
            ExclusiveCapsStatus::Disabled(_)
        ));

        assert_eq!(
            check_exclusive_caps_at(&dir.path().join("missing")),
            ExclusiveCapsStatus::Missing
        );
    }

    #[test]
    fn checks_rw_access_on_files() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("video_mock");
        fs::write(&file, "").unwrap();
        assert!(check_rw_access(&file).is_ok());
        assert!(check_rw_access(&dir.path().join("does_not_exist")).is_err());
    }
}
