//! Sheet 3, graphics, accelerators and platform rules: the devices and the
//! SMBIOS data of the hardware report (nixos-facter), matched against the
//! distribution's tables `hardware/graphics.toml`, `accelerators.toml` and
//! `platforms.toml`. The format of the tables is in docs/hardware-rules.md;
//! the matching follows the distribution's `lib/hardware.nix`, so the sheet
//! shows what the installed system will do. No driver and no model is named
//! in this code.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::Value;

use crate::error::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DevKind {
    Gpu,
    Npu,
}

/// A device of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub index: u64,
    pub name: String,
    /// PCI vendor and device ids, when it is a PCI device.
    pub pci: Option<(u64, u64)>,
    /// Devicetree compatible strings.
    pub compatible: Vec<String>,
    /// PCI class, subclass and programming interface as hex digits
    /// ("030000"), or fewer when the report has fewer, or "".
    pub class: String,
    pub slot: String,
    /// The kernel driver bound now, or "none".
    pub driver: String,
}

impl Device {
    /// `vendor:device` in hex, or the first compatible string.
    pub fn id(&self) -> String {
        match (self.pci, self.compatible.first()) {
            (Some((v, d)), _) => format!("{v:04x}:{d:04x}"),
            (None, Some(c)) => c.clone(),
            (None, None) => "unknown".into(),
        }
    }

    pub fn is_display(&self) -> bool {
        self.class.starts_with("03")
    }

    /// Graphics rules apply to display controllers and devicetree devices.
    fn graphics(&self) -> bool {
        self.is_display() || !self.compatible.is_empty()
    }

    /// Accelerator rules apply to classes 11 and 12 and devicetree devices.
    fn accelerator(&self) -> bool {
        self.class.starts_with("11") || self.class.starts_with("12") || !self.compatible.is_empty()
    }
}

/// The machine model, from SMBIOS.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Dmi {
    pub vendor: String,
    pub product: String,
    /// Chassis types as the SMBIOS specification names them, lower case.
    pub chassis: Vec<String>,
}

/// What the installer uses of a nixos-facter report, and the report itself.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    pub devices: Vec<Device>,
    pub dmi: Option<Dmi>,
    /// The report as nixos-facter wrote it, for `facter.json`.
    pub json: String,
}

/// SMBIOS chassis types by number. hwinfo names them only up to 25 (and
/// calls 9 "LapTop"), so the names are the specification's, as the
/// distribution uses them.
const CHASSIS: [&str; 37] = [
    "",
    "other",
    "unknown",
    "desktop",
    "low profile desktop",
    "pizza box",
    "mini tower",
    "tower",
    "portable",
    "laptop",
    "notebook",
    "hand held",
    "docking station",
    "all in one",
    "sub notebook",
    "space-saving",
    "lunch box",
    "main server chassis",
    "expansion chassis",
    "subchassis",
    "bus expansion chassis",
    "peripheral chassis",
    "raid chassis",
    "rack mount chassis",
    "sealed-case pc",
    "multi-system chassis",
    "compact pci",
    "advancedtca",
    "blade",
    "blade enclosure",
    "tablet",
    "convertible",
    "detachable",
    "iot gateway",
    "embedded pc",
    "mini pc",
    "stick pc",
];

/// The value of an id of the report (`{ hex, name, value }`).
fn id_value(v: Option<&Value>) -> Option<u64> {
    v?.get("value").and_then(Value::as_u64)
}

fn id_name(v: Option<&Value>) -> Option<String> {
    v?.get("name").and_then(Value::as_str).map(str::to_string)
}

/// The compatible strings of an alias `of:N<name>T<type>C<compatible>C<compatible>…`.
pub fn compatibles(alias: &str) -> Vec<String> {
    if !alias.starts_with("of:") {
        return Vec::new();
    }
    let after_type = alias.split('T').skip(1).collect::<Vec<_>>().join("T");
    after_type.split('C').skip(1).map(str::to_string).collect()
}

