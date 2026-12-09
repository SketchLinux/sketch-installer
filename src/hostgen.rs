//! Turns the choices into the files of the installed system: the host's
//! Nix file (plain Nix with `sketch.lib` helpers), the flake, and the files
//! that are not Nix (password hashes, network profiles, backup keys), which
//! go to /persist with mode 600 and never into the Nix files.

use crate::model::backup::Target;
use crate::model::disks::{Disk, Layout};
use crate::model::kernel::{self, Machine};
use crate::model::network::{
    Found, HiddenSecurity, IfaceKind, IpMode, KillSwitch, Security, WgConfig, parse_cidr4,
    parse_dns, safe_file_name,
};
use crate::model::operator::Root;
use crate::model::{Choices, network};
use crate::secret::Secret;

/// `system.stateVersion` of new installs.
pub const STATE_VERSION: &str = "26.11";
/// The distribution flake the host flake follows.
pub const SKETCH_URL: &str = "github:SketchLinux/sketch/dev";
pub const NM_DIR: &str = "/persist/etc/NetworkManager/system-connections";
pub const SECRETS: &str = "/persist/secrets";
pub const CONFIG_DIR: &str = "/persist/etc/nixos";
pub const LOG_PATH: &str = "/persist/var/log/sketch-install.log";

/// Everything the generator reads.
pub struct Input<'a> {
    pub choices: &'a Choices,
    pub disks: &'a [Disk],
    pub machine: &'a Machine,
    pub found: &'a Found,
    pub host_id: &'a str,
    /// A nixos-facter report describes the hardware (otherwise a generic
    /// hardware.nix from nixos-generate-config).
    pub facter: bool,
    /// The proprietary drivers are on: ticked, or required by the hardware.
    pub nonfree: bool,
}

/// What a file holds when it is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Data {
    Text(String),
    Secret(Secret),
    /// A password, hashed with yescrypt by the installer just before writing.
    PasswordHash(Secret),
}

/// A file of the installed system, by its path there (under / of the new
/// system; the installer writes it under its mount point).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub path: String,
    pub data: Data,
    pub mode: u32,
    /// What the review sheet says about it.
    pub note: String,
}

/// A Nix string literal.
pub fn nix_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '$' if chars.peek() == Some(&'{') => out.push_str("\\$"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// An attribute name: bare when Nix allows it, quoted otherwise.
pub fn nix_attr(s: &str) -> String {
    const KEYWORDS: &[&str] = &[
        "if", "then", "else", "assert", "with", "let", "in", "rec", "inherit", "or",
    ];
    let mut chars = s.chars();
    let bare = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '\'')
        && !KEYWORDS.contains(&s);
    if bare { s.to_string() } else { nix_str(s) }
}

