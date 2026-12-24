use std::collections::HashMap;
use std::fs;
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;

use futures_util::TryStreamExt;
use netlink_packet_core::NetlinkPayload;
use netlink_packet_route::RouteNetlinkMessage;
use netlink_packet_route::address::AddressAttribute;
use netlink_packet_route::link::LinkAttribute;
use netlink_sys::{AsyncSocket, SocketAddr};
use rtnetlink::constants::{RTMGRP_IPV4_IFADDR, RTMGRP_LINK};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

pub const GOPRO_USB_VENDOR_ID: &str = "2672";
const MAX_SYSFS_DEPTH: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetEvent {
    GoProAttached {
        ifindex: u32,
        ifname: String,
        host_ip: Ipv4Addr,
        camera_ip: Ipv4Addr,
    },
    InterfaceDetached {
        ifindex: u32,
        reason: String,
    },
}

/// Checks whether `host_ip` belongs to GoPro's USB RNDIS/CDC subnet range
/// (`172.20.0.0/16`–`172.29.0.0/16`) and derives the camera IP by replacing
/// the last octet with `.51`. Rejects `.51` itself.
pub fn derive_gopro_camera_ip(host_ip: Ipv4Addr) -> Option<Ipv4Addr> {
    let o = host_ip.octets();
    if o[0] == 172 && (20..=29).contains(&o[1]) && o[3] != 51 {
        Some(Ipv4Addr::new(o[0], o[1], o[2], 51))
    } else {
        None
    }
}

/// Walks parent directories starting from the canonicalized
/// `<sys_class_net_root>/<ifname>/device` path and verifies that the nearest
/// `idVendor` sysfs file equals `2672` (GoPro USB vendor ID).
pub fn is_gopro_usb_interface(sys_class_net_root: &Path, ifname: &str) -> bool {
    let device_link = sys_class_net_root.join(ifname).join("device");
    let Ok(canonical) = fs::canonicalize(&device_link) else {
        return false;
    };

    let mut current = Some(canonical.as_path());
    for _ in 0..MAX_SYSFS_DEPTH {
        let Some(dir) = current else {
            break;
        };

        if dir == Path::new("/sys/devices") || dir == Path::new("/sys") {
            break;
        }

        let vendor_path = dir.join("idVendor");
        if let Ok(content) = fs::read_to_string(&vendor_path) {
            return content.trim().eq_ignore_ascii_case(GOPRO_USB_VENDOR_ID);
        }

        current = dir.parent();
    }

    false
}

/// Requires both a valid GoPro IPv4 subnet and USB vendor ID `2672`.
pub fn validate_gopro_interface(
    sys_class_net_root: &Path,
    ifname: &str,
    host_ip: Ipv4Addr,
) -> Option<Ipv4Addr> {
    let camera_ip = derive_gopro_camera_ip(host_ip)?;
    if is_gopro_usb_interface(sys_class_net_root, ifname) {
        Some(camera_ip)
    } else {
        None
    }
}

fn extract_ipv4(attrs: &[AddressAttribute]) -> Option<Ipv4Addr> {
    let mut fallback = None;
    for attr in attrs {
        match attr {
            AddressAttribute::Local(IpAddr::V4(ip)) => return Some(*ip),
            AddressAttribute::Address(IpAddr::V4(ip)) => fallback = Some(*ip),
            _ => {}
        }
    }
    fallback
}

fn extract_label(attrs: &[AddressAttribute]) -> Option<String> {
    for attr in attrs {
        if let AddressAttribute::Label(label) = attr {
            return Some(label.clone());
        }
    }
    None
}

fn extract_link_name(attrs: &[LinkAttribute]) -> Option<String> {
    for attr in attrs {
        if let LinkAttribute::IfName(name) = attr {
            return Some(name.clone());
        }
    }
    None
}