/// Reads a nixos-facter report. Every device is listed once (the report
/// lists a device under each of its classes).
pub fn parse_facter(json: &str) -> Result<Report> {
    let v: Value = serde_json::from_str(json)
        .map_err(|e| Error::Probe(format!("The hardware report could not be read: {e}")))?;
    let hw = v
        .get("hardware")
        .and_then(Value::as_object)
        .ok_or_else(|| Error::Probe("The hardware report has no hardware section.".into()))?;
    let mut by_index: BTreeMap<u64, Device> = BTreeMap::new();
    for items in hw.values().filter_map(Value::as_array) {
        for d in items {
            let Some(index) = d.get("index").and_then(Value::as_u64) else {
                continue;
            };
            // Class, subclass and programming interface, as the distribution reads them.
            let class = match (
                id_value(d.get("base_class")),
                id_value(d.get("sub_class")),
                id_value(d.get("pci_interface")),
            ) {
                (Some(b), Some(s), Some(i)) => format!("{b:02x}{s:02x}{i:02x}"),
                (Some(b), Some(s), None) => format!("{b:02x}{s:02x}"),
                (Some(b), None, _) => format!("{b:02x}"),
                _ => String::new(),
            };
            let compatible = match d.get("compatible") {
                Some(Value::String(c)) => vec![c.clone()],
                Some(Value::Array(a)) => a
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect(),
                _ => compatibles(
                    d.get("module_alias")
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                ),
            };
            let slot = d
                .get("sysfs_bus_id")
                .or_else(|| d.get("sysfs_id"))
                .and_then(Value::as_str)
                .map_or_else(|| format!("index {index}"), str::to_string);
            let model = d.get("model").and_then(Value::as_str).map(str::to_string);
            let dev_name = id_name(d.get("device"))
                .or(model)
                .or_else(|| compatible.first().cloned())
                .unwrap_or_else(|| "Unknown device".into());
            let name = match id_name(d.get("vendor")) {
                Some(v) if !dev_name.contains(&v) => format!("{v} {dev_name}"),
                _ => dev_name,
            };
            let pci = id_value(d.get("vendor")).zip(id_value(d.get("device")));
            by_index.entry(index).or_insert(Device {
                index,
                name,
                pci,
                compatible,
                class,
                slot,
                driver: d
                    .get("driver")
                    .and_then(Value::as_str)
                    .unwrap_or("none")
                    .to_string(),
            });
        }
    }
    let dmi = v.get("smbios").map(|s| {
        let text = |k: &str| {
            s.get("system")
                .and_then(|x| x.get(k))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_string()
        };
        let list: Vec<&Value> = match s.get("chassis") {
            Some(Value::Array(a)) => a.iter().collect(),
            Some(c) => vec![c],
            None => Vec::new(),
        };
        let chassis = list
            .iter()
            .filter_map(|c| id_value(c.get("chassis_type")))
            .filter_map(|n| usize::try_from(n).ok().and_then(|n| CHASSIS.get(n)))
            .filter(|n| !n.is_empty())
            .map(|n| n.to_string())
            .collect();
        Dmi {
            vendor: text("manufacturer"),
            product: text("product"),
            chassis,
        }
    });
    Ok(Report {
        devices: by_index.into_values().collect(),
        dmi,
        json: json.to_string(),
    })
}

/// A glob: `*` matches any run of characters; the whole string must match.
pub fn glob(pattern: &str, s: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == s;
    }
    let mut rest = s;
    let last = parts.len() - 1;
    for (i, p) in parts.iter().enumerate() {
        if i == 0 {
            match rest.strip_prefix(p) {
                Some(r) => rest = r,
                None => return false,
            }
        } else if i == last {
            return rest.ends_with(p);
        } else if !p.is_empty() {
            match rest.find(p) {
                Some(at) => rest = rest.get(at + p.len()..).unwrap_or_default(),
                None => return false,
            }
        }
    }
    true
}

