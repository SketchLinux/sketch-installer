//! Sheet 4: Wi-Fi, the wired port, and a WireGuard tunnel. Nothing here is
//! needed to install; the profiles are saved for the installed system.

use std::net::{IpAddr, Ipv4Addr};

use crate::model::Msg;
use crate::secret::Secret;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IfaceKind {
    Ethernet,
    Wifi,
}

/// A network device NetworkManager manages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Iface {
    pub dev: String,
    pub kind: IfaceKind,
    /// The driver or the product, as NetworkManager reports it.
    pub hw: String,
    pub state: String,
    pub connected: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    Open,
    Wpa2,
    Wpa3,
    Eap,
    /// WEP and other methods the installer does not set up.
    Unsupported,
}

impl Security {
    pub fn label(self) -> &'static str {
        match self {
            Security::Open => "Open",
            Security::Wpa2 => "WPA2",
            Security::Wpa3 => "WPA3",
            Security::Eap => "802.1X",
            Security::Unsupported => "WEP",
        }
    }
}

/// A Wi-Fi network in range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WifiNet {
    pub ssid: String,
    /// Signal quality in percent, as NetworkManager reports it.
    pub strength: u8,
    pub freq_mhz: u32,
    pub security: Security,
}

impl WifiNet {
    pub fn band(&self) -> &'static str {
        match self.freq_mhz {
            0..=3000 => "2.4 GHz",
            3001..=5925 => "5 GHz",
            _ => "6 GHz",
        }
    }

    /// Signal in four bars.
    pub fn bars(&self) -> u8 {
        match self.strength {
            75.. => 4,
            50..=74 => 3,
            25..=49 => 2,
            _ => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EapMethod {
    #[default]
    Peap,
    Ttls,
}

impl EapMethod {
    pub fn nm(self) -> &'static str {
        match self {
            EapMethod::Peap => "peap",
            EapMethod::Ttls => "ttls",
        }
    }

    /// PEAP carries MSCHAPv2 or GTC; TTLS also PAP and MSCHAP.
    pub fn inner(self) -> &'static [Inner] {
        match self {
            EapMethod::Peap => &[Inner::MsChapV2, Inner::Gtc],
            EapMethod::Ttls => &[Inner::Pap, Inner::MsChapV2, Inner::MsChap],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Inner {
    #[default]
    MsChapV2,
    Gtc,
    Pap,
    MsChap,
}

impl Inner {
    pub fn label(self) -> &'static str {
        match self {
            Inner::MsChapV2 => "MSCHAPv2",
            Inner::Gtc => "GTC",
            Inner::Pap => "PAP",
            Inner::MsChap => "MSCHAP",
        }
    }

    pub fn nm(self) -> &'static str {
        match self {
            Inner::MsChapV2 => "mschapv2",
            Inner::Gtc => "gtc",
            Inner::Pap => "pap",
            Inner::MsChap => "mschap",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Eap {
    pub method: EapMethod,
    pub inner: Inner,
    pub identity: String,
    pub password: Secret,
    pub domain: String,
    pub anonymous: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HiddenSecurity {
    Wpa3,
    #[default]
    Wpa2,
    None,
}

#[derive(Debug, Clone, Default)]
pub struct Hidden {
    pub on: bool,
    pub ssid: String,
    pub security: HiddenSecurity,
    pub psk: Secret,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IpMode {
    #[default]
    Auto,
    Manual,
}

#[derive(Debug, Clone)]
pub struct Wired {
    pub mode: IpMode,
    pub address: String,
    pub gateway: String,
    pub dns: String,
}

impl Default for Wired {
    fn default() -> Self {
        Self {
            mode: IpMode::Auto,
            address: "192.168.1.20/24".into(),
            gateway: "192.168.1.1".into(),
            dns: "1.1.1.1, 9.9.9.9".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WgSource {
    #[default]
    None,
    Paste,
    Usb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KillSwitch {
    /// Block internet traffic while the tunnel is down.
    Block,
    /// Let traffic go out directly while the tunnel is down.
    Allow,
}

#[derive(Debug, Clone)]
pub struct Vpn {
    pub source: WgSource,
    /// The file picked from a stick, when the source is a stick.
    pub file: Option<String>,
    pub text: String,
    pub autoconnect: bool,
    pub kill: Option<KillSwitch>,
    pub tested: bool,
}

impl Default for Vpn {
    fn default() -> Self {
        Self {
            source: WgSource::None,
            file: None,
            text: String::new(),
            autoconnect: true,
            kill: None,
            tested: false,
        }
    }
}

impl Vpn {
    pub fn on(&self) -> bool {
        self.source != WgSource::None
    }

    /// The connection name: the file name without `.conf`, or `wireguard`.
    pub fn name(&self) -> String {
        let base = self
            .file
            .as_deref()
            .and_then(|f| f.rsplit('/').next())
            .map(|f| f.trim_end_matches(".conf"))
            .filter(|f| !f.is_empty())
            .unwrap_or("wireguard");
        safe_file_name(base)
    }

    /// The network interface name: at most 15 characters of a-z, 0-9, _ and -.
    pub fn interface(&self) -> String {
        let n: String = self
            .name()
            .chars()
            .map(|c| c.to_ascii_lowercase())
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .take(15)
            .collect();
        if n.is_empty() { "wg0".into() } else { n }
    }
}

/// Everything sheet 4 sets.
#[derive(Debug, Clone, Default)]
pub struct Network {
    /// The chosen Wi-Fi network, by name.
    pub wifi: Option<String>,
    pub psk: Secret,
    pub show_psk: bool,
    pub wifi_tested: bool,
    pub eap: Eap,
    pub hidden: Hidden,
    pub wired: Wired,
    pub vpn: Vpn,
}

/// What the network sheet found on this machine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    pub ifaces: Vec<Iface>,
    pub nets: Vec<WifiNet>,
}

impl Found {
    pub fn wifi_dev(&self) -> Option<&Iface> {
        self.ifaces.iter().find(|i| i.kind == IfaceKind::Wifi)
    }

    pub fn wired_dev(&self) -> Option<&Iface> {
        self.ifaces.iter().find(|i| i.kind == IfaceKind::Ethernet)
    }
}

#[derive(Debug, Clone, Default)]
pub struct NetworkCheck {
    pub psk: Msg,
    pub eap: Msg,
    pub hidden_psk: Msg,
    pub address: Msg,
    pub gateway: Msg,
    pub dns: Msg,
    pub wg: Msg,
    pub kill: Msg,
    pub ok: bool,
}

impl Network {
    pub fn chosen<'a>(&self, found: &'a Found) -> Option<&'a WifiNet> {
        found.wifi_dev()?;
        let ssid = self.wifi.as_deref()?;
        found.nets.iter().find(|n| n.ssid == ssid)
    }

    /// True when some network is set up, so a remote backup can be reached.
    pub fn online(&self, found: &Found) -> bool {
        found.wired_dev().is_some() || self.chosen(found).is_some() || self.hidden.on
    }

    pub fn wireguard(&self) -> Option<Result<WgConfig, Vec<String>>> {
        (self.vpn.on() && !self.vpn.text.trim().is_empty()).then(|| parse_wireguard(&self.vpn.text))
    }

    pub fn check(&self, found: &Found) -> NetworkCheck {
        let mut c = NetworkCheck {
            ok: true,
            ..Default::default()
        };
        if let Some(w) = self.chosen(found) {
            match w.security {
                Security::Wpa2 | Security::Wpa3 => {
                    let n = self.psk.chars();
                    if n == 0 {
                        c.psk = Msg::note("8 to 63 characters, as on the router.");
                        c.ok = false;
                    } else if !(8..=63).contains(&n) {
                        c.psk = Msg::bad("A Wi-Fi password has 8 to 63 characters.");
                        c.ok = false;
                    } else if self.wifi_tested {
                        c.psk = Msg::good("Tested.");
                    } else {
                        c.psk = Msg::note("Not tested yet; it is saved either way.");
                    }
                }
                Security::Eap => {
                    let e = &self.eap;
                    if e.identity.trim().is_empty() || e.password.is_empty() {
                        c.eap = Msg::note(
                            "Enter the identity and password your school or organisation gave you. \
                             Most use PEAP with MSCHAPv2.",
                        );
                        c.ok = false;
                    } else if e.domain.trim().is_empty() {
                        let pap = if e.inner == Inner::Pap {
                            ", which PAP sends in plain text inside the tunnel"
                        } else {
                            ""
                        };
                        c.eap = Msg::bad(format!(
                            "Add the server domain from your IT pages: without it, a fake access \
                             point could collect your password{pap}."
                        ));
                    } else {
                        c.eap = Msg::good(format!(
                            "{} · {}; the server must present a certificate for {} from the system list.",
                            e.method.nm().to_uppercase(),
                            e.inner.label(),
                            e.domain.trim()
                        ));
                    }
                    if !e.method.inner().contains(&e.inner) {
                        c.eap = Msg::bad("Choose an inner authentication this method carries.");
                        c.ok = false;
                    }
                }
                Security::Unsupported => {
                    c.psk = Msg::bad(
                        "WEP is not safe and is not set up by the installer. Choose another network.",
                    );
                    c.ok = false;
                }
                Security::Open => {}
            }
        }

        if self.hidden.on {
            if self.hidden.ssid.trim().is_empty() || self.hidden.ssid.len() > 32 {
                c.ok = false;
            }
            let n = self.hidden.psk.chars();
            if self.hidden.security != HiddenSecurity::None && !(8..=63).contains(&n) {
                c.hidden_psk = if n == 0 {
                    Msg::note("8 to 63 characters.")
                } else {
                    Msg::bad("8 to 63 characters.")
                };
                c.ok = false;
            }
        }

        if found.wired_dev().is_some() && self.wired.mode == IpMode::Manual {
            if parse_cidr4(&self.wired.address).is_none() {
                c.address = Msg::bad("Like 192.168.1.20/24.");
                c.ok = false;
            }
            if self.wired.gateway.trim().parse::<Ipv4Addr>().is_err() {
                c.gateway = Msg::bad("Like 192.168.1.1.");
                c.ok = false;
            }
            if parse_dns(&self.wired.dns).is_none() {
                c.dns = Msg::bad("One or more addresses, comma separated.");
                c.ok = false;
            }
        }

        if self.vpn.on() {
            match self.wireguard() {
                None => {
                    c.wg = Msg::note(if self.vpn.source == WgSource::Usb {
                        "Pick a file from the stick."
                    } else {
                        "Paste the config your VPN provider or your server gave you."
                    });
                    c.ok = false;
                }
                Some(Err(errors)) => {
                    let shown: Vec<String> = errors.into_iter().take(3).collect();
                    c.wg = Msg::bad(shown.join(" "));
                    c.ok = false;
                }
                Some(Ok(_)) => {
                    c.wg = Msg::good(
                        "A valid WireGuard config. The private key is stored, never shown.",
                    );
                }
            }
            c.kill = match self.vpn.kill {
                None => {
                    c.ok = false;
                    Msg::bad(
                        "Choose one. Either way, the local network and this machine stay reachable, \
                         and you can change it in the Control Panel.",
                    )
                }
                Some(KillSwitch::Block) => Msg::note(format!(
                    "Blocks internet traffic outside the tunnel{}. The local network stays reachable, \
                     so the Control Panel or an agent can always switch it off.",
                    if self.vpn.tested {
                        ""
                    } else {
                        "; the tunnel is not tested yet, so check it before you rely on it"
                    }
                )),
                Some(KillSwitch::Allow) => {
                    Msg::note("Traffic goes out directly while the tunnel is down.")
                }
            };
        }
        c
    }
}

/// `a.b.c.d/n` with 1 ≤ n ≤ 32.
pub fn parse_cidr4(s: &str) -> Option<(Ipv4Addr, u8)> {
    let (a, p) = s.trim().split_once('/')?;
    let a: Ipv4Addr = a.parse().ok()?;
    let p: u8 = p.parse().ok()?;
    (1..=32).contains(&p).then_some((a, p))
}

pub fn parse_dns(s: &str) -> Option<Vec<Ipv4Addr>> {
    let v: Vec<&str> = s.split([',', ' ']).filter(|x| !x.is_empty()).collect();
    if v.is_empty() {
        return None;
    }
    v.into_iter().map(|x| x.parse().ok()).collect()
}

/// A WireGuard configuration, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WgConfig {
    pub private_key: String,
    pub addresses: Vec<String>,
    pub dns: Vec<String>,
    pub mtu: Option<u32>,
    pub peers: Vec<WgPeer>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WgPeer {
    pub public_key: String,
    pub preshared_key: Option<String>,
    pub endpoint: String,
    pub allowed_ips: Vec<String>,
    pub keepalive: Option<u16>,
}

impl WgConfig {
    /// True when the first peer carries all IPv4 traffic.
    pub fn full_tunnel(&self) -> bool {
        self.peers
            .first()
            .is_some_and(|p| p.allowed_ips.iter().any(|a| a == "0.0.0.0/0"))
    }
}

/// A WireGuard key: 32 bytes in base64, 44 characters ending in `=`.
pub fn is_wg_key(k: &str) -> bool {
    let b = k.as_bytes();
    b.len() == 44
        && b.get(43) == Some(&b'=')
        && b.get(42).is_some_and(|c| b"AEIMQUYcgkosw048".contains(c))
        && b.get(..42).is_some_and(|s| {
            s.iter()
                .all(|c| c.is_ascii_alphanumeric() || *c == b'+' || *c == b'/')
        })
}

fn is_endpoint(s: &str) -> bool {
    let Some((host, port)) = s.rsplit_once(':') else {
        return false;
    };
    let port_ok = port.parse::<u16>().is_ok_and(|p| p > 0);
    let host_ok = if let Some(v6) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        v6.parse::<std::net::Ipv6Addr>().is_ok()
    } else {
        !host.is_empty()
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')
    };
    port_ok && host_ok
}

fn is_cidr(s: &str) -> bool {
    let Some((a, p)) = s.split_once('/') else {
        return false;
    };
    match (a.parse::<IpAddr>(), p.parse::<u8>()) {
        (Ok(IpAddr::V4(_)), Ok(p)) => p <= 32,
        (Ok(IpAddr::V6(_)), Ok(p)) => p <= 128,
        _ => false,
    }
}

fn list(v: &str) -> Vec<String> {
    v.split(',')
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
        .collect()
}

/// Parses a WireGuard `.conf` as wg-quick and providers write it.
pub fn parse_wireguard(text: &str) -> Result<WgConfig, Vec<String>> {
    #[derive(Default)]
    struct RawPeer {
        public: Option<(String, usize)>,
        psk: Option<(String, usize)>,
        endpoint: Option<(String, usize)>,
        allowed: Option<String>,
        keepalive: Option<(String, usize)>,
    }
    let mut errors = Vec::new();
    let mut section: Option<&str> = None;
    let mut private: Option<(String, usize)> = None;
    let mut address: Vec<String> = Vec::new();
    let mut dns = Vec::new();
    let mut mtu = None;
    let mut peers: Vec<RawPeer> = Vec::new();

    for (i, raw) in text.lines().enumerate() {
        let n = i + 1;
        let line = raw.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        if line.eq_ignore_ascii_case("[interface]") {
            section = Some("interface");
            continue;
        }
        if line.eq_ignore_ascii_case("[peer]") {
            section = Some("peer");
            peers.push(RawPeer::default());
            continue;
        }
        let kv = line
            .split_once('=')
            .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()));
        let (Some(sec), Some((k, v))) = (section, kv) else {
            let short: String = line.chars().take(30).collect();
            errors.push(format!(
                "line {n}: \"{short}\" is not a key = value line inside [Interface] or [Peer]."
            ));
            continue;
        };
        match (sec, k.as_str()) {
            ("interface", "privatekey") => private = Some((v, n)),
            ("interface", "address") => address.extend(list(&v)),
            ("interface", "dns") => dns.extend(list(&v)),
            ("interface", "mtu") => match v.parse::<u32>() {
                Ok(m) if (1280..=9000).contains(&m) => mtu = Some(m),
                _ => errors.push(format!("line {n}: MTU must be a number from 1280 to 9000.")),
            },
            ("interface", "listenport" | "table" | "fwmark" | "saveconfig") => {}
            ("interface", "preup" | "postup" | "predown" | "postdown") => errors.push(format!(
                "line {n}: {k} runs commands; NetworkManager does not run them, so remove it."
            )),
            ("peer", key) => {
                if let Some(p) = peers.last_mut() {
                    match key {
                        "publickey" => p.public = Some((v, n)),
                        "presharedkey" => p.psk = Some((v, n)),
                        "endpoint" => p.endpoint = Some((v, n)),
                        "allowedips" => p.allowed = Some(v),
                        "persistentkeepalive" => p.keepalive = Some((v, n)),
                        _ => errors.push(format!("line {n}: unknown key {key} in [Peer].")),
                    }
                }
            }
            (_, key) => errors.push(format!("line {n}: unknown key {key} in [Interface].")),
        }
    }

    match &private {
        None => errors.push("[Interface]: PrivateKey is missing.".into()),
        Some((k, n)) if !is_wg_key(k) => errors.push(format!(
            "line {n}: PrivateKey is not a WireGuard key (44 characters of base64)."
        )),
        Some(_) => {}
    }
    if address.is_empty() {
        errors.push("[Interface]: Address is missing.".into());
    }
    for a in &address {
        if !is_cidr(a) {
            errors.push(format!(
                "Address {a} is not an address with a prefix, like 10.66.0.2/32."
            ));
        }
    }
    if peers.is_empty() {
        errors.push("A [Peer] section is missing.".into());
    }
    let mut out_peers = Vec::new();
    for (i, p) in peers.into_iter().enumerate() {
        let at = format!("[Peer] {}", i + 1);
        let public = match p.public {
            None => {
                errors.push(format!("{at}: PublicKey is missing."));
                String::new()
            }
            Some((k, n)) => {
                if !is_wg_key(&k) {
                    errors.push(format!("line {n}: PublicKey is not a WireGuard key."));
                }
                k
            }
        };
        if let Some((k, n)) = &p.psk
            && !is_wg_key(k)
        {
            errors.push(format!("line {n}: PresharedKey is not a WireGuard key."));
        }
        let endpoint = match p.endpoint {
            None => {
                errors.push(format!("{at}: Endpoint is missing."));
                String::new()
            }
            Some((e, n)) => {
                if !is_endpoint(&e) {
                    errors.push(format!("line {n}: Endpoint must be host:port."));
                }
                e
            }
        };
        let allowed = p.allowed.map(|a| list(&a)).unwrap_or_default();
        if allowed.is_empty() {
            errors.push(format!("{at}: AllowedIPs is missing."));
        }
        for a in &allowed {
            if !is_cidr(a) {
                errors.push(format!(
                    "{at}: AllowedIPs entry {a} is not an address with a prefix."
                ));
            }
        }
        let keepalive = match p.keepalive {
            None => None,
            Some((v, n)) => match v.parse::<u16>() {
                Ok(k) => Some(k),
                Err(_) => {
                    errors.push(format!(
                        "line {n}: PersistentKeepalive must be a number of seconds."
                    ));
                    None
                }
            },
        };
        out_peers.push(WgPeer {
            public_key: public,
            preshared_key: p.psk.map(|(k, _)| k),
            endpoint,
            allowed_ips: allowed,
            keepalive,
        });
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(WgConfig {
        private_key: private.map(|(k, _)| k).unwrap_or_default(),
        addresses: address,
        dns,
        mtu,
        peers: out_peers,
    })
}

/// A name that is safe as a file name: no `/`, no control characters, no
/// leading dot.
pub fn safe_file_name(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| if c == '/' || c.is_control() { '_' } else { c })
        .collect();
    while out.starts_with('.') {
        out.replace_range(..1, "_");
    }
    if out.is_empty() {
        "connection".into()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_A: &str = "yAnz5TF+lXXJte14tji3zlMNq+hd2rYUIgJBgB3fBmk=";
    const KEY_B: &str = "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=";

    fn conf() -> String {
        format!(
            "[Interface]\nPrivateKey = {KEY_A}\nAddress = 10.66.0.2/32, fd66::2/128\nDNS = 10.66.0.1\n\n\
             [Peer]\nPublicKey = {KEY_B}\nAllowedIPs = 0.0.0.0/0, ::/0\nEndpoint = vpn.example.net:51820\n\
             PersistentKeepalive = 25\n"
        )
    }

    #[test]
    fn a_provider_config_parses() {
        let c = parse_wireguard(&conf()).unwrap();
        assert_eq!(c.addresses, vec!["10.66.0.2/32", "fd66::2/128"]);
        assert!(c.full_tunnel());
        assert_eq!(c.peers[0].keepalive, Some(25));
    }

    #[test]
    fn broken_configs_say_what_is_wrong() {
        let e = parse_wireguard("[Interface]\nPrivateKey = nope\n").unwrap_err();
        assert!(e.iter().any(|x| x.contains("PrivateKey is not")));
        assert!(e.iter().any(|x| x.contains("Address is missing")));
        assert!(e.iter().any(|x| x.contains("[Peer] section is missing")));
        let bad = conf().replace("vpn.example.net:51820", "vpn.example.net");
        assert!(
            parse_wireguard(&bad)
                .unwrap_err()
                .iter()
                .any(|x| x.contains("host:port"))
        );
        let hook = conf().replace("DNS = 10.66.0.1", "PostUp = iptables -F");
        assert!(parse_wireguard(&hook).is_err());
    }

    #[test]
    fn kill_switch_must_be_chosen_explicitly() {
        let mut n = Network::default();
        n.vpn.source = WgSource::Paste;
        n.vpn.text = conf();
        let found = Found::default();
        assert!(!n.check(&found).ok);
        n.vpn.kill = Some(KillSwitch::Allow);
        assert!(n.check(&found).ok);
    }

    #[test]
    fn wifi_passwords_and_manual_addresses_are_checked() {
        let found = Found {
            ifaces: vec![
                Iface {
                    dev: "wlan0".into(),
                    kind: IfaceKind::Wifi,
                    hw: String::new(),
                    state: String::new(),
                    connected: false,
                },
                Iface {
                    dev: "eth0".into(),
                    kind: IfaceKind::Ethernet,
                    hw: String::new(),
                    state: String::new(),
                    connected: true,
                },
            ],
            nets: vec![WifiNet {
                ssid: "Atelier".into(),
                strength: 80,
                freq_mhz: 5180,
                security: Security::Wpa2,
            }],
        };
        let mut n = Network {
            wifi: Some("Atelier".into()),
            ..Default::default()
        };
        assert!(!n.check(&found).ok);
        n.psk = Secret::new("atelier-wifi-2026");
        assert!(n.check(&found).ok);
        n.wired.mode = IpMode::Manual;
        n.wired.address = "192.168.1.20".into();
        assert!(!n.check(&found).ok);
        n.wired.address = "192.168.1.20/24".into();
        assert!(n.check(&found).ok);
    }

    #[test]
    fn names_are_safe_for_files_and_interfaces() {
        assert_eq!(safe_file_name("../a/b"), "_._a_b");
        let v = Vpn {
            file: Some("/run/media/usb/Home Router.conf".into()),
            ..Default::default()
        };
        assert_eq!(v.name(), "Home Router");
        assert_eq!(v.interface(), "homerouter");
    }
}
