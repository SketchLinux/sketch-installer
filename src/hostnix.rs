//! The host as a typed model, and the Nix the installer renders from it.
//!
//! The root helper builds the new system only from this model: it checks
//! every field by type, list and character set, and renders
//! `hosts/<name>/default.nix` itself, so no Nix text from the installer's
//! screens ever reaches a root build. The screens render the same model to
//! show the host file.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::model::backup::{MAX_DAILY, MAX_HOURLY, MAX_MONTHLY, MAX_WEEKLY};
use crate::model::disks::Layout;
use crate::model::operator::{host_name_problem, user_name_problem};

/// `system.stateVersion` of new installs.
pub const STATE_VERSION: &str = "26.11";

/// The kernels of the distribution (`sketch.kernel`).
pub const KERNELS: &[&str] = &[
    "upstream",
    "cachyos-x86-64-v2",
    "cachyos-x86-64-v3",
    "cachyos-x86-64-v4",
    "cachyos-zen4",
    "nvidia-gb10",
    "snapdragon-x",
];

/// The backup presets of the distribution.
pub const PRESETS: &[&str] = &["proton-drive", "google-drive", "onedrive", "dropbox"];

pub const SECRETS: &str = "/persist/secrets";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LayoutKind {
    Single,
    Stripe,
    Mirror,
    Raidz1,
    Raidz2,
    Raidz3,
    Raid10,
}

impl LayoutKind {
    pub fn from_layout(l: Layout) -> Self {
        match l {
            Layout::Single => LayoutKind::Single,
            Layout::Stripe => LayoutKind::Stripe,
            Layout::Mirror => LayoutKind::Mirror,
            Layout::RaidZ(1) => LayoutKind::Raidz1,
            Layout::RaidZ(2) => LayoutKind::Raidz2,
            Layout::RaidZ(_) => LayoutKind::Raidz3,
            Layout::Raid10 => LayoutKind::Raid10,
        }
    }

