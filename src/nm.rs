//! NetworkManager over D-Bus: the network devices, the Wi-Fi networks in
//! range, and a short test of a profile that is never saved.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::{Duration, Instant};

use zbus::blocking::{Connection, Proxy};
use zbus::proxy::CacheProperties;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

use crate::error::{Error, Result};
use crate::model::network::{Found, Iface, IfaceKind, Security, WifiNet};
use crate::secret::Secret;

const DEST: &str = "org.freedesktop.NetworkManager";
const ROOT: &str = "/org/freedesktop/NetworkManager";
const SETTINGS: &str = "/org/freedesktop/NetworkManager/Settings";

const KEY_MGMT_PSK: u32 = 0x100;
const KEY_MGMT_802_1X: u32 = 0x200;
const KEY_MGMT_SAE: u32 = 0x400;
const KEY_MGMT_OWE: u32 = 0x800;
const AP_PRIVACY: u32 = 0x1;

fn bus_err(e: zbus::Error) -> Error {
    Error::Probe(format!("NetworkManager could not be asked: {e}"))
}

fn proxy<'a>(
    conn: &Connection,
    path: impl TryInto<ObjectPath<'a>, Error = zbus::zvariant::Error>,
    iface: &'a str,
) -> Result<Proxy<'a>> {
    let path: ObjectPath<'a> = path.try_into().map_err(|e| bus_err(e.into()))?;
    zbus::blocking::proxy::Builder::new(conn)
        .destination(DEST)
        .and_then(|b| b.path(path))
        .and_then(|b| b.interface(iface))
        .map(|b| b.cache_properties(CacheProperties::No))
        .and_then(|b| b.build())
        .map_err(bus_err)
}

fn system() -> Result<Connection> {
    Connection::system().map_err(|e| Error::Probe(format!("The system bus is not available: {e}")))
}

/// The first IPv4 address of an IP configuration, if any.
fn first_address(conn: &Connection, ip4: &OwnedObjectPath) -> Option<String> {
    if ip4.as_str() == "/" {
        return None;
    }
    let p = proxy(
        conn,
        ip4.as_str(),
        "org.freedesktop.NetworkManager.IP4Config",
    )
    .ok()?;
    let data: Vec<HashMap<String, OwnedValue>> = p.get_property("AddressData").ok()?;
    data.first()
        .and_then(|m| m.get("address"))
        .and_then(|v| String::try_from(v.clone()).ok())
}

/// The devices NetworkManager manages, and the Wi-Fi networks in range.
pub fn scan(rescan: bool) -> Result<Found> {
    let conn = system()?;
    let nm = proxy(&conn, ROOT, DEST)?;
    let devices: Vec<OwnedObjectPath> = nm.call("GetDevices", &()).map_err(bus_err)?;
    let mut found = Found::default();
    for path in devices {
        let Ok(dev) = proxy(
            &conn,
            path.as_str(),
            "org.freedesktop.NetworkManager.Device",
        ) else {
            continue;
        };
        let kind = match dev.get_property::<u32>("DeviceType") {
            Ok(1) => IfaceKind::Ethernet,
            Ok(2) => IfaceKind::Wifi,
            _ => continue,
        };
        let name: String = dev.get_property("Interface").unwrap_or_default();
        let driver: String = dev.get_property("Driver").unwrap_or_default();
        let state: u32 = dev.get_property("State").unwrap_or_default();
        let ip4: OwnedObjectPath = dev
            .get_property("Ip4Config")
            .unwrap_or_else(|_| OwnedObjectPath::default());
        let addr = first_address(&conn, &ip4);
        let mut hw = if driver.is_empty() {
            "driver unknown".to_string()
        } else {
            format!("driver {driver}")
        };
        if kind == IfaceKind::Ethernet
            && let Ok(w) = proxy(
                &conn,
                path.as_str(),
                "org.freedesktop.NetworkManager.Device.Wired",
            )
            && let Ok(speed) = w.get_property::<u32>("Speed")
            && speed > 0
        {
            hw.push_str(&format!(" · {speed} Mb/s"));
        }
        let connected = state == 100;
        let state_text = match (state, kind, &addr) {
            (100, _, Some(a)) => format!("Connected · {a}"),
            (100, _, None) => "Connected".to_string(),
            (20, IfaceKind::Ethernet, _) => "No cable".to_string(),
            (10, _, _) => "Not managed".to_string(),
            (20, _, _) => "Switched off".to_string(),
            (40..=90, _, _) => "Connecting".to_string(),
            _ => "Ready · not connected".to_string(),
        };
        if kind == IfaceKind::Wifi {
            found.nets.extend(wifi_networks(&conn, &path, rescan));
        }
        found.ifaces.push(Iface {
            dev: name,
            kind,
            hw,
            state: state_text,
            connected,
        });
    }
    found
        .nets
        .sort_by(|a, b| b.strength.cmp(&a.strength).then(a.ssid.cmp(&b.ssid)));
    Ok(found)
}

