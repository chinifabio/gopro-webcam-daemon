# gopro-webcam-daemon

Event-driven Linux userspace daemon (Rust, `tokio`, `rtnetlink`) that detects a GoPro connected via USB, starts its local HTTP webcam stream (1080p, wide, MPEG-TS over UDP), and pipes it to a `v4l2loopback` virtual camera via `ffmpeg`.

## Manual System Prerequisites

This daemon runs strictly in userspace (`systemd --user`, no root, no `CAP_NET_ADMIN`) and does **not** configure kernel modules, permissions, or networking. Prepare the host once:

1. **Install `ffmpeg`**, `just`, and a Rust toolchain (`cargo`).
2. **Load `v4l2loopback` with `exclusive_caps=1`** (required by Chromium/Firefox/WebRTC):
   ```bash
   sudo modprobe v4l2loopback exclusive_caps=1 card_label="GoPro Webcam"
   ```
   To persist across reboots, configure `/etc/modules-load.d/v4l2loopback.conf` and `/etc/modprobe.d/v4l2loopback.conf`.
3. **Grant read/write access to the loopback device** (add your user to the `video` group, then re-login):
   ```bash
   sudo usermod -aG video "$USER"
   ```
4. **Configure NetworkManager** so the GoPro USB interface uses DHCP and never becomes the default route (`never-default`):
   ```bash
   nmcli connection modify "<gopro-connection-name>" ipv4.never-default yes
   ```
   The daemon matches interfaces that both have an IPv4 address in `172.20.0.0/16`–`172.29.0.0/16` (deriving `.51` as the camera IP) and USB `idVendor` `2672` in sysfs.

## Usage

```bash
just check      # Verify cargo, ffmpeg, systemd --user, v4l2loopback, exclusive_caps, rw access
just build      # Build release binary
just install    # Run check, build, install binary/unit/default config, enable & start service
just restart    # Restart service (required after editing config.toml)
just status     # Show service status
just logs       # Follow journalctl --user logs
just uninstall  # Stop/disable service and remove binary and unit file (keeps config.toml)
```

## Configuration (`config.toml`)

The daemon reads configuration once at startup from `~/.config/gopro-webcam-daemon/config.toml` (or `$XDG_CONFIG_HOME/gopro-webcam-daemon/config.toml`). You can override the file path with `GOPRO_CONFIG=/path/to/config.toml`.

`just install` creates this file from [config.example.toml](config.example.toml) if it does not exist yet (and preserves existing edits on reinstall). After editing the file, run:

```bash
just restart
```

Precedence: **built-in defaults** → **`config.toml`** → **environment variables**.

### `[gopro]` options
| Key | Default | Values |
| --- | --- | --- |
| `strategy` | `"auto"` | `"auto"`, `"hero8"`, `"hero9"`, `"hero10"`, `"hero11"`, `"hero12"`, `"hero13"`, `"open_gopro"` |
| `resolution` | `"1080p"` | `"480p"`, `"720p"`, `"1080p"`, or raw Open GoPro enum code (`4`, `7`, `12`) |
| `fov` | `"wide"` | `"wide"`, `"narrow"`, `"superview"`, `"linear"`, or raw enum code |
| `protocol` | `"TS"` | `"TS"` or `"RTSP"` |
| `udp_port` | `8554` | UDP port (`> 0`) |
| `keepalive_secs` | `5` | Interval between keep-alive requests (`> 0`) |

When `strategy = "auto"`, the daemon queries `/gopro/camera/info` (falling back to `/gp/gpControl/info`) and selects a model-specific command strategy:
- **HERO8 (`hero8`)**: legacy `/gp/gpWebcam/SETTINGS` + `/gp/gpWebcam/START` + `/gp/gpWebcam/STATUS` keep-alive.
- **HERO9 (`hero9`)**: sets Open GoPro setting `43` (Webcam Digital Lenses) before start, runs `/gopro/webcam/start`, then applies `/gp/gpWebcam/SETTINGS?fov=...` (GoPro Connect FOV codes) after start.
- **HERO10 / HERO11 (`hero10_11`)**: sets setting `43` before `/gopro/webcam/start`.
- **HERO12 / HERO13 / unknown (`open_gopro_v2`)**: standard Open GoPro v2 `/gopro/webcam/start`.

### `[video]` options
| Key | Default | Values |
| --- | --- | --- |
| `device` | auto-detect via sysfs | Explicit `/dev/video*` path |
| `pixel_format` | `"yuv420p"` | Output pixel format passed to `ffmpeg` |
| `scale` | unset | Resize filter in `"WxH"` format (e.g. `"1280x720"`) |
| `fps` | unset | Output frame rate limit (e.g. `30`) |
| `hflip` | `false` | Horizontal flip |
| `vflip` | `false` | Vertical flip |
| `extra_vf` | unset | Additional `ffmpeg` `-vf` filter expression appended after built-in filters |

### Environment Variable Overrides

| Variable | Overrides |
| --- | --- |
| `GOPRO_CONFIG` | Path to TOML config file (fails fast if missing/invalid) |
| `GOPRO_STRATEGY` | `gopro.strategy` |
| `GOPRO_VIDEO_DEVICE` | `video.device` |
| `GOPRO_RES` | `gopro.resolution` |
| `GOPRO_FOV` | `gopro.fov` |
| `GOPRO_PROTOCOL` | `gopro.protocol` |
| `GOPRO_UDP_PORT` | `gopro.udp_port` |
| `GOPRO_PIX_FMT` | `video.pixel_format` |
| `GOPRO_KEEPALIVE_SECS` | `gopro.keepalive_secs` |
| `RUST_LOG` | `tracing` log level filter (writes to stderr / `journalctl`) |