    fn layout(self) -> Layout {
        match self {
            LayoutKind::Single => Layout::Single,
            LayoutKind::Stripe => Layout::Stripe,
            LayoutKind::Mirror => Layout::Mirror,
            LayoutKind::Raidz1 => Layout::RaidZ(1),
            LayoutKind::Raidz2 => Layout::RaidZ(2),
            LayoutKind::Raidz3 => Layout::RaidZ(3),
            LayoutKind::Raid10 => Layout::Raid10,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Esp {
    #[serde(rename = "1G")]
    G1,
    #[serde(rename = "2G")]
    G2,
    #[serde(rename = "4G")]
    G4,
}

impl Esp {
    pub fn nix(self) -> &'static str {
        match self {
            Esp::G1 => "1G",
            Esp::G2 => "2G",
            Esp::G4 => "4G",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Keyboard {
    pub layout: String,
    pub variant: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Storage {
    pub layout: LayoutKind,
    /// By-id paths, in pick order.
    pub disks: Vec<String>,
    pub esp: Esp,
    pub usb_unlock: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshots {
    pub hourly: u32,
    pub daily: u32,
    pub weekly: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoteBackup {
    pub preset: Option<String>,
    pub repository: String,
    /// The target signs in with rclone (rclone.conf in /persist/secrets).
    pub rclone: bool,
    /// The target reads its keys from an environment file in /persist/secrets.
    pub environment: bool,
    pub daily: u32,
    pub weekly: u32,
    pub monthly: u32,
}

/// Everything the host file says, as data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostModel {
    pub host: String,
    /// 8 lower-case hex digits.
    pub host_id: String,
    pub user: String,
    pub full_name: String,
    pub keyboard: Keyboard,
    /// `None`: the time zone follows the location.
    pub time_zone: Option<String>,
    pub locale: String,
    pub storage: Storage,
    pub kernel: String,
    pub nonfree: bool,
    pub kill_switch: Option<bool>,
    pub snapshots: Snapshots,
    pub backup: Option<RemoteBackup>,
}

fn bad(field: &str, why: &str) -> Error {
    Error::Invalid(format!("the host description: {field} {why}"))
}

fn chars_in(s: &str, extra: &str) -> bool {
    s.chars()
        .all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
}

/// A path under /dev/disk/by-id.
pub fn by_id(p: &str) -> bool {
    let name = p.strip_prefix("/dev/disk/by-id/").unwrap_or_default();
    !name.is_empty() && name.len() <= 200 && chars_in(name, "._:+@-")
}

impl HostModel {
    /// Checks every field by type, list and character set.
    pub fn validate(&self) -> Result<()> {
        if let Some(p) = host_name_problem(&self.host) {
            return Err(bad("host", &p));
        }
        if self.host_id.len() != 8
            || !self
                .host_id
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
        {
            return Err(bad("host_id", "is not 8 lower-case hex digits"));
        }
        if let Some(p) = user_name_problem(&self.user) {
            return Err(bad("user", &p));
        }
        let name = self.full_name.trim();
        if name.is_empty() || name.chars().count() > 128 || name.chars().any(char::is_control) {
            return Err(bad(
                "full_name",
                "must be 1 to 128 characters without control characters",
            ));
        }
        let kb = &self.keyboard;
        if !(2..=8).contains(&kb.layout.len()) || !kb.layout.chars().all(|c| c.is_ascii_lowercase())
        {
            return Err(bad("keyboard.layout", "must be 2 to 8 letters a-z"));
        }
        if kb.variant.len() > 32 || !chars_in(&kb.variant, "_-") {
            return Err(bad(
                "keyboard.variant",
                "must be at most 32 of a-z, 0-9, _ and -",
            ));
        }
        if let Some(z) = &self.time_zone
            && (z.is_empty()
                || z.len() > 64
                || z.starts_with('/')
                || z.contains("..")
                || !chars_in(z, "_+/-"))
        {
            return Err(bad("time_zone", "is not a time zone name"));
        }
        if self.locale.is_empty() || self.locale.len() > 32 || !chars_in(&self.locale, "_.@-") {
            return Err(bad("locale", "is not a locale name"));
        }
        let s = &self.storage;
        if s.disks.is_empty() || s.disks.len() > 16 || s.disks.iter().any(|d| !by_id(d)) {
            return Err(bad(
                "storage.disks",
                "must be 1 to 16 paths under /dev/disk/by-id",
            ));
        }
        let mut ids: Vec<&String> = s.disks.iter().collect();
        ids.sort();
        ids.dedup();
        if ids.len() != s.disks.len() {
            return Err(bad("storage.disks", "names a disk twice"));
        }
        if let Some(why) = s.layout.layout().misfit(s.disks.len()) {
            return Err(bad("storage.layout", &why));
        }
        if !KERNELS.contains(&self.kernel.as_str()) {
            return Err(bad("kernel", "is not a kernel of the distribution"));
        }
        let k = &self.snapshots;
        if k.hourly > MAX_HOURLY || k.daily > MAX_DAILY || k.weekly > MAX_WEEKLY {
            return Err(bad("snapshots", "are more than the counters allow"));
        }
        if let Some(b) = &self.backup {
            if b.preset.as_deref().is_some_and(|p| !PRESETS.contains(&p)) {
                return Err(bad("backup.preset", "is not a preset of the distribution"));
            }
            if b.repository.is_empty()
                || b.repository.len() > 512
                || b.repository.chars().any(char::is_control)
            {
                return Err(bad(
                    "backup.repository",
                    "must be 1 to 512 characters without control characters",
                ));
            }
            if b.daily > MAX_DAILY || b.weekly > MAX_WEEKLY || b.monthly > MAX_MONTHLY {
                return Err(bad("backup", "keeps more than the counters allow"));
            }
        }
        Ok(())
    }
}

/// A Nix string literal. Inside double quotes only `\`, `"` and `${` are
/// special; they are escaped, and so are line breaks and tabs.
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

/// Sheet 1: region, machine name and the first account.
pub fn operator_lines(m: &HostModel) -> Vec<String> {
    let mut v = vec![format!("networking.hostName = {};", nix_str(&m.host))];
    let variant = if m.keyboard.variant.is_empty() {
        String::new()
    } else {
        format!(" variant = {};", nix_str(&m.keyboard.variant))
    };
    v.push(format!(
        "sketch.keyboard = {{ layout = {};{variant} }};",
        nix_str(&m.keyboard.layout)
    ));
    match &m.time_zone {
        Some(z) => v.push(format!("sketch.timeZone = {};", nix_str(z))),
        None => v.push("# sketch.timeZone unset: follows the location".into()),
    }
    if m.locale != "en_US.UTF-8" {
        v.push(format!("i18n.defaultLocale = {};", nix_str(&m.locale)));
    }
    v.push(String::new());
    v.push(format!(
        "sketch.users.{} = sketch.lib.admin {{",
        nix_attr(&m.user)
    ));
    v.push(format!("  description = {};", nix_str(m.full_name.trim())));
    v.push("};".into());
    v
}

/// Sheet 2: the pool.
pub fn storage_lines(m: &HostModel) -> Vec<String> {
    let s = &m.storage;
    if s.disks.is_empty() {
        return vec!["# no disk chosen yet".into()];
    }
    let quoted: Vec<String> = s.disks.iter().map(|p| nix_str(p)).collect();
    let mut v = Vec::new();
    match s.layout {
        LayoutKind::Single => {
            let first = quoted.first().cloned().unwrap_or_default();
            v.push(format!(
                "sketch.storage.vdevs = sketch.lib.zfs.single {first};"
            ));
        }
        LayoutKind::Raid10 => {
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
                LayoutKind::Mirror => "mirror",
                LayoutKind::Raidz1 => "raidz 1",
                LayoutKind::Raidz2 => "raidz 2",
                LayoutKind::Raidz3 => "raidz 3",
                _ => "stripe",
            };
            v.push(format!("sketch.storage.vdevs = sketch.lib.zfs.{f} ["));
            v.extend(quoted.iter().map(|q| format!("  {q}")));
            v.push("];".into());
        }
    }
    if s.esp != Esp::G1 {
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

pub fn kernel_lines(m: &HostModel, facter: bool) -> Vec<String> {
    let mut v = vec![format!("sketch.kernel = {};", nix_str(&m.kernel))];
    if facter {
        v.push("hardware.facter.reportPath = ./facter.json;".into());
    }
    if m.nonfree {
        v.push("sketch.drivers.nonfree = true;".into());
    }
    v
}

pub fn vpn_lines(m: &HostModel) -> Vec<String> {
    m.kill_switch
        .map(|k| format!("sketch.vpn.killSwitch = {k};"))
        .into_iter()
        .collect()
}

pub fn backup_lines(m: &HostModel) -> Vec<String> {
    let k = m.snapshots;
    let mut v = vec![format!(
        "sketch.snapshots.keep = {{ hourly = {}; daily = {}; weekly = {}; }};",
        k.hourly, k.daily, k.weekly
    )];
    let Some(b) = &m.backup else { return v };
    v.push("services.sketch-backup.targets.remote = {".into());
    if let Some(p) = &b.preset {
        v.push(format!("  preset = {};", nix_str(p)));
    }
    v.push(format!("  repository = {};", nix_str(&b.repository)));
    v.push(format!(
        "  passwordFile = {};",
        nix_str(&format!("{SECRETS}/backup-remote.key"))
    ));
    if b.rclone {
        v.push(format!(
            "  rcloneConfigFile = {};",
            nix_str(&format!("{SECRETS}/rclone.conf"))
        ));
    }
    if b.environment {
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
        nix_str(&format!("--keep-daily {}", b.daily)),
        nix_str(&format!("--keep-weekly {}", b.weekly)),
        nix_str(&format!("--keep-monthly {}", b.monthly))
    ));
    v.push("};".into());
    v
}

/// The whole host file, with the hardware described by facter.json or by a
/// generic hardware.nix.
pub fn render(m: &HostModel, facter: bool) -> String {
    let mut v = vec![
        format!(
            "# hosts/{}/default.nix — written by the Sketch installer",
            m.host
        ),
        "{ sketch, ... }:".to_string(),
        "{".to_string(),
    ];
    if !facter {
        v.push("  imports = [ ./hardware.nix ];".to_string());
        v.push(String::new());
    }
    let mut ops = operator_lines(m).into_iter();
    // networking.hostName first, then the host id, then the rest.
    if let Some(first) = ops.next() {
        v.push(format!("  {first}"));
    }
    v.push(format!("  networking.hostId = {};", nix_str(&m.host_id)));
    let indent = |l: String| if l.is_empty() { l } else { format!("  {l}") };
    v.extend(ops.filter(|l| !l.starts_with('#')).map(indent));
    v.push(String::new());
    v.extend(storage_lines(m).into_iter().map(indent));
    v.push(String::new());
    v.extend(kernel_lines(m, facter).into_iter().map(indent));
    v.extend(vpn_lines(m).into_iter().map(indent));
    v.extend(backup_lines(m).into_iter().map(indent));
    v.push(String::new());
    v.push(format!(
        "  system.stateVersion = {};",
        nix_str(STATE_VERSION)
    ));
    v.push("}".to_string());
    v.join("\n") + "\n"
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn model() -> HostModel {
        HostModel {
            host: "analytical".into(),
            host_id: "1a2b3c4d".into(),
            user: "ada".into(),
            full_name: "Ada Lovelace".into(),
            keyboard: Keyboard {
                layout: "us".into(),
                variant: String::new(),
            },
            time_zone: Some("Europe/London".into()),
            locale: "en_GB.UTF-8".into(),
            storage: Storage {
                layout: LayoutKind::Mirror,
                disks: vec![
                    "/dev/disk/by-id/nvme-A".into(),
                    "/dev/disk/by-id/nvme-B".into(),
                ],
                esp: Esp::G1,
                usb_unlock: false,
            },
            kernel: "cachyos-zen4".into(),
            nonfree: false,
            kill_switch: Some(true),
            snapshots: Snapshots {
                hourly: 24,
                daily: 14,
                weekly: 8,
            },
            backup: Some(RemoteBackup {
                preset: Some("google-drive".into()),
                repository: "rclone:gdrive:Sketch/analytical".into(),
                rclone: true,
                environment: false,
                daily: 7,
                weekly: 4,
                monthly: 6,
            }),
        }
    }

    /// The text outside string literals of a rendered file: what Nix
    /// evaluates as code.
    fn code_outside_strings(nix: &str) -> String {
        let mut out = String::new();
        let mut in_str = false;
        let mut chars = nix.chars();
        while let Some(c) = chars.next() {
            match (in_str, c) {
                (true, '\\') => {
                    chars.next();
                }
                (true, '"') => in_str = false,
                (true, _) => {}
                (false, '"') => in_str = true,
                (false, c) => out.push(c),
            }
        }
        out
    }

    #[test]
    fn a_valid_model_renders_and_validates() {
        let m = model();
        m.validate().unwrap();
        let s = render(&m, true);
        assert!(s.contains("sketch.lib.zfs.mirror ["));
        assert!(s.contains("hardware.facter.reportPath = ./facter.json;"));
        assert!(s.contains("sketch.vpn.killSwitch = true;"));
        assert!(render(&m, false).contains("imports = [ ./hardware.nix ];"));
    }

    #[test]
    fn injection_attempts_in_strings_render_inert() {
        let attacks = [
            "\"; system.activationScripts.x = \"rm -rf /\"; \"",
            "${builtins.readFile /etc/shadow}",
            "'' + builtins.exec [ \"sh\" ] + ''",
            "a\\\"; boot.kernelParams = [ \"init=/bin/sh\" ]; #",
            "line\nsystem.activationScripts.y = \"x\";",
        ];
        let clean = code_outside_strings(&render(&model(), true));
        for a in attacks {
            let mut m = model();
            m.full_name = a.to_string();
            m.backup = m.backup.map(|b| RemoteBackup {
                repository: a.to_string(),
                ..b
            });
            let code = code_outside_strings(&render(&m, true));
            assert_eq!(code, clean, "{a:?} changed the code of the host file");
        }
    }

    #[test]
    fn fields_are_checked() {
        let check = |f: &dyn Fn(&mut HostModel)| {
            let mut m = model();
            f(&mut m);
            m.validate()
        };
        assert!(check(&|m| m.host = "a b".into()).is_err());
        assert!(check(&|m| m.host_id = "XYZ".into()).is_err());
        assert!(check(&|m| m.user = "root".into()).is_err());
        assert!(check(&|m| m.full_name = "a\u{0}b".into()).is_err());
        assert!(check(&|m| m.keyboard.layout = "us\"".into()).is_err());
        assert!(check(&|m| m.time_zone = Some("../../etc/shadow".into())).is_err());
        assert!(check(&|m| m.locale = "en US".into()).is_err());
        assert!(check(&|m| m.storage.disks = vec!["/dev/sda".into(), "/dev/sdb".into()]).is_err());
        assert!(
            check(&|m| m.storage.disks.truncate(1)).is_err(),
            "a mirror of one disk"
        );
        assert!(check(&|m| m.kernel = "linux-evil".into()).is_err());
        assert!(check(&|m| m.snapshots.hourly = 100_000).is_err());
        assert!(
            check(&|m| m.backup = m.backup.clone().map(|b| RemoteBackup {
                preset: Some("x".into()),
                ..b
            }))
            .is_err()
        );
    }

    #[test]
    fn unknown_fields_and_nix_text_are_refused() {
        let json = serde_json::to_value(model()).unwrap();
        let mut extra = json.clone();
        extra["host_nix"] = serde_json::json!("{ system.activationScripts.x = \"\"; }");
        assert!(serde_json::from_value::<HostModel>(extra).is_err());
        let mut nested = json.clone();
        nested["storage"]["script"] = serde_json::json!("/nix/store/x");
        assert!(serde_json::from_value::<HostModel>(nested).is_err());
        let mut wrong = json;
        wrong["storage"]["layout"] = serde_json::json!("raidz9");
        assert!(serde_json::from_value::<HostModel>(wrong).is_err());
    }
}