fn wifi_networks(conn: &Connection, dev: &OwnedObjectPath, rescan: bool) -> Vec<WifiNet> {
    let Ok(wl) = proxy(
        conn,
        dev.as_str(),
        "org.freedesktop.NetworkManager.Device.Wireless",
    ) else {
        return Vec::new();
    };
    if rescan {
        let before: i64 = wl.get_property("LastScan").unwrap_or_default();
        let opts: HashMap<&str, Value<'_>> = HashMap::new();
        if wl.call::<_, _, ()>("RequestScan", &(opts,)).is_ok() {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(8) {
                std::thread::sleep(Duration::from_millis(300));
                if wl.get_property::<i64>("LastScan").unwrap_or_default() != before {
                    break;
                }
            }
        }
    }
    let aps: Vec<OwnedObjectPath> = wl.call("GetAllAccessPoints", &()).unwrap_or_default();
    let mut best: BTreeMap<String, WifiNet> = BTreeMap::new();
    for ap in aps {
        let Ok(p) = proxy(
            conn,
            ap.as_str(),
            "org.freedesktop.NetworkManager.AccessPoint",
        ) else {
            continue;
        };
        let ssid: Vec<u8> = p.get_property("Ssid").unwrap_or_default();
        if ssid.is_empty() {
            continue;
        }
        let ssid = String::from_utf8_lossy(&ssid).to_string();
        let flags: u32 = p.get_property("Flags").unwrap_or_default();
        let wpa: u32 = p.get_property("WpaFlags").unwrap_or_default();
        let rsn: u32 = p.get_property("RsnFlags").unwrap_or_default();
        let net = WifiNet {
            ssid: ssid.clone(),
            strength: p.get_property("Strength").unwrap_or_default(),
            freq_mhz: p.get_property("Frequency").unwrap_or_default(),
            security: security(flags, wpa, rsn),
        };
        let keep = best.get(&ssid).is_none_or(|b| b.strength < net.strength);
        if keep {
            best.insert(ssid, net);
        }
    }
    best.into_values().collect()
}

/// The security of an access point from its flags.
pub fn security(flags: u32, wpa: u32, rsn: u32) -> Security {
    let all = wpa | rsn;
    if all & KEY_MGMT_802_1X != 0 {
        Security::Eap
    } else if all & KEY_MGMT_PSK != 0 {
        // A network that offers WPA2 and WPA3 also takes a WPA2 profile.
        Security::Wpa2
    } else if all & KEY_MGMT_SAE != 0 {
        Security::Wpa3
    } else if all & KEY_MGMT_OWE != 0 || flags & AP_PRIVACY != 0 {
        Security::Unsupported
    } else {
        Security::Open
    }
}

/// Loads a volatile profile, activates it, reports what it reached, then
/// removes it again: nothing is saved.
pub fn try_profile(path: &Path, profile: &Secret, device: Option<&str>) -> Result<String> {
    let uuid = profile
        .expose()
        .lines()
        .find_map(|l| l.strip_prefix("uuid="))
        .map(str::to_string)
        .ok_or_else(|| Error::Bug("the test profile has no UUID".into()))?;
    write_private(path, profile)?;
    let result = activate(path, &uuid, device);
    let _ = std::fs::remove_file(path);
    result
}