impl Input<'_> {
    fn host(&self) -> &str {
        &self.choices.operator.host_name
    }

    fn user(&self) -> &str {
        &self.choices.operator.user_name
    }

    pub fn kernel(&self) -> kernel::Kernel {
        kernel::effective(self.machine, self.choices.kernel)
    }

    /// The picked disks' by-id paths, in pick order.
    pub fn disk_paths(&self) -> Vec<String> {
        self.choices
            .storage
            .chosen(self.disks)
            .iter()
            .filter_map(|d| d.by_id.clone())
            .collect()
    }

    /// Sheet 1: region, machine name and the first account.
    pub fn operator_lines(&self) -> Vec<String> {
        let o = &self.choices.operator;
        let kb = o.keyboard();
        let mut v = vec![format!("networking.hostName = {};", nix_str(self.host()))];
        let variant = if kb.variant.is_empty() {
            String::new()
        } else {
            format!(" variant = {};", nix_str(kb.variant))
        };
        v.push(format!(
            "sketch.keyboard = {{ layout = {};{variant} }};",
            nix_str(kb.layout)
        ));
        match o.zone() {
            Some(z) => v.push(format!("sketch.timeZone = {};", nix_str(z))),
            None => v.push("# sketch.timeZone unset: follows the location".into()),
        }
        let loc = o.locale();
        if loc.code != "en_US.UTF-8" {
            v.push(format!("i18n.defaultLocale = {};", nix_str(loc.code)));
        }
        v.push(String::new());
        v.push(format!(
            "sketch.users.{} = sketch.lib.admin {{",
            nix_attr(self.user())
        ));
        v.push(format!("  description = {};", nix_str(o.full_name.trim())));
        v.push("};".into());
        v
    }

    /// Sheet 2: the pool. Empty when no disk is picked.
    pub fn storage_lines(&self) -> Vec<String> {
        let s = &self.choices.storage;
        let ids = self.disk_paths();
        let mut v = Vec::new();
        if ids.is_empty() {
            v.push("# no disk chosen yet".into());
            return v;
        }
        let quoted: Vec<String> = ids.iter().map(|p| nix_str(p)).collect();
        match s.layout() {
            Layout::Single => {
                let first = quoted.first().cloned().unwrap_or_default();
                v.push(format!(
                    "sketch.storage.vdevs = sketch.lib.zfs.single {first};"
                ));
            }
            Layout::Raid10 => {
                v.push("sketch.storage.vdevs = sketch.lib.zfs.pool [".into());
                for pair in quoted.chunks(2) {
                    v.push(format!(
                        "  (sketch.lib.zfs.vdev.mirror [ {} ])",
                        pair.join(" ")
                    ));
                }
                v.push("];".into());
            }
            l => {
                let f = match l {
                    Layout::Stripe => "stripe".to_string(),
                    Layout::Mirror => "mirror".to_string(),
                    Layout::RaidZ(p) => format!("raidz {p}"),
                    _ => "stripe".to_string(),
                };
                v.push(format!("sketch.storage.vdevs = sketch.lib.zfs.{f} ["));
                v.extend(quoted.iter().map(|q| format!("  {q}")));
                v.push("];".into());
            }
        }
        if s.esp.nix() != "1G" {
            v.push(format!(
                "sketch.storage.espSize = {};",
                nix_str(s.esp.nix())
            ));
        }
        if s.usb_unlock {
            v.push("sketch.storage.usbUnlock.enable = true;".into());
        }
        v
    }

    pub fn kernel_lines(&self) -> Vec<String> {
        self.kernel_lines_with(self.facter)
    }

    fn kernel_lines_with(&self, facter: bool) -> Vec<String> {
        let mut v = vec![format!("sketch.kernel = {};", nix_str(self.kernel().nix()))];
        if facter {
            v.push("hardware.facter.reportPath = ./facter.json;".into());
        }
        if self.nonfree {
            v.push("sketch.drivers.nonfree = true;".into());
        }
        v
    }

    pub fn vpn_lines(&self) -> Vec<String> {
        let vpn = &self.choices.network.vpn;
        match (vpn.on(), vpn.kill) {
            (true, Some(k)) => vec![format!(
                "sketch.vpn.killSwitch = {};",
                k == KillSwitch::Block
            )],
            _ => Vec::new(),
        }
    }

    pub fn backup_lines(&self) -> Vec<String> {
        let b = &self.choices.backup;
        let mut v = vec![format!(
            "sketch.snapshots.keep = {{ hourly = {}; daily = {}; weekly = {}; }};",
            b.local.hourly, b.local.daily, b.local.weekly
        )];
        let Some(repo) = b.repository(self.host()) else {
            return v;
        };
        v.push("services.sketch-backup.targets.remote = {".into());
        if let Some(p) = b.target.preset() {
            v.push(format!("  preset = {};", nix_str(p)));
        }
        v.push(format!("  repository = {};", nix_str(&repo)));
        v.push(format!(
            "  passwordFile = {};",
            nix_str(&format!("{SECRETS}/backup-remote.key"))
        ));
        if b.target.rclone().is_some() {
            v.push(format!(
                "  rcloneConfigFile = {};",
                nix_str(&format!("{SECRETS}/rclone.conf"))
            ));
        }
        if b.target == Target::S3 {
            v.push(format!(
                "  environmentFile = {};",
                nix_str(&format!("{SECRETS}/backup-remote.env"))
            ));
        }
        v.push("  zfsDatasets = [".into());
        v.push(format!(
            "    {{ name = {}; mountpoint = {}; }}",
            nix_str("rpool/safe/home"),
            nix_str("/home")
        ));
        v.push(format!(
            "    {{ name = {}; mountpoint = {}; }}",
            nix_str("rpool/safe/persist"),
            nix_str("/persist")
        ));
        v.push("  ];".into());
        v.push(format!(
            "  keep = [ {} {} {} ];",
            nix_str(&format!("--keep-daily {}", b.remote.daily)),
            nix_str(&format!("--keep-weekly {}", b.remote.weekly)),
            nix_str(&format!("--keep-monthly {}", b.remote.monthly))
        ));
        v.push("};".into());
        v
    }

    /// The whole host file, hosts/<name>/default.nix.
    pub fn host_nix(&self) -> String {
        self.host_nix_with(self.facter)
    }

    /// The host file with the hardware described by facter.json, or by a
    /// generic hardware.nix when nixos-facter did not work.
    pub fn host_nix_with(&self, facter: bool) -> String {
        let mut v = vec![
            format!(
                "# hosts/{}/default.nix — written by the Sketch installer",
                self.host()
            ),
            "{ sketch, ... }:".to_string(),
            "{".to_string(),
        ];
        if !facter {
            v.push("  imports = [ ./hardware.nix ];".to_string());
            v.push(String::new());
        }
        let mut ops = self.operator_lines().into_iter();
        // networking.hostName first, then the host id, then the rest.
        if let Some(first) = ops.next() {
            v.push(format!("  {first}"));
        }
        v.push(format!("  networking.hostId = {};", nix_str(self.host_id)));
        let indent = |l: String| if l.is_empty() { l } else { format!("  {l}") };
        v.extend(ops.filter(|l| !l.starts_with('#')).map(indent));
        v.push(String::new());
        v.extend(self.storage_lines().into_iter().map(indent));
        v.push(String::new());
        v.extend(self.kernel_lines_with(facter).into_iter().map(indent));
        v.extend(self.vpn_lines().into_iter().map(indent));
        v.extend(self.backup_lines().into_iter().map(indent));
        v.push(String::new());
        v.push(format!(
            "  system.stateVersion = {};",
            nix_str(STATE_VERSION)
        ));
        v.push("}".to_string());
        v.join("\n") + "\n"
    }

    /// The files that are not Nix, with their contents.
    pub fn secret_files(&self) -> Vec<File> {
        let o = &self.choices.operator;
        let mut out = vec![File {
            path: format!("{SECRETS}/{}.hash", self.user()),
            data: Data::PasswordHash(o.password.clone()),
            mode: 0o600,
            note: "yescrypt · 600".into(),
        }];
        if o.root == Root::Same {
            out.push(File {
                path: format!("{SECRETS}/root.hash"),
                data: Data::PasswordHash(o.password.clone()),
                mode: 0o600,
                note: "yescrypt · 600".into(),
            });
        }
        out.extend(self.network_files());
        let b = &self.choices.backup;
        if b.target != Target::Skip {
            out.push(File {
                path: format!("{SECRETS}/backup-remote.key"),
                data: Data::Secret(b.recovery_key.clone()),
                mode: 0o600,
                note: "recovery key · 600".into(),
            });
        }
        if let (Some(_), Some(s)) = (b.target.rclone(), &b.signed_in) {
            out.push(File {
                path: format!("{SECRETS}/rclone.conf"),
                data: Data::Secret(s.token.clone()),
                mode: 0o600,
                note: "sign-in token · 600".into(),
            });
        }
        if b.target == Target::S3 {
            let env = format!(
                "AWS_ACCESS_KEY_ID={}\nAWS_SECRET_ACCESS_KEY={}\n",
                b.fields.key_id.trim(),
                b.fields.secret.expose()
            );
            out.push(File {
                path: format!("{SECRETS}/backup-remote.env"),
                data: Data::Secret(Secret::new(env)),
                mode: 0o600,
                note: "S3 keys · 600".into(),
            });
        }
        out
    }

    /// NetworkManager profiles of the chosen Wi-Fi, the hidden network, the
    /// wired port and the tunnel.
    pub fn network_files(&self) -> Vec<File> {
        let n = &self.choices.network;
        let mut out = Vec::new();
        let profile = |name: &str, body: String, note: &str| File {
            path: format!("{NM_DIR}/{}.nmconnection", safe_file_name(name)),
            data: Data::Secret(Secret::new(body)),
            mode: 0o600,
            note: note.to_string(),
        };
        if let Some(w) = n.chosen(self.found) {
            out.push(profile(
                &w.ssid,
                wifi_profile(&w.ssid, w.security, n, false),
                "600",
            ));
        }
        if n.hidden.on && !n.hidden.ssid.trim().is_empty() {
            let sec = match n.hidden.security {
                HiddenSecurity::Wpa3 => Security::Wpa3,
                HiddenSecurity::Wpa2 => Security::Wpa2,
                HiddenSecurity::None => Security::Open,
            };
            let ssid = n.hidden.ssid.trim();
            out.push(profile(
                ssid,
                wifi_profile(ssid, sec, n, true),
                "hidden · 600",
            ));
        }
        if let Some(eth) = self.found.wired_dev() {
            out.push(profile(
                &format!("Wired {}", eth.dev),
                wired_profile(&eth.dev, &n.wired),
                "600",
            ));
        }
        if let Some(Ok(cfg)) = n.wireguard() {
            out.push(profile(
                &n.vpn.name(),
                wireguard_profile(&n.vpn, &cfg),
                "WireGuard · 600",
            ));
        }
        out
    }
}