fn hex(s: &str) -> Option<u64> {
    u64::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok()
}

/// What a device rule matches. Every key that is set must match.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DeviceMatch {
    pub vendor: Option<String>,
    pub devices: Option<Vec<String>>,
    pub device_min: Option<String>,
    pub device_max: Option<String>,
    pub class: Option<Vec<String>>,
    pub compatible: Option<Vec<String>>,
}

impl DeviceMatch {
    pub fn matches(&self, d: &Device) -> bool {
        let named = self.vendor.is_some()
            || self.devices.is_some()
            || self.class.is_some()
            || self.compatible.is_some();
        let vendor = d.pci.map(|p| p.0);
        let device = d.pci.map(|p| p.1);
        named
            && self
                .vendor
                .as_deref()
                .is_none_or(|v| vendor.is_some() && vendor == hex(v))
            && self
                .devices
                .as_ref()
                .is_none_or(|l| device.is_some_and(|x| l.iter().any(|y| hex(y) == Some(x))))
            && self
                .device_min
                .as_deref()
                .is_none_or(|m| device.is_some_and(|x| hex(m).is_some_and(|m| x >= m)))
            && self
                .device_max
                .as_deref()
                .is_none_or(|m| device.is_some_and(|x| hex(m).is_some_and(|m| x <= m)))
            && self
                .class
                .as_ref()
                .is_none_or(|l| l.iter().any(|p| d.class.starts_with(&p.to_lowercase())))
            && self
                .compatible
                .as_ref()
                .is_none_or(|l| l.iter().any(|g| d.compatible.iter().any(|c| glob(g, c))))
    }
}

/// A rule of `graphics.toml` or `accelerators.toml`.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DeviceRule {
    pub id: String,
    #[serde(default = "yes")]
    pub free: bool,
    #[serde(default)]
    pub priority: i64,
    /// The device works only with this rule.
    #[serde(default)]
    pub required: bool,
    /// What the rule sets up, in a few words.
    pub sets: String,
    /// For a non-free rule: what is installed.
    pub package: Option<String>,
    #[serde(rename = "match")]
    pub matches: DeviceMatch,
    /// The GPU is part of the CPU (for PRIME offload).
    #[serde(default)]
    pub integrated: bool,
    // Read only by the distribution; parsed so that their types are checked.
    pub settings: Option<toml::Table>,
    pub packages: Option<Vec<String>>,
    pub graphics_packages: Option<Vec<String>>,
    pub nvidia_package: Option<String>,
}

fn yes() -> bool {
    true
}

/// What a platform rule matches.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PlatformMatch {
    /// Globs on the SMBIOS system manufacturer and product name.
    pub vendor: Option<String>,
    pub product: Option<String>,
    /// Chassis types, as the SMBIOS specification names them.
    pub chassis: Option<Vec<String>>,
    /// PCI ids `vendor:device`, hex; any of them present.
    pub pci: Option<Vec<String>>,
    /// Prefixes of the six-digit hex class, subclass and programming
    /// interface; a device of one of them present.
    pub pci_class: Option<Vec<String>>,
}

/// A rule of `platforms.toml`: free; every matching rule applies.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PlatformRule {
    pub id: String,
    pub sets: String,
    /// Why a workaround is needed.
    pub reason: Option<String>,
    /// The nixos-hardware module the rule imports.
    pub nixos_hardware: Option<String>,
    #[serde(rename = "match")]
    pub matches: PlatformMatch,
    // Read only by the distribution.
    pub settings: Option<toml::Table>,
    pub packages: Option<Vec<String>>,
}