/// Starts an event-driven `rtnetlink` monitor subscribed to `RTMGRP_IPV4_IFADDR`
/// and `RTMGRP_LINK`. Performs a one-shot initial snapshot of existing links and
/// addresses so an already-attached GoPro is detected immediately on startup.
pub fn spawn_netlink_monitor(
    tx: mpsc::Sender<NetEvent>,
    cancel: CancellationToken,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let (mut connection, handle, mut messages) = rtnetlink::new_connection()?;

    let groups = RTMGRP_IPV4_IFADDR | RTMGRP_LINK;
    let addr = SocketAddr::new(0, groups);
    connection.socket_mut().socket_mut().bind(&addr)?;

    let conn_cancel = cancel.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = conn_cancel.cancelled() => {
                debug!("rtnetlink connection task cancelled");
            }
            _ = connection => {
                warn!("rtnetlink connection task terminated unexpectedly");
            }
        }
    });

    tokio::spawn(async move {
        let mut ifindex_to_name: HashMap<u32, String> = HashMap::new();

        // One-shot link snapshot to populate ifindex -> ifname mapping.
        let mut links = handle.link().get().execute();
        while let Some(link) = match links.try_next().await {
            Ok(item) => item,
            Err(err) => {
                warn!(error = %err, "Failed during initial rtnetlink link snapshot");
                None
            }
        } {
            if let Some(name) = extract_link_name(&link.attributes) {
                ifindex_to_name.insert(link.header.index, name);
            }
        }

        // One-shot address snapshot to detect an already-connected GoPro at startup.
        let mut addrs = handle.address().get().execute();
        while let Some(addr_msg) = match addrs.try_next().await {
            Ok(item) => item,
            Err(err) => {
                warn!(error = %err, "Failed during initial rtnetlink address snapshot");
                None
            }
        } {
            let Some(host_ip) = extract_ipv4(&addr_msg.attributes) else {
                continue;
            };
            let ifindex = addr_msg.header.index;
            let Some(ifname) = ifindex_to_name
                .get(&ifindex)
                .cloned()
                .or_else(|| extract_label(&addr_msg.attributes))
            else {
                continue;
            };

            if let Some(camera_ip) =
                validate_gopro_interface(Path::new("/sys/class/net"), &ifname, host_ip)
            {
                info!(ifindex, %ifname, %host_ip, %camera_ip, "Detected GoPro interface on startup");
                let _ = tx
                    .send(NetEvent::GoProAttached {
                        ifindex,
                        ifname,
                        host_ip,
                        camera_ip,
                    })
                    .await;
            }
        }

        // Multicast event loop.
        loop {
            let item = tokio::select! {
                _ = cancel.cancelled() => {
                    debug!("rtnetlink monitor cancelled");
                    break;
                }
                msg = futures_util::StreamExt::next(&mut messages) => msg,
            };

            let Some((message, _)) = item else {
                warn!("rtnetlink message stream closed");
                break;
            };

            let NetlinkPayload::InnerMessage(inner) = message.payload else {
                continue;
            };

            match inner {
                RouteNetlinkMessage::NewLink(link) => {
                    if let Some(name) = extract_link_name(&link.attributes) {
                        ifindex_to_name.insert(link.header.index, name);
                    }
                }
                RouteNetlinkMessage::DelLink(link) => {
                    let ifindex = link.header.index;
                    let removed = ifindex_to_name.remove(&ifindex);
                    debug!(ifindex, ?removed, "RTM_DELLINK received");
                    let _ = tx
                        .send(NetEvent::InterfaceDetached {
                            ifindex,
                            reason: "RTM_DELLINK".to_string(),
                        })
                        .await;
                }
                RouteNetlinkMessage::NewAddress(addr_msg) => {
                    let Some(host_ip) = extract_ipv4(&addr_msg.attributes) else {
                        continue;
                    };
                    let ifindex = addr_msg.header.index;
                    let ifname = match ifindex_to_name
                        .get(&ifindex)
                        .cloned()
                        .or_else(|| extract_label(&addr_msg.attributes))
                    {
                        Some(name) => name,
                        None => match lookup_ifname(&handle, ifindex).await {
                            Some(name) => {
                                ifindex_to_name.insert(ifindex, name.clone());
                                name
                            }
                            None => {
                                debug!(ifindex, %host_ip, "Could not resolve ifname for RTM_NEWADDR");
                                continue;
                            }
                        },
                    };

                    if let Some(camera_ip) =
                        validate_gopro_interface(Path::new("/sys/class/net"), &ifname, host_ip)
                    {
                        info!(ifindex, %ifname, %host_ip, %camera_ip, "Detected GoPro interface via rtnetlink");
                        let _ = tx
                            .send(NetEvent::GoProAttached {
                                ifindex,
                                ifname,
                                host_ip,
                                camera_ip,
                            })
                            .await;
                    } else {
                        debug!(ifindex, %ifname, %host_ip, "Ignoring non-GoPro IPv4 interface");
                    }
                }
                RouteNetlinkMessage::DelAddress(addr_msg)
                    if extract_ipv4(&addr_msg.attributes).is_some() =>
                {
                    let ifindex = addr_msg.header.index;
                    debug!(ifindex, "RTM_DELADDR received for IPv4");
                    let _ = tx
                        .send(NetEvent::InterfaceDetached {
                            ifindex,
                            reason: "RTM_DELADDR".to_string(),
                        })
                        .await;
                }
                _ => {}
            }
        }
    });

    Ok(())
}