pub fn flake_nix() -> String {
    format!(
        r#"{{
  description = "My Sketch Linux machines";

  inputs = {{
    sketch.url = {};
    nixpkgs.follows = "sketch/nixpkgs";
  }};

  outputs =
    inputs@{{ sketch, ... }}:
    {{
      # One system per directory in ./hosts, named after it.
      nixosConfigurations = sketch.lib.mkHosts ./hosts {{
        specialArgs = {{ inherit inputs; }};
      }};
    }};
}}
"#,
        nix_str(SKETCH_URL)
    )
}

/// A random version-4 UUID for a NetworkManager profile.
pub fn uuid() -> String {
    let mut b = [0u8; 16];
    if getrandom::fill(&mut b).is_err() {
        // NetworkManager makes up its own UUID for a profile without one.
        return String::new();
    }
    if let Some(x) = b.get_mut(6) {
        *x = (*x & 0x0f) | 0x40;
    }
    if let Some(x) = b.get_mut(8) {
        *x = (*x & 0x3f) | 0x80;
    }
    let h: Vec<String> = b.iter().map(|x| format!("{x:02x}")).collect();
    let part = |r: std::ops::Range<usize>| h.get(r).map(|s| s.concat()).unwrap_or_default();
    format!(
        "{}-{}-{}-{}-{}",
        part(0..4),
        part(4..6),
        part(6..8),
        part(8..10),
        part(10..16)
    )
}

