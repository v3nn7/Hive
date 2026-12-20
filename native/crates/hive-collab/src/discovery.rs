// SPDX-License-Identifier: MPL-2.0
//! Zero-cloud LAN discovery using mDNS-SD (`_hive-collab._udp.local.`).

use std::net::{IpAddr, SocketAddr};

use anyhow::{Context, Result};
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use tokio::sync::mpsc::UnboundedSender;

/// mDNS service type advertised by Hive LAN collaboration hosts.
pub const SERVICE_TYPE: &str = "_hive-collab._udp.local.";

/// A discovered Hive host on the local network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredHost {
    pub instance_name: String,
    pub workspace_name: String,
    pub addr: SocketAddr,
    pub cert_fingerprint: String,
}

/// Active mDNS advertisement handle (stops advertising when dropped).
pub struct DiscoveryAdvertiser {
    daemon: ServiceDaemon,
    fullname: String,
}

impl DiscoveryAdvertiser {
    /// Registers a Hive collaboration host on the LAN via mDNS-SD.
    pub fn start(
        instance_name: &str,
        workspace_name: &str,
        port: u16,
        cert_fingerprint: &str,
    ) -> Result<Self> {
        let daemon = ServiceDaemon::new().context("failed to start mDNS daemon")?;
        let host_label = format!("{}.local.", sanitize_label(instance_name));
        let properties = [
            ("workspace", workspace_name),
            ("fp", cert_fingerprint),
            ("v", "1"),
        ];
        let info = ServiceInfo::new(
            SERVICE_TYPE,
            instance_name,
            &host_label,
            "",
            port,
            &properties[..],
        )
        .context("failed to build mDNS ServiceInfo")?;
        let fullname = info.get_fullname().to_string();
        daemon
            .register(info)
            .context("failed to register mDNS service")?;
        Ok(Self { daemon, fullname })
    }

    /// Explicitly stops advertising this host on the LAN.
    pub fn stop(self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

impl Drop for DiscoveryAdvertiser {
    fn drop(&mut self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

/// Starts browsing for `_hive-collab._udp.local.` hosts on a background thread.
pub fn spawn_browser(tx: UnboundedSender<DiscoveredHost>) -> Result<()> {
    let daemon = ServiceDaemon::new().context("failed to start mDNS browser daemon")?;
    let rx = daemon
        .browse(SERVICE_TYPE)
        .context("failed to browse Hive mDNS services")?;
    std::thread::Builder::new()
        .name("hive-collab-mdns".to_string())
        .spawn(move || {
            let _keep_alive = daemon;
            while let Ok(event) = rx.recv() {
                if let ServiceEvent::ServiceResolved(info) = event {
                    let Some(ip) = info
                        .get_addresses()
                        .iter()
                        .copied()
                        .find(IpAddr::is_ipv4)
                        .or_else(|| info.get_addresses().iter().copied().next())
                    else {
                        continue;
                    };
                    let workspace_name = info
                        .get_property_val_str("workspace")
                        .unwrap_or("Hive Workspace")
                        .to_string();
                    let cert_fingerprint = info
                        .get_property_val_str("fp")
                        .unwrap_or("")
                        .to_string();
                    let host = DiscoveredHost {
                        instance_name: info.get_fullname().to_string(),
                        workspace_name,
                        addr: SocketAddr::new(ip, info.get_port()),
                        cert_fingerprint,
                    };
                    if tx.send(host).is_err() {
                        break;
                    }
                }
            }
        })
        .context("failed to spawn mDNS browser thread")?;
    Ok(())
}

fn sanitize_label(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() {
        "hive-host".to_string()
    } else {
        trimmed.to_string()
    }
}