async fn lookup_ifname(handle: &rtnetlink::Handle, ifindex: u32) -> Option<String> {
    let mut links = handle.link().get().match_index(ifindex).execute();
    if let Ok(Some(link)) = links.try_next().await {
        return extract_link_name(&link.attributes);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use tempfile::TempDir;

    fn setup_mock_usb_net(
        dir: &TempDir,
        ifname: &str,
        usb_vendor: Option<&str>,
    ) -> std::path::PathBuf {
        let sys_class_net = dir.path().join("sys/class/net");
        let if_dir = sys_class_net.join(ifname);
        fs::create_dir_all(&if_dir).unwrap();

        let usb_dev_dir = dir.path().join("sys/devices/pci0/usb1/1-2");
        let usb_intf_dir = usb_dev_dir.join("1-2:1.0");
        fs::create_dir_all(&usb_intf_dir).unwrap();

        if let Some(vendor) = usb_vendor {
            fs::write(usb_dev_dir.join("idVendor"), format!("{vendor}\n")).unwrap();
        }

        symlink(&usb_intf_dir, if_dir.join("device")).unwrap();
        sys_class_net
    }

    #[test]
    fn derives_camera_ip_for_gopro_subnets() {
        assert_eq!(
            derive_gopro_camera_ip(Ipv4Addr::new(172, 20, 145, 50)),
            Some(Ipv4Addr::new(172, 20, 145, 51))
        );
        assert_eq!(
            derive_gopro_camera_ip(Ipv4Addr::new(172, 25, 123, 52)),
            Some(Ipv4Addr::new(172, 25, 123, 51))
        );
        assert_eq!(
            derive_gopro_camera_ip(Ipv4Addr::new(172, 29, 0, 2)),
            Some(Ipv4Addr::new(172, 29, 0, 51))
        );
    }

    #[test]
    fn rejects_non_gopro_subnets_and_camera_self_ip() {
        assert_eq!(derive_gopro_camera_ip(Ipv4Addr::new(172, 19, 1, 50)), None);
        assert_eq!(derive_gopro_camera_ip(Ipv4Addr::new(172, 30, 1, 50)), None);
        assert_eq!(derive_gopro_camera_ip(Ipv4Addr::new(192, 168, 1, 10)), None);
        assert_eq!(
            derive_gopro_camera_ip(Ipv4Addr::new(172, 25, 123, 51)),
            None
        );
    }

    #[test]
    fn validates_gopro_vendor_by_walking_parent_dirs() {
        let dir = TempDir::new().unwrap();
        let sys_class_net = setup_mock_usb_net(&dir, "usb0", Some("2672"));
        assert!(is_gopro_usb_interface(&sys_class_net, "usb0"));
        assert_eq!(
            validate_gopro_interface(&sys_class_net, "usb0", Ipv4Addr::new(172, 24, 100, 50)),
            Some(Ipv4Addr::new(172, 24, 100, 51))
        );
    }

    #[test]
    fn rejects_non_gopro_vendor_even_in_gopro_subnet() {
        let dir = TempDir::new().unwrap();
        let sys_class_net = setup_mock_usb_net(&dir, "usb0", Some("0bda"));
        assert!(!is_gopro_usb_interface(&sys_class_net, "usb0"));
        assert_eq!(
            validate_gopro_interface(&sys_class_net, "usb0", Ipv4Addr::new(172, 24, 100, 50)),
            None
        );
    }

    #[test]
    fn stops_at_nearest_id_vendor_so_parent_cannot_spoof() {
        let dir = TempDir::new().unwrap();
        let sys_class_net = dir.path().join("sys/class/net");
        let if_dir = sys_class_net.join("eth1");
        fs::create_dir_all(&if_dir).unwrap();

        let hub_dir = dir.path().join("sys/devices/pci0/usb1");
        let dev_dir = hub_dir.join("1-3");
        let intf_dir = dev_dir.join("1-3:1.0");
        fs::create_dir_all(&intf_dir).unwrap();
        fs::write(hub_dir.join("idVendor"), "2672\n").unwrap();
        fs::write(dev_dir.join("idVendor"), "1234\n").unwrap();
        symlink(&intf_dir, if_dir.join("device")).unwrap();

        assert!(!is_gopro_usb_interface(&sys_class_net, "eth1"));
    }

    #[test]
    fn rejects_missing_device_or_id_vendor() {
        let dir = TempDir::new().unwrap();
        let sys_class_net = setup_mock_usb_net(&dir, "usb0", None);
        assert!(!is_gopro_usb_interface(&sys_class_net, "usb0"));
        assert!(!is_gopro_usb_interface(&sys_class_net, "nonexistent"));
    }
}