/// A value of a keyfile: escapes what GKeyFile would read differently.
fn kv(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            ' ' if i == 0 => out.push_str("\\s"),
            c => out.push(c),
        }
    }
    out
}

/// An SSID: plain text, or a byte list when it contains `;` (which the
/// keyfile format would read as a list).
fn ssid_value(ssid: &str) -> String {
    if ssid.contains(';') || ssid.starts_with(' ') || ssid.ends_with(' ') {
        ssid.bytes().map(|b| format!("{b};")).collect()
    } else {
        kv(ssid)
    }
}

fn connection(id: &str, kind: &str, extra: &str) -> String {
    let u = uuid();
    let uuid_line = if u.is_empty() {
        String::new()
    } else {
        format!("uuid={u}\n")
    };
    format!(
        "[connection]\nid={}\n{uuid_line}type={kind}\n{extra}",
        kv(id)
    )
}

const IP_AUTO: &str =
    "\n[ipv4]\nmethod=auto\n\n[ipv6]\naddr-gen-mode=stable-privacy\nmethod=auto\n";

fn wifi_profile(ssid: &str, sec: Security, n: &network::Network, hidden: bool) -> String {
    let mut s = connection(ssid, "wifi", "autoconnect=true\n");
    s.push_str(&format!(
        "\n[wifi]\nmode=infrastructure\nssid={}\n",
        ssid_value(ssid)
    ));
    if hidden {
        s.push_str("hidden=true\n");
    }
    let psk = if hidden {
        n.hidden.psk.expose()
    } else {
        n.psk.expose()
    };
    match sec {
        Security::Wpa2 => s.push_str(&format!(
            "\n[wifi-security]\nkey-mgmt=wpa-psk\npsk={}\n",
            kv(psk)
        )),
        Security::Wpa3 => s.push_str(&format!(
            "\n[wifi-security]\nkey-mgmt=sae\npsk={}\n",
            kv(psk)
        )),
        Security::Eap => {
            let e = &n.eap;
            s.push_str("\n[wifi-security]\nkey-mgmt=wpa-eap\n");
            s.push_str(&format!(
                "\n[802-1x]\neap={};\nidentity={}\npassword={}\nphase2-auth={}\nsystem-ca-certs=true\n",
                e.method.nm(),
                kv(e.identity.trim()),
                kv(e.password.expose()),
                e.inner.nm()
            ));
            if !e.anonymous.trim().is_empty() {
                s.push_str(&format!("anonymous-identity={}\n", kv(e.anonymous.trim())));
            }
            if !e.domain.trim().is_empty() {
                s.push_str(&format!("domain-suffix-match={}\n", kv(e.domain.trim())));
            }
        }
        Security::Open | Security::Unsupported => {}
    }
    s.push_str(IP_AUTO);
    s
}

