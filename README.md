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
just install    # Run check, build, install to ~/.local/bin, enable systemd --user unit
just status     # Show service status
just logs       # Follow journalctl --user logs
just uninstall  # Stop/disable service and remove installed binary and unit file
```

## Optional Environment Overrides

No config file is used. MVP defaults are `1080p` (`res=12`), `wide` (`fov=0`), `TS` over UDP port `8554`, and `yuv420p`:

| Variable | Default | Description |
| --- | --- | --- |
| `GOPRO_VIDEO_DEVICE` | auto-detect via sysfs | Override target `/dev/video*` device |
| `GOPRO_RES` | `12` | Open GoPro webcam resolution enum (`12` = 1080p) |
| `GOPRO_FOV` | `0` | Open GoPro webcam FOV enum (`0` = wide) |
| `GOPRO_PROTOCOL` | `TS` | Open GoPro webcam protocol (`TS` or `RTSP`) |
| `GOPRO_UDP_PORT` | `8554` | UDP port for the MPEG-TS stream |
| `GOPRO_PIX_FMT` | `yuv420p` | Output pixel format passed to `ffmpeg` |
| `GOPRO_KEEPALIVE_SECS` | `5` | Interval between `/gopro/camera/keep_alive` requests |
| `RUST_LOG` | `info` | `tracing` log level filter (writes to stderr / `journalctl`) |