fn write_private(path: &Path, s: &Secret) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut f| f.write_all(s.expose().as_bytes()))
        .map_err(|e| Error::io(path, &e))
}

fn activate(path: &Path, uuid: &str, device: Option<&str>) -> Result<String> {
    let conn = system()?;
    let nm = proxy(&conn, ROOT, DEST)?;
    let settings = proxy(&conn, SETTINGS, "org.freedesktop.NetworkManager.Settings")?;
    let (_, failures): (bool, Vec<String>) = settings
        .call("LoadConnections", &(vec![path.display().to_string()],))
        .map_err(bus_err)?;
    if !failures.is_empty() {
        return Err(Error::Check(
            "NetworkManager did not accept the profile.".into(),
        ));
    }
    let profile: OwnedObjectPath = settings
        .call("GetConnectionByUuid", &(uuid,))
        .map_err(bus_err)?;
    let dev: OwnedObjectPath = match device {
        Some(d) => nm.call("GetDeviceByIpIface", &(d,)).map_err(bus_err)?,
        None => OwnedObjectPath::try_from("/").map_err(|e| bus_err(e.into()))?,
    };
    let specific = OwnedObjectPath::try_from("/").map_err(|e| bus_err(e.into()))?;
    let active: std::result::Result<OwnedObjectPath, _> =
        nm.call("ActivateConnection", &(&profile, &dev, &specific));
    let outcome = match active {
        Err(e) => Err(Error::Check(format!("The connection did not start: {e}"))),
        Ok(active) => {
            let r = wait_activated(&conn, &active, &nm);
            let _ = nm.call::<_, _, ()>("DeactivateConnection", &(&active,));
            r
        }
    };
    if let Ok(c) = proxy(
        &conn,
        profile.as_str(),
        "org.freedesktop.NetworkManager.Settings.Connection",
    ) {
        let _ = c.call::<_, _, ()>("Delete", &());
    }
    outcome
}

fn wait_activated(conn: &Connection, active: &OwnedObjectPath, nm: &Proxy<'_>) -> Result<String> {
    let ac = proxy(
        conn,
        active.as_str(),
        "org.freedesktop.NetworkManager.Connection.Active",
    )?;
    let start = Instant::now();
    loop {
        match ac.get_property::<u32>("State") {
            Ok(2) => break,
            Ok(3 | 4) | Err(_) => {
                return Err(Error::Check(
                    "The connection did not come up: check the password and that the network is in range."
                        .into(),
                ));
            }
            _ if start.elapsed() > Duration::from_secs(40) => {
                return Err(Error::Check(
                    "The connection did not come up within 40 seconds.".into(),
                ));
            }
            _ => std::thread::sleep(Duration::from_millis(400)),
        }
    }
    let ip4: OwnedObjectPath = ac
        .get_property("Ip4Config")
        .unwrap_or_else(|_| OwnedObjectPath::default());
    let addr = first_address(conn, &ip4);
    let full = nm
        .call::<_, _, u32>("CheckConnectivity", &())
        .is_ok_and(|c| c == 4);
    let mut msg = "Connected".to_string();
    if let Some(a) = addr {
        msg.push_str(&format!(" · {a}"));
    }
    msg.push_str(if full {
        " · internet reachable."
    } else {
        " · the internet was not reached."
    });
    Ok(msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_point_flags_name_the_security() {
        assert_eq!(security(0, 0, 0), Security::Open);
        assert_eq!(security(1, 0, 0), Security::Unsupported);
        assert_eq!(security(1, 0, KEY_MGMT_PSK), Security::Wpa2);
        assert_eq!(security(1, 0, KEY_MGMT_PSK | KEY_MGMT_SAE), Security::Wpa2);
        assert_eq!(security(1, 0, KEY_MGMT_SAE), Security::Wpa3);
        assert_eq!(security(1, KEY_MGMT_802_1X, KEY_MGMT_802_1X), Security::Eap);
    }
}