fn wired_profile(dev: &str, w: &network::Wired) -> String {
    let mut s = connection(
        &format!("Wired {dev}"),
        "ethernet",
        &format!("autoconnect=true\ninterface-name={}\n", kv(dev)),
    );
    s.push_str("\n[ethernet]\n");
    match (w.mode, parse_cidr4(&w.address), parse_dns(&w.dns)) {
        (IpMode::Manual, Some((a, p)), Some(dns)) => {
            let dns: Vec<String> = dns.iter().map(|d| format!("{d};")).collect();
            s.push_str(&format!(
                "\n[ipv4]\nmethod=manual\naddress1={a}/{p},{}\ndns={}\n\n[ipv6]\naddr-gen-mode=stable-privacy\nmethod=auto\n",
                w.gateway.trim(),
                dns.concat()
            ));
        }
        _ => s.push_str(IP_AUTO),
    }
    s
}

fn wireguard_profile(vpn: &network::Vpn, cfg: &WgConfig) -> String {
    let mut s = connection(
        &vpn.name(),
        "wireguard",
        &format!(
            "autoconnect={}\ninterface-name={}\n",
            vpn.autoconnect,
            vpn.interface()
        ),
    );
    s.push_str(&format!("\n[wireguard]\nprivate-key={}\n", cfg.private_key));
    if let Some(m) = cfg.mtu {
        s.push_str(&format!("mtu={m}\n"));
    }
    for p in &cfg.peers {
        s.push_str(&format!(
            "\n[wireguard-peer.{}]\nendpoint={}\n",
            p.public_key, p.endpoint
        ));
        let ips: Vec<String> = p.allowed_ips.iter().map(|a| format!("{a};")).collect();
        s.push_str(&format!("allowed-ips={}\n", ips.concat()));
        if let Some(k) = &p.preshared_key {
            s.push_str(&format!("preshared-key={k}\npreshared-key-flags=0\n"));
        }
        if let Some(k) = p.keepalive {
            s.push_str(&format!("persistent-keepalive={k}\n"));
        }
    }
    let (v4, v6): (Vec<&String>, Vec<&String>) =
        cfg.addresses.iter().partition(|a| !a.contains(':'));
    let (d4, d6): (Vec<&String>, Vec<&String>) = cfg.dns.iter().partition(|a| !a.contains(':'));
    let block = |name: &str, addrs: &[&String], dns: &[&String]| {
        if addrs.is_empty() {
            return format!("\n[{name}]\nmethod=disabled\n");
        }
        let mut b = format!("\n[{name}]\nmethod=manual\n");
        for (i, a) in addrs.iter().enumerate() {
            b.push_str(&format!("address{}={a}\n", i + 1));
        }
        if !dns.is_empty() {
            let d: Vec<String> = dns.iter().map(|x| format!("{x};")).collect();
            b.push_str(&format!("dns={}\ndns-search=~;\n", d.concat()));
        }
        b
    };
    s.push_str(&block("ipv4", &v4, &d4));
    s.push_str(&block("ipv6", &v6, &d6));
    s
}