impl PlatformRule {
    pub fn matches(&self, r: &Report) -> bool {
        let m = &self.matches;
        if *m == PlatformMatch::default() {
            return false;
        }
        let dmi = r.dmi.clone().unwrap_or_default();
        let pci: Vec<String> = r
            .devices
            .iter()
            .filter(|d| d.pci.is_some())
            .map(Device::id)
            .collect();
        m.vendor
            .as_deref()
            .is_none_or(|g| !dmi.vendor.is_empty() && glob(g, &dmi.vendor))
            && m.product
                .as_deref()
                .is_none_or(|g| !dmi.product.is_empty() && glob(g, &dmi.product))
            && m.chassis
                .as_ref()
                .is_none_or(|l| dmi.chassis.iter().any(|c| l.contains(c)))
            && m.pci
                .as_ref()
                .is_none_or(|l| l.iter().any(|x| pci.contains(&x.to_lowercase())))
            && m.pci_class.as_ref().is_none_or(|l| {
                r.devices.iter().any(|d| {
                    l.iter()
                        .any(|p| !d.class.is_empty() && d.class.starts_with(&p.to_lowercase()))
                })
            })
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeviceFile {
    #[serde(default)]
    rule: Vec<DeviceRule>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlatformFile {
    #[serde(default)]
    rule: Vec<PlatformRule>,
}

/// The three tables, and where they came from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rules {
    pub graphics: Vec<DeviceRule>,
    pub accelerators: Vec<DeviceRule>,
    pub platforms: Vec<PlatformRule>,
    pub source: String,
}

/// Copies of the distribution's tables, used by the tests and by the dry
/// run when `--hardware-rules` is not given.
pub const BUILTIN: [(&str, &str); 3] = [
    (
        "graphics.toml",
        include_str!("../../data/hardware/graphics.toml"),
    ),
    (
        "accelerators.toml",
        include_str!("../../data/hardware/accelerators.toml"),
    ),
    (
        "platforms.toml",
        include_str!("../../data/hardware/platforms.toml"),
    ),
];

fn unique<'a>(source: &str, f: &str, ids: impl Iterator<Item = &'a str>) -> Result<()> {
    let mut seen = BTreeSet::new();
    for id in ids {
        if !seen.insert(id) {
            return Err(Error::Probe(format!(
                "{source}/{f}: the id {id} is used twice"
            )));
        }
    }
    Ok(())
}

impl Rules {
    /// Parses the three tables; `get` returns the text of a table by file name.
    pub fn parse(source: &str, get: &dyn Fn(&str) -> Result<String>) -> Result<Rules> {
        let bad = |f: &str, e: String| Error::Probe(format!("{source}/{f}: {e}"));
        let devices = |f: &str| -> Result<Vec<DeviceRule>> {
            let t: DeviceFile = toml::from_str(&get(f)?).map_err(|e| bad(f, e.to_string()))?;
            if let Some(r) = t.rule.iter().find(|r| !r.free && r.package.is_none()) {
                return Err(bad(
                    f,
                    format!("the non-free rule {} needs a package", r.id),
                ));
            }
            unique(source, f, t.rule.iter().map(|r| r.id.as_str()))?;
            Ok(t.rule)
        };
        let graphics = devices("graphics.toml")?;
        let accelerators = devices("accelerators.toml")?;
        let p: PlatformFile = toml::from_str(&get("platforms.toml")?)
            .map_err(|e| bad("platforms.toml", e.to_string()))?;
        unique(
            source,
            "platforms.toml",
            p.rule.iter().map(|r| r.id.as_str()),
        )?;
        Ok(Rules {
            graphics,
            accelerators,
            platforms: p.rule,
            source: source.to_string(),
        })
    }

    pub fn builtin() -> Result<Rules> {
        Rules::parse("the installer's copy of the distribution's tables", &|f| {
            BUILTIN
                .iter()
                .find(|(n, _)| *n == f)
                .map(|(_, t)| t.to_string())
                .ok_or_else(|| Error::Bug(format!("no built-in {f}")))
        })
    }

