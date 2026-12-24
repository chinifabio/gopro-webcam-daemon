set shell := ["bash", "-euo", "pipefail", "-c"]

service_name := "gopro-webcam-daemon.service"
bin_dir := env("HOME") / ".local/bin"
unit_dir := env("HOME") / ".config/systemd/user"
config_dir := env("HOME") / ".config/gopro-webcam-daemon"
bin_path := bin_dir / "gopro-webcam-daemon"
unit_path := unit_dir / service_name
config_path := config_dir / "config.toml"

# Verify prerequisites without modifying system state
check:
    #!/usr/bin/env bash
    set -euo pipefail
    errors=0

    if command -v cargo >/dev/null 2>&1; then
        echo "[ok] cargo: $(command -v cargo)"
    else
        echo "[err] cargo not found. Install the Rust toolchain (e.g. via rustup) and ensure ~/.cargo/bin is in PATH." >&2
        errors=1
    fi

    if command -v ffmpeg >/dev/null 2>&1; then
        echo "[ok] ffmpeg: $(command -v ffmpeg)"
    else
        echo "[err] ffmpeg not found. Install ffmpeg using your distribution's package manager." >&2
        errors=1
    fi

    if command -v systemctl >/dev/null 2>&1; then
        state="$(systemctl --user is-system-running 2>&1 || true)"
        if [[ "$state" == "running" || "$state" == "degraded" ]]; then
            echo "[ok] systemd --user: $state"
        else
            echo "[err] systemd --user bus is unreachable or not active (state: ${state:-unknown}). Ensure you are in a logged-in systemd user session (XDG_RUNTIME_DIR/DBUS_SESSION_BUS_ADDRESS)." >&2
            errors=1
        fi
    else
        echo "[err] systemctl not found. This service requires systemd --user." >&2
        errors=1
    fi

    if [[ -d /sys/module/v4l2loopback ]]; then
        echo "[ok] v4l2loopback module loaded"
        caps_file=/sys/module/v4l2loopback/parameters/exclusive_caps
        if [[ -r "$caps_file" ]]; then
            caps_val="$(tr -d '\n' < "$caps_file")"
            if [[ "$caps_val" =~ (^|,)[Yy1](,|$) ]]; then
                echo "[ok] exclusive_caps: $caps_val"
            else
                echo "[warn] v4l2loopback exclusive_caps is '$caps_val' (not enabled). Browsers/WebRTC may ignore the virtual camera; reload v4l2loopback with exclusive_caps=1." >&2
            fi
        else
            echo "[warn] Could not read $caps_file; verify v4l2loopback is configured with exclusive_caps=1." >&2
        fi
    else
        echo "[err] v4l2loopback kernel module is not loaded (/sys/module/v4l2loopback missing). Load it with exclusive_caps=1 (see README.md)." >&2
        errors=1
    fi

    found_any=0
    found_rw=0
    for node in /sys/class/video4linux/video*; do
        [[ -e "$node" ]] || continue
        name_file="$node/name"
        [[ -r "$name_file" ]] || continue
        label="$(tr -d '\n' < "$name_file")"
        label_lc="${label,,}"
        resolved="$(readlink -f "$node" 2>/dev/null || true)"
        if [[ "$label_lc" == *gopro* || "$label_lc" == *loopback* || "$label_lc" == *"dummy video device"* || "$resolved" == */devices/virtual/video4linux/* ]]; then
            dev="/dev/$(basename "$node")"
            found_any=1
            if [[ -r "$dev" && -w "$dev" ]]; then
                echo "[ok] loopback device rw: $dev ($label)"
                found_rw=1
            else
                echo "[warn] loopback device not rw: $dev ($label)" >&2
            fi
        fi
    done

    if [[ "$found_rw" -eq 0 ]]; then
        if [[ "$found_any" -eq 1 ]]; then
            echo "[err] Found v4l2loopback device(s), but none are readable/writable by $(id -un). Add your user to the 'video' group (or check ACL/permissions) and re-login." >&2
        else
            echo "[err] No v4l2loopback device node found under /sys/class/video4linux/. Ensure v4l2loopback is loaded and creates a video device." >&2
        fi
        errors=1
    fi

    exit "$errors"

# Build release binary
build:
    cargo build --release

# Verify prerequisites, build, install binary, unit and default config, and start/restart service
install: check build
    #!/usr/bin/env bash
    set -euo pipefail
    mkdir -p "{{bin_dir}}" "{{unit_dir}}" "{{config_dir}}"
    install -m 0755 target/release/gopro-webcam-daemon "{{bin_path}}"
    install -m 0644 systemd/{{service_name}} "{{unit_path}}"

    if [[ ! -f "{{config_path}}" ]]; then
        install -m 0644 config.example.toml "{{config_path}}"
        echo "[ok] Created default config at {{config_path}}"
    else
        echo "[ok] Preserved existing config at {{config_path}}"
    fi

    case ":${PATH}:" in
        *":{{bin_dir}}:"*) ;;
        *) echo "[warn] {{bin_dir}} is not in PATH. Add it to your shell profile if you want to run gopro-webcam-daemon directly." >&2 ;;
    esac

    systemctl --user daemon-reload
    systemctl --user enable {{service_name}}
    systemctl --user restart {{service_name}}
    systemctl --user status {{service_name}} --no-pager

# Restart the systemd --user service (e.g. after editing config.toml)
restart:
    systemctl --user restart {{service_name}}
    systemctl --user status {{service_name}} --no-pager

# Stop, disable, and remove the user service and binary (keeps config.toml)
uninstall:
    #!/usr/bin/env bash
    set -euo pipefail
    systemctl --user disable --now {{service_name}} 2>/dev/null || true
    rm -f "{{unit_path}}" "{{bin_path}}"
    systemctl --user daemon-reload
    echo "Uninstalled {{service_name}} and {{bin_path}}"
    if [[ -f "{{config_path}}" ]]; then
        echo "Note: kept configuration file at {{config_path}}"
    fi

# Show systemd --user service status
status:
    systemctl --user status {{service_name}} --no-pager

# Tail service logs from journald
logs:
    journalctl --user -u {{service_name}} -f