/// A summary of what sheet 4 saves, with secrets masked, for the screen.
pub fn network_summary(input: &Input<'_>) -> Vec<String> {
    let n = &input.choices.network;
    let mut v = vec![
        "# Sheet 4 · Network — written as files, not as Nix".to_string(),
        format!("{NM_DIR}/"),
    ];
    if let Some(w) = n.chosen(input.found) {
        v.push(format!("  {}.nmconnection", safe_file_name(&w.ssid)));
        v.push(format!("    [wifi] ssid={}  band={}", w.ssid, w.band()));
        v.push(match w.security {
            Security::Open | Security::Unsupported => "    [wifi-security] none".into(),
            Security::Eap => {
                let e = &n.eap;
                let mut l = format!(
                    "    [802-1x] eap={}  phase2-auth={}  identity={}",
                    e.method.nm(),
                    e.inner.nm(),
                    if e.identity.is_empty() {
                        "…"
                    } else {
                        e.identity.as_str()
                    }
                );
                if !e.domain.trim().is_empty() {
                    l.push_str(&format!(
                        "\n             domain-suffix-match={}  ca-cert=system",
                        e.domain.trim()
                    ));
                }
                l.push_str("  password=••••••••");
                l
            }
            s => format!(
                "    [wifi-security] key-mgmt={}  psk=••••••••",
                if s == Security::Wpa3 {
                    "sae"
                } else {
                    "wpa-psk"
                }
            ),
        });
    }
    if n.hidden.on && !n.hidden.ssid.trim().is_empty() {
        v.push(format!(
            "  {}.nmconnection   [wifi] hidden=true",
            safe_file_name(n.hidden.ssid.trim())
        ));
    }
    if let Some(eth) = input
        .found
        .ifaces
        .iter()
        .find(|i| i.kind == IfaceKind::Ethernet)
    {
        v.push(format!("  Wired {}.nmconnection", eth.dev));
        v.push(match n.wired.mode {
            IpMode::Manual => format!(
                "    [ipv4] method=manual  address={}  gateway={}  dns={}",
                n.wired.address.trim(),
                n.wired.gateway.trim(),
                n.wired.dns.split_whitespace().collect::<String>()
            ),
            IpMode::Auto => "    [ipv4] method=auto".into(),
        });
    }
    if let Some(Ok(cfg)) = n.wireguard() {
        v.push(format!("  {}.nmconnection", n.vpn.name()));
        let ep = cfg
            .peers
            .first()
            .map(|p| p.endpoint.as_str())
            .unwrap_or_default();
        v.push(format!("    [wireguard] private-key=••••••••  peer={ep}"));
        v.push(format!(
            "    [connection] autoconnect={}",
            n.vpn.autoconnect
        ));
    }
    v.push("# mode 600, owner root · kept across the rollback of the root".into());
    let vpn = input.vpn_lines();
    if !vpn.is_empty() {
        v.push(String::new());
        v.push("# in Nix (hosts/…/default.nix):".into());
        v.extend(vpn);
    }
    v
}