    pub fn load(dir: &std::path::Path) -> Result<Rules> {
        Rules::parse(&dir.display().to_string(), &|f| {
            let p = dir.join(f);
            std::fs::read_to_string(&p).map_err(|e| Error::io(&p, &e))
        })
    }
}

/// The rules for one device.
#[derive(Debug, Clone, PartialEq)]
pub struct DevicePlan {
    pub kind: DevKind,
    pub device: Device,
    /// The rule that applies, if any.
    pub pick: Option<DeviceRule>,
    /// The highest non-free rule, when it is not the one that applies
    /// without proprietary drivers.
    pub nonfree: Option<DeviceRule>,
    /// The highest rule is required (the device works only with it).
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    pub devices: Vec<DevicePlan>,
    /// A non-free GPU rule and an integrated GPU rule both apply: PRIME offload.
    pub hybrid: bool,
    /// The first device a non-free rule is offered for, if any.
    pub offered: Option<usize>,
    pub required: bool,
    pub platforms: Vec<PlatformRule>,
}

impl Plan {
    /// Whether the proprietary drivers are on: the tickbox, or a required rule.
    pub fn nonfree_on(&self, ticked: bool) -> bool {
        self.required || (ticked && self.offered.is_some())
    }

    /// What the non-free rules install, for the tickbox message.
    pub fn nonfree_packages(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .devices
            .iter()
            .filter_map(|d| d.nonfree.as_ref().or(d.pick.as_ref().filter(|p| !p.free)))
            .map(|r| r.package.clone().unwrap_or_else(|| r.sets.clone()))
            .collect();
        v.dedup();
        v
    }
}

/// As the distribution chooses: the highest rule if it is required; with
/// proprietary drivers on, the highest non-free rule; else the highest free
/// rule. A tie goes to the first rule of the table. Returns the rule, the
/// highest non-free rule when that is not the rule, and whether the highest
/// rule is required.
fn choose(
    nonfree: bool,
    matches: &[&DeviceRule],
) -> (Option<DeviceRule>, Option<DeviceRule>, bool) {
    let mut sorted: Vec<&DeviceRule> = matches.to_vec();
    sorted.sort_by_key(|r| std::cmp::Reverse(r.priority));
    let first_free = sorted.iter().copied().find(|r| r.free);
    let first_nonfree = sorted.iter().copied().find(|r| !r.free);
    let required = sorted.first().is_some_and(|r| r.required);
    let rule = if required {
        sorted.first().copied()
    } else if nonfree && first_nonfree.is_some() {
        first_nonfree
    } else {
        first_free
    };
    let available = first_nonfree.filter(|n| rule.is_none_or(|r| r.id != n.id));
    (rule.cloned(), available.cloned(), required)
}

pub fn plan(report: &Report, rules: &Rules, ticked: bool) -> Plan {
    let tables = [
        (DevKind::Gpu, &rules.graphics),
        (DevKind::Npu, &rules.accelerators),
    ];
    let matching = |d: &Device, kind: DevKind, table: &[DeviceRule]| -> Vec<DeviceRule> {
        let applies = if kind == DevKind::Gpu {
            d.graphics()
        } else {
            d.accelerator()
        };
        if !applies {
            return Vec::new();
        }
        table
            .iter()
            .filter(|r| r.matches.matches(d))
            .cloned()
            .collect()
    };
    // Without the tickbox: which devices offer a non-free rule, and whether
    // one is required. A required rule turns proprietary drivers on (the
    // installer then writes sketch.drivers.nonfree), as does the tickbox.
    let mut entries: Vec<(DevKind, &Device, Vec<DeviceRule>)> = Vec::new();
    for d in &report.devices {
        for (kind, table) in tables {
            let m = matching(d, kind, table);
            if !m.is_empty() {
                entries.push((kind, d, m));
            }
        }
    }
    let base: Vec<(Option<DeviceRule>, Option<DeviceRule>, bool)> = entries
        .iter()
        .map(|(_, _, m)| choose(false, &m.iter().collect::<Vec<_>>()))
        .collect();
    let required = base.iter().any(|(_, _, r)| *r);
    let offered_any = base.iter().any(|(_, n, _)| n.is_some());
    let on = required || (ticked && offered_any);
    let mut out = Plan {
        required,
        ..Plan::default()
    };
    for ((kind, d, m), (_, nonfree, req)) in entries.iter().zip(base) {
        let (pick, _, _) = choose(on, &m.iter().collect::<Vec<_>>());
        out.devices.push(DevicePlan {
            kind: *kind,
            device: (*d).clone(),
            pick,
            nonfree,
            required: req,
        });
    }
    for d in report.devices.iter().filter(|d| d.is_display()) {
        if !out
            .devices
            .iter()
            .any(|p| p.kind == DevKind::Gpu && p.device.index == d.index)
        {
            out.devices.push(DevicePlan {
                kind: DevKind::Gpu,
                device: d.clone(),
                pick: None,
                nonfree: None,
                required: false,
            });
        }
    }
    out.offered = out.devices.iter().position(|d| d.nonfree.is_some());
    let gpus: Vec<&DeviceRule> = out
        .devices
        .iter()
        .filter(|d| d.kind == DevKind::Gpu)
        .filter_map(|d| d.pick.as_ref())
        .collect();
    out.hybrid = gpus.iter().any(|r| !r.free) && gpus.iter().any(|r| r.integrated);
    out.platforms = rules
        .platforms
        .iter()
        .filter(|r| r.matches(report))
        .cloned()
        .collect();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example reports of the distribution's checks.
    fn report(name: &str) -> Report {
        let text = match name {
            "desktop" => include_str!("../../data/reports/desktop-nvidia-amd.json"),
            "rog" => include_str!("../../data/reports/rog-flow-strix-halo.json"),
            "snapdragon" => include_str!("../../data/reports/snapdragon.json"),
            _ => include_str!("../../data/reports/laptop-intel-npu.json"),
        };
        parse_facter(text).unwrap()
    }

    fn picks(p: &Plan, kind: DevKind) -> Vec<String> {
        p.devices
            .iter()
            .filter(|d| d.kind == kind)
            .filter_map(|d| d.pick.as_ref().map(|r| r.id.clone()))
            .collect()
    }

    #[test]
    fn the_distribution_tables_parse() {
        let r = Rules::builtin().unwrap();
        assert!(!r.graphics.is_empty() && !r.accelerators.is_empty() && !r.platforms.is_empty());
        assert!(r.graphics.iter().any(|x| x.required && !x.free));
        assert!(r.graphics.iter().any(|x| x.settings.is_some()));
    }

    #[test]
    fn reports_list_each_device_once_with_chassis_names_and_compatibles() {
        let d = report("desktop");
        assert_eq!(d.devices.iter().filter(|x| x.is_display()).count(), 2);
        assert_eq!(report("rog").dmi.unwrap().chassis, vec!["detachable"]);
        let s = report("snapdragon");
        assert!(
            s.devices
                .iter()
                .any(|x| x.compatible.contains(&"qcom,adreno".to_string()))
        );
        assert_eq!(
            compatibles("of:NgpuT(null)Cqcom,adreno-43050c01Cqcom,adreno"),
            vec!["qcom,adreno-43050c01", "qcom,adreno"]
        );
        assert!(compatibles("pci:v000010DE").is_empty());
        assert!(parse_facter("{}").is_err());
    }

    #[test]
    fn free_drivers_unless_ticked_and_prime_offload_with_both() {
        let rules = Rules::builtin().unwrap();
        let free = plan(&report("desktop"), &rules, false);
        assert!(free.offered.is_some() && !free.required);
        assert!(
            free.devices
                .iter()
                .all(|d| d.pick.as_ref().is_some_and(|r| r.free))
        );
        assert!(!free.nonfree_packages().is_empty());
        let on = plan(&report("desktop"), &rules, true);
        assert!(
            on.devices
                .iter()
                .any(|d| d.pick.as_ref().is_some_and(|r| !r.free))
        );
        let laptop = plan(&report("laptop"), &rules, true);
        assert!(laptop.hybrid);
        assert!(!picks(&laptop, DevKind::Npu).is_empty());
    }

    #[test]
    fn platform_and_devicetree_rules_match() {
        let rules = Rules::builtin().unwrap();
        let ids: Vec<String> = plan(&report("rog"), &rules, false)
            .platforms
            .into_iter()
            .map(|r| r.id)
            .collect();
        assert!(
            ids.contains(&"asus-rog".to_string()) && ids.contains(&"tablet".to_string()),
            "{ids:?}"
        );
        assert!(ids.iter().any(|i| i.contains("strix-halo")), "{ids:?}");
        let sd = plan(&report("snapdragon"), &rules, false);
        assert!(!picks(&sd, DevKind::Gpu).is_empty());
        assert!(sd.offered.is_some());
    }

    #[test]
    fn a_required_rule_applies_without_the_tickbox() {
        let rules = Rules::builtin().unwrap();
        let json = r#"{"hardware":{"graphics_card":[{"index":1,"base_class":{"value":3},"sub_class":{"value":2},
            "vendor":{"value":4318},"device":{"value":11794},"sysfs_bus_id":"000f:01:00.0"}]},"smbios":{}}"#;
        let p = plan(&parse_facter(json).unwrap(), &rules, false);
        assert!(p.required && p.nonfree_on(false));
        assert!(
            p.devices
                .iter()
                .all(|d| d.pick.as_ref().is_some_and(|r| !r.free))
        );
    }

    #[test]
    fn distribution_keys_are_accepted_and_others_rejected() {
        let t = |rule: String| {
            Rules::parse("t", &move |f| {
                Ok(if f == "graphics.toml" {
                    rule.clone()
                } else {
                    String::new()
                })
            })
        };
        let base = "[[rule]]\nid='x'\nsets='y'\nmatch={vendor='10de'}\n";
        let extra = "integrated=true\nnvidia_package='production'\ngraphics_packages=['a']\npackages=['b']\n[rule.settings]\nhardware.graphics.enable=true\n";
        assert!(t(format!("{base}{extra}")).is_ok());
        assert!(t(format!("{base}new_key=1\n")).is_err());
        assert!(t(format!("{base}required='yes'\n")).is_err());
        assert!(
            t(format!("{base}free=false\n")).is_err(),
            "a non-free rule needs a package"
        );
        assert!(t(format!("{base}{base}")).is_err(), "ids are unique");
    }

    #[test]
    fn platform_rules_match_a_pci_class_with_its_interface() {
        let json = r#"{"hardware":{"usb_controller":[{"index":7,"base_class":{"value":12},"sub_class":{"value":3},
            "pci_interface":{"value":64},"vendor":{"value":32902},"device":{"value":41477}}]},"smbios":{}}"#;
        let r = parse_facter(json).unwrap();
        assert_eq!(r.devices[0].class, "0c0340");
        let rule = |class: &str| PlatformRule {
            id: "usb4".into(),
            sets: "bolt".into(),
            reason: None,
            nixos_hardware: None,
            matches: PlatformMatch {
                pci_class: Some(vec![class.into()]),
                ..Default::default()
            },
            settings: None,
            packages: None,
        };
        assert!(rule("0c0340").matches(&r));
        assert!(rule("0C03").matches(&r));
        assert!(!rule("0c0330").matches(&r));
    }

    #[test]
    fn globs_match_the_whole_string() {
        assert!(glob("ROG *", "ROG Flow Z13 GZ302EA"));
        assert!(glob("ASUSTeK*", "ASUSTeK COMPUTER INC."));
        assert!(!glob("ROG *", "The ROG"));
        assert!(glob("qcom,adreno*", "qcom,adreno-43050c01"));
        assert!(!glob("a*a", "a"));
    }
}