/// A fresh ZFS host id: 8 hex digits.
pub fn host_id() -> String {
    let mut b = [0u8; 4];
    if getrandom::fill(&mut b).is_err() || b == [0; 4] {
        // Any fixed id works for one machine; only two machines sharing a pool must differ.
        return "5ce7c400".into();
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::backup::SignIn;
    use crate::model::disks::{DiskKind, EspSize};
    use crate::model::kernel::{Arch, Kernel, LEVEL2, LEVEL3, LEVEL4, parse_machine};
    use crate::model::network::{Iface, WgSource, WifiNet};

    fn disk(i: usize) -> Disk {
        Disk {
            dev: format!("nvme{i}n1"),
            by_id: Some(format!("/dev/disk/by-id/nvme-Disk_{i}")),
            model: "Test".into(),
            size: 2_000_000_000_000,
            kind: DiskKind::Nvme,
            holds: "Empty".into(),
            has_data: false,
            in_use: vec![],
            installer: false,
        }
    }

    fn zen5() -> Machine {
        let flags = [LEVEL2, LEVEL3, LEVEL4].concat().join(" ");
        let info = format!(
            "vendor_id\t: AuthenticAMD\ncpu family\t: 26\nmodel\t\t: 68\nflags\t\t: {flags}\n"
        );
        parse_machine(&info, Arch::X86_64, "Desktop", &[])
    }

    fn choices(n: usize) -> Choices {
        let mut c = Choices::default();
        c.operator.set_full_name("Ada \"Countess\" Lovelace".into());
        c.operator.host_name = "analytical".into();
        c.operator.password = Secret::new("correct horse battery staple");
        c.operator.password2 = c.operator.password.clone();
        for i in 0..n {
            c.storage.toggle(&format!("/dev/disk/by-id/nvme-Disk_{i}"));
        }
        c
    }

    fn generate(c: &Choices, disks: &[Disk], m: &Machine, found: &Found) -> String {
        Input {
            choices: c,
            disks,
            machine: m,
            found,
            host_id: "1a2b3c4d",
            facter: true,
            nonfree: false,
        }
        .host_nix()
    }

    #[test]
    fn strings_and_attributes_are_quoted_for_nix() {
        assert_eq!(nix_str(r#"a "b" \ ${c} $d"#), r#""a \"b\" \\ \${c} $d""#);
        assert_eq!(nix_attr("ada"), "ada");
        assert_eq!(nix_attr("or"), "\"or\"");
        assert_eq!(nix_attr("_x-1"), "_x-1");
    }

    #[test]
    fn each_layout_uses_the_matching_helper() {
        let disks: Vec<Disk> = (0..6).map(disk).collect();
        let m = zen5();
        let f = Found::default();
        let one = generate(&choices(1), &disks, &m, &f);
        assert!(one.contains(
            r#"sketch.storage.vdevs = sketch.lib.zfs.single "/dev/disk/by-id/nvme-Disk_0";"#
        ));
        let two = generate(&choices(2), &disks, &m, &f);
        assert!(two.contains("sketch.lib.zfs.mirror ["));
        let mut stripe = choices(2);
        stripe.storage.layout = Some(Layout::Stripe);
        assert!(generate(&stripe, &disks, &m, &f).contains("sketch.lib.zfs.stripe ["));
        let three = generate(&choices(3), &disks, &m, &f);
        assert!(three.contains("sketch.lib.zfs.raidz 1 ["));
        let four = generate(&choices(4), &disks, &m, &f);
        assert!(four.contains("sketch.lib.zfs.pool ["));
        assert!(four.contains(
            r#"(sketch.lib.zfs.vdev.mirror [ "/dev/disk/by-id/nvme-Disk_2" "/dev/disk/by-id/nvme-Disk_3" ])"#
        ));
        let mut z3 = choices(6);
        z3.storage.layout = Some(Layout::RaidZ(3));
        z3.storage.esp = EspSize::G2;
        z3.storage.usb_unlock = true;
        let s = generate(&z3, &disks, &m, &f);
        assert!(s.contains("sketch.lib.zfs.raidz 3 ["));
        assert!(s.contains(r#"sketch.storage.espSize = "2G";"#));
        assert!(s.contains("sketch.storage.usbUnlock.enable = true;"));
    }

    #[test]
    fn the_host_file_is_complete_and_escaped() {
        let disks: Vec<Disk> = (0..2).map(disk).collect();
        let s = generate(&choices(2), &disks, &zen5(), &Found::default());
        assert!(s.contains(r#"networking.hostName = "analytical";"#));
        assert!(s.contains(r#"networking.hostId = "1a2b3c4d";"#));
        assert!(s.contains(r#"description = "Ada \"Countess\" Lovelace";"#));
        assert!(s.contains("sketch.users.ada = sketch.lib.admin {"));
        assert!(s.contains(r#"sketch.kernel = "cachyos-zen4";"#));
        assert!(s.contains(r#"sketch.keyboard = { layout = "us"; };"#));
        assert!(s.contains("sketch.snapshots.keep = { hourly = 24; daily = 14; weekly = 8; };"));
        assert!(s.contains(r#"system.stateVersion = "26.11";"#));
        assert!(!s.contains("timeZone"));
        assert!(!s.contains("correct horse"));
        assert_eq!(s.matches('{').count(), s.matches('}').count());
    }

    #[test]
    fn the_kernel_follows_the_cpu() {
        let disks: Vec<Disk> = (0..1).map(disk).collect();
        let mut c = choices(1);
        c.kernel = Some(Kernel::CachyV4);
        let old = parse_machine(
            &format!(
                "vendor_id\t: GenuineIntel\ncpu family\t: 6\nmodel\t\t: 58\nflags\t\t: {}\n",
                LEVEL2.join(" ")
            ),
            Arch::X86_64,
            "",
            &[],
        );
        let s = generate(&c, &disks, &old, &Found::default());
        assert!(s.contains(r#"sketch.kernel = "cachyos-x86-64-v2";"#));
        let spark = parse_machine(
            "Features\t: fp asimd\n",
            Arch::Aarch64,
            "NVIDIA DGX Spark",
            &[],
        );
        let s = generate(&c, &disks, &spark, &Found::default());
        assert!(s.contains(r#"sketch.kernel = "nvidia-gb10";"#));
    }

    #[test]
    fn secrets_stay_out_of_nix_and_go_to_files() {
        let disks: Vec<Disk> = (0..1).map(disk).collect();
        let mut c = choices(1);
        c.operator.root = Root::Same;
        c.network.wifi = Some("Atelier; 2".into());
        c.network.psk = Secret::new("atelier-wifi-2026");
        c.network.vpn.source = WgSource::Paste;
        c.network.vpn.kill = Some(KillSwitch::Block);
        c.network.vpn.text = "[Interface]\nPrivateKey = yAnz5TF+lXXJte14tji3zlMNq+hd2rYUIgJBgB3fBmk=\nAddress = 10.66.0.2/32\n[Peer]\nPublicKey = xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=\nAllowedIPs = 0.0.0.0/0\nEndpoint = vpn.example.net:51820\n".into();
        c.backup.target = Target::GoogleDrive;
        c.backup.signed_in = Some(SignIn {
            account: "ada@example.com".into(),
            token: Secret::new("[gdrive]\ntype = drive\n"),
        });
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
                    dev: "enp5s0".into(),
                    kind: IfaceKind::Ethernet,
                    hw: String::new(),
                    state: String::new(),
                    connected: true,
                },
            ],
            nets: vec![WifiNet {
                ssid: "Atelier; 2".into(),
                strength: 90,
                freq_mhz: 5955,
                security: Security::Wpa3,
            }],
        };
        let m = zen5();
        let input = Input {
            choices: &c,
            disks: &disks,
            machine: &m,
            found: &found,
            host_id: "1a2b3c4d",
            facter: true,
            nonfree: false,
        };
        let nix = input.host_nix();
        assert!(nix.contains("sketch.vpn.killSwitch = true;"));
        assert!(nix.contains(r#"preset = "google-drive";"#));
        assert!(!nix.contains("atelier-wifi-2026") && !nix.contains("yAnz5TF"));
        let files = input.secret_files();
        let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        assert!(paths.contains(&"/persist/secrets/ada.hash"));
        assert!(paths.contains(&"/persist/secrets/root.hash"));
        assert!(paths.contains(&"/persist/secrets/backup-remote.key"));
        assert!(paths.contains(&"/persist/secrets/rclone.conf"));
        assert!(
            paths.contains(
                &"/persist/etc/NetworkManager/system-connections/Wired enp5s0.nmconnection"
            )
        );
        assert!(files.iter().all(|f| f.mode == 0o600));
        let wifi = files
            .iter()
            .find(|f| f.path.ends_with("Atelier; 2.nmconnection"))
            .unwrap();
        let Data::Secret(body) = &wifi.data else {
            panic!("not a secret")
        };
        assert!(body.expose().contains("key-mgmt=sae"));
        // An SSID with ';' is written as bytes.
        assert!(body.expose().contains("ssid=65;116;"));
        let wg = files
            .iter()
            .find(|f| f.path.ends_with("wireguard.nmconnection"))
            .unwrap();
        let Data::Secret(body) = &wg.data else {
            panic!("not a secret")
        };
        assert!(
            body.expose()
                .contains("[wireguard-peer.xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=]")
        );
        assert!(body.expose().contains("[ipv6]\nmethod=disabled"));
    }

    #[test]
    fn the_hardware_is_described_by_facter_or_a_generic_file() {
        let disks: Vec<Disk> = (0..1).map(disk).collect();
        let c = choices(1);
        let m = zen5();
        let found = Found::default();
        let mut input = Input {
            choices: &c,
            disks: &disks,
            machine: &m,
            found: &found,
            host_id: "1a2b3c4d",
            facter: true,
            nonfree: false,
        };
        let s = input.host_nix();
        assert!(s.contains("hardware.facter.reportPath = ./facter.json;"));
        assert!(!s.contains("hardware.nix") && !s.contains("drivers.nonfree"));
        input.nonfree = true;
        let g = input.host_nix_with(false);
        assert!(g.contains("imports = [ ./hardware.nix ];"));
        assert!(!g.contains("facter"));
        assert!(g.contains("sketch.drivers.nonfree = true;"));
    }

    #[test]
    fn uuids_are_version_4() {
        let u = uuid();
        assert_eq!(u.len(), 36);
        assert_eq!(u.chars().nth(14), Some('4'));
    }
}
