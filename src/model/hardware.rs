//! Sheet 3, graphics and accelerators: the GPUs and NPUs of the hardware
//! report (nixos-facter), the machine model from SMBIOS, and the rules of the
//! distribution's tables (`hardware/graphics.toml`, `accelerators.toml`,
//! `platforms.toml`) that match them. The tables are data: no driver and no
//! model is named in this code.

use serde::Deserialize;
use serde_json::Value;

use crate::error::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DevKind {
    Gpu,
    Npu,
}

/// A GPU or an NPU of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub kind: DevKind,
    pub name: String,
    /// PCI vendor and device ids, when it is a PCI device.
    pub pci: Option<(u16, u16)>,
    /// The devicetree compatible string, when it is a platform device.
    pub compatible: Option<String>,
    /// PCI base class and sub class, as four hex digits ("0300").
    pub class: String,
    pub slot: String,
    /// The kernel driver bound now, or "none".
    pub driver: String,
}

impl Device {
    /// `vendor:device` in hex, or the compatible string.
    pub fn id(&self) -> String {
        match (self.pci, &self.compatible) {
            (Some((v, d)), _) => format!("{v:04x}:{d:04x}"),
            (None, Some(c)) => c.clone(),
            (None, None) => "unknown".into(),
        }
    }

    pub fn is_display(&self) -> bool {
        self.kind == DevKind::Gpu
    }
}

/// The machine model, from SMBIOS.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Dmi {
    pub vendor: String,
    pub product: String,
    /// The chassis type in lower case ("desktop", "notebook", "tablet", …).
    pub chassis: String,
}

/// What the installer uses of a nixos-facter report, and the report itself.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    pub devices: Vec<Device>,
    pub dmi: Option<Dmi>,
    /// The report as nixos-facter wrote it, for `facter.json`.
    pub json: String,
}

fn num(v: Option<&Value>) -> Option<u64> {
    let v = v?;
    v.get("value")
        .and_then(Value::as_u64)
        .or_else(|| v.as_u64())
}

fn name(v: Option<&Value>) -> Option<String> {
    v?.get("name").and_then(Value::as_str).map(str::to_string)
}

/// PCI base classes: display controllers, and the classes NPUs use
/// (processing accelerators, signal processing controllers).
const DISPLAY: u64 = 0x03;
const ACCELERATOR_CLASSES: [u64; 2] = [0x12, 0x11];

/// Reads a nixos-facter report.
pub fn parse_facter(json: &str) -> Result<Report> {
    let v: Value = serde_json::from_str(json)
        .map_err(|e| Error::Probe(format!("The hardware report could not be read: {e}")))?;
    let hw = v
        .get("hardware")
        .and_then(Value::as_object)
        .ok_or_else(|| Error::Probe("The hardware report has no hardware section.".into()))?;
    let mut devices = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for items in hw.values() {
        let Some(items) = items.as_array() else {
            continue;
        };
        for it in items {
            let base = num(it.get("base_class"));
            let kind = match base {
                Some(DISPLAY) => DevKind::Gpu,
                Some(b) if ACCELERATOR_CLASSES.contains(&b) => DevKind::Npu,
                _ => continue,
            };
            let slot = it
                .get("sysfs_bus_id")
                .and_then(Value::as_str)
                .unwrap_or("devicetree")
                .to_string();
            if !seen.insert(slot.clone()) {
                continue;
            }
            let pci = match (num(it.get("vendor")), num(it.get("device"))) {
                (Some(ve), Some(de)) => u16::try_from(ve).ok().zip(u16::try_from(de).ok()),
                _ => None,
            };
            let compatible = it
                .get("compatible")
                .and_then(Value::as_str)
                .map(str::to_string);
            let class = format!(
                "{:02x}{:02x}",
                base.unwrap_or(0),
                num(it.get("sub_class")).unwrap_or(0)
            );
            let dev_name = [
                name(it.get("device")),
                it.get("model").and_then(Value::as_str).map(str::to_string),
                name(it.get("sub_class")),
            ]
            .into_iter()
            .flatten()
            .find(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Unknown device".into());
            let vendor_name = name(it.get("vendor")).unwrap_or_default();
            let full = if vendor_name.is_empty() || dev_name.contains(&vendor_name) {
                dev_name
            } else {
                format!("{vendor_name} {dev_name}")
            };
            devices.push(Device {
                kind,
                name: full,
                pci,
                compatible,
                class,
                slot,
                driver: it
                    .get("driver")
                    .and_then(Value::as_str)
                    .unwrap_or("none")
                    .to_string(),
            });
        }
    }
    let dmi = v.get("smbios").and_then(|s| {
        // nixos-facter writes each SMBIOS table as an object (older versions: a list).
        let pick = |key: &str| {
            s.get(key).map(|t| {
                if let Some(a) = t.as_array() {
                    a.first().cloned().unwrap_or(Value::Null)
                } else {
                    t.clone()
                }
            })
        };
        let sys = pick("system")?;
        let vendor = sys
            .get("manufacturer")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        let product = sys
            .get("product")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        let chassis = pick("chassis")
            .and_then(|c| name(c.get("chassis_type")))
            .unwrap_or_default()
            .to_lowercase();
        (!vendor.is_empty() || !product.is_empty()).then_some(Dmi {
            vendor,
            product,
            chassis,
        })
    });
    Ok(Report {
        devices,
        dmi,
        json: json.to_string(),
    })
}

/// A simple glob: `*` matches any run of characters; nothing else is special.
pub fn glob(pattern: &str, s: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == s;
    }
    let mut rest = s;
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() {
            continue;
        }
        if i == 0 {
            match rest.strip_prefix(p) {
                Some(r) => rest = r,
                None => return false,
            }
        } else if i == parts.len() - 1 {
            return rest.ends_with(p);
        } else {
            match rest.find(p) {
                Some(at) => rest = rest.get(at + p.len()..).unwrap_or_default(),
                None => return false,
            }
        }
    }
    true
}

fn hex(s: &str) -> Option<u16> {
    u16::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok()
}

/// What a device rule matches. Every key that is set must match.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DeviceMatch {
    /// PCI vendor id, hex.
    pub vendor: Option<String>,
    /// PCI device ids, hex.
    pub devices: Option<Vec<String>>,
    /// Lowest and highest PCI device id, hex.
    pub device_min: Option<String>,
    pub device_max: Option<String>,
    /// Prefixes of the class (hex): "03" for any display controller, "0302", …
    pub class: Option<Vec<String>>,
    /// Devicetree compatible strings (globs).
    pub compatible: Option<Vec<String>>,
}

impl DeviceMatch {
    pub fn matches(&self, d: &Device) -> bool {
        let id = d.pci;
        if let Some(v) = &self.vendor
            && id.map(|x| x.0) != hex(v)
        {
            return false;
        }
        if let Some(list) = &self.devices
            && !list.iter().any(|x| id.is_some_and(|i| Some(i.1) == hex(x)))
        {
            return false;
        }
        if let Some(min) = self.device_min.as_deref().and_then(hex)
            && !id.is_some_and(|i| i.1 >= min)
        {
            return false;
        }
        if let Some(max) = self.device_max.as_deref().and_then(hex)
            && !id.is_some_and(|i| i.1 <= max)
        {
            return false;
        }
        if let Some(cl) = &self.class
            && !cl.iter().any(|p| d.class.starts_with(&p.to_lowercase()))
        {
            return false;
        }
        if let Some(c) = &self.compatible
            && !d
                .compatible
                .as_deref()
                .is_some_and(|dc| c.iter().any(|g| glob(g, dc)))
        {
            return false;
        }
        // A rule that names nothing matches nothing.
        self.vendor.is_some()
            || self.devices.is_some()
            || self.class.is_some()
            || self.compatible.is_some()
    }
}

/// A rule of `graphics.toml` or `accelerators.toml`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DeviceRule {
    pub id: String,
    #[serde(default = "yes")]
    pub free: bool,
    #[serde(default)]
    pub priority: i32,
    /// The device works only with this rule (it is applied even without the tickbox).
    #[serde(default)]
    pub required: bool,
    /// What the rule sets up, in a few words.
    pub sets: String,
    /// For a non-free rule: what is installed.
    pub package: Option<String>,
    #[serde(rename = "match")]
    pub matches: DeviceMatch,
}

fn yes() -> bool {
    true
}

/// What a platform rule matches, on the SMBIOS data and the PCI devices.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PlatformMatch {
    /// Globs on the SMBIOS system manufacturer and product name.
    pub vendor: Option<String>,
    pub product: Option<String>,
    /// Chassis types, lower case.
    pub chassis: Option<Vec<String>>,
    /// PCI ids `vendor:device`, hex; any of them present.
    pub pci: Option<Vec<String>>,
}

/// A rule of `platforms.toml`: free and applied by the distribution.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PlatformRule {
    pub id: String,
    pub sets: String,
    /// Why a quirk is needed.
    pub reason: Option<String>,
    /// The nixos-hardware module the rule imports, if any.
    pub nixos_hardware: Option<String>,
    #[serde(rename = "match")]
    pub matches: PlatformMatch,
}

impl PlatformRule {
    pub fn matches(&self, r: &Report) -> bool {
        let m = &self.matches;
        let dmi = r.dmi.clone().unwrap_or_default();
        if m.vendor.is_none() && m.product.is_none() && m.chassis.is_none() && m.pci.is_none() {
            return false;
        }
        if let Some(g) = &m.vendor
            && !glob(g, &dmi.vendor)
        {
            return false;
        }
        if let Some(g) = &m.product
            && !glob(g, &dmi.product)
        {
            return false;
        }
        if let Some(c) = &m.chassis
            && !c.iter().any(|x| x.eq_ignore_ascii_case(&dmi.chassis))
        {
            return false;
        }
        if let Some(ids) = &m.pci
            && !r
                .devices
                .iter()
                .any(|d| ids.iter().any(|x| x.eq_ignore_ascii_case(&d.id())))
        {
            return false;
        }
        true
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
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules {
    pub graphics: Vec<DeviceRule>,
    pub accelerators: Vec<DeviceRule>,
    pub platforms: Vec<PlatformRule>,
    pub source: String,
}

/// The test copies of the tables that ship with the installer, used when
/// the distribution's tables are not found.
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

impl Rules {
    /// Parses the three tables; `get` returns the text of a table by its file name.
    pub fn parse(source: &str, get: &dyn Fn(&str) -> Result<String>) -> Result<Rules> {
        let read = |f: &str| -> Result<String> { get(f) };
        let bad = |f: &str, e: toml::de::Error| {
            Error::Probe(format!("{source}/{f} could not be read: {e}"))
        };
        let g: DeviceFile =
            toml::from_str(&read("graphics.toml")?).map_err(|e| bad("graphics.toml", e))?;
        let a: DeviceFile =
            toml::from_str(&read("accelerators.toml")?).map_err(|e| bad("accelerators.toml", e))?;
        let p: PlatformFile =
            toml::from_str(&read("platforms.toml")?).map_err(|e| bad("platforms.toml", e))?;
        Ok(Rules {
            graphics: g.rule,
            accelerators: a.rule,
            platforms: p.rule,
            source: source.to_string(),
        })
    }

    pub fn builtin() -> Result<Rules> {
        Rules::parse("the installer's test copy", &|f| {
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevicePlan {
    pub device: Device,
    /// The rule that applies.
    pub pick: Option<DeviceRule>,
    /// The best non-free rule, when the pick is free and there is one.
    pub nonfree: Option<DeviceRule>,
    /// The best rule overall is required (the device works only with it).
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    pub devices: Vec<DevicePlan>,
    /// A display GPU with a non-free rule and another display GPU: PRIME offload.
    pub hybrid: bool,
    /// The device a non-free rule is offered for, if any.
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
        self.devices
            .iter()
            .filter_map(|d| d.nonfree.as_ref().or(d.pick.as_ref().filter(|p| !p.free)))
            .map(|r| r.package.clone().unwrap_or_else(|| r.id.clone()))
            .collect()
    }
}

pub fn plan(report: &Report, rules: &Rules, ticked: bool) -> Plan {
    let mut out = Plan::default();
    for d in &report.devices {
        let table = if d.kind == DevKind::Gpu {
            &rules.graphics
        } else {
            &rules.accelerators
        };
        let mut cands: Vec<&DeviceRule> = table.iter().filter(|r| r.matches.matches(d)).collect();
        cands.sort_by_key(|r| std::cmp::Reverse(r.priority));
        let best = cands.first().copied();
        let free_best = cands.iter().copied().find(|r| r.free);
        let required = best.is_some_and(|r| r.required);
        let nonfree_avail = cands.iter().copied().find(|r| !r.free);
        out.required |= required;
        out.devices.push(DevicePlan {
            device: d.clone(),
            pick: None,
            nonfree: nonfree_avail.cloned(),
            required,
        });
        if let Some(last) = out.devices.last_mut() {
            last.pick = match best {
                Some(b) if b.free || b.required => Some(b.clone()),
                Some(_) => free_best.cloned(),
                None => None,
            };
        }
    }
    let on = out.required || ticked;
    for dp in &mut out.devices {
        if on && let Some(nf) = &dp.nonfree {
            dp.pick = Some(nf.clone());
        }
    }
    out.offered = out.devices.iter().position(|d| d.nonfree.is_some());
    let displays: Vec<&DevicePlan> = out
        .devices
        .iter()
        .filter(|d| d.device.is_display())
        .collect();
    out.hybrid = displays.len() > 1
        && displays
            .iter()
            .any(|d| d.pick.as_ref().is_some_and(|p| !p.free))
        && displays
            .iter()
            .any(|d| d.pick.as_ref().is_some_and(|p| p.free));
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

    fn gpu(id: (u16, u16), class: &str, drv: &str) -> Device {
        Device {
            kind: if class.starts_with("03") {
                DevKind::Gpu
            } else {
                DevKind::Npu
            },
            name: "Test".into(),
            pci: Some(id),
            compatible: None,
            class: class.into(),
            slot: "0000:01:00.0".into(),
            driver: drv.into(),
        }
    }

    #[test]
    fn a_facter_report_gives_gpus_and_the_model() {
        let json = r#"{"version":1,"hardware":{
            "graphics_card":[{"vendor":{"name":"nVidia Corporation","value":4318},"device":{"name":"AD103 [GeForce RTX 4080]","value":9988},
              "base_class":{"value":3},"sub_class":{"value":0},"sysfs_bus_id":"0000:01:00.0","driver":"nouveau"}],
            "unknown":[{"vendor":{"value":4130},"device":{"value":6128},"base_class":{"value":17},"sub_class":{"value":128},"sysfs_bus_id":"0000:c5:00.1","driver":"amdxdna"},
                       {"base_class":{"value":2},"sysfs_bus_id":"0000:02:00.0"}]},
            "smbios":{"system":{"manufacturer":"ASUSTeK COMPUTER INC.","product":"ROG Flow Z13 GZ302EA"},"chassis":{"chassis_type":{"name":"Tablet","value":30}}}}"#;
        let r = parse_facter(json).unwrap();
        assert_eq!(r.devices.len(), 2);
        let g = r.devices.iter().find(|d| d.kind == DevKind::Gpu).unwrap();
        assert_eq!(g.id(), "10de:2704");
        assert_eq!(g.class, "0300");
        assert!(g.name.starts_with("nVidia Corporation"));
        let n = r.devices.iter().find(|d| d.kind == DevKind::Npu).unwrap();
        assert_eq!(n.id(), "1022:17f0");
        assert_eq!(n.class, "1180");
        assert_eq!(r.dmi.as_ref().unwrap().chassis, "tablet");
        assert!(parse_facter("{}").is_err());
    }

    #[test]
    fn the_builtin_tables_parse_and_choose_free_drivers_unless_ticked() {
        let rules = Rules::builtin().unwrap();
        let report = Report {
            devices: vec![
                gpu((0x10de, 0x2704), "0300", "nouveau"),
                gpu((0x1002, 0x13c0), "0300", "amdgpu"),
            ],
            dmi: None,
            json: String::new(),
        };
        let free = plan(&report, &rules, false);
        assert!(free.offered.is_some());
        assert!(!free.required);
        assert!(
            free.devices
                .iter()
                .all(|d| d.pick.as_ref().is_some_and(|p| p.free))
        );
        assert!(!free.hybrid);
        let nonfree = plan(&report, &rules, true);
        assert!(
            nonfree
                .devices
                .iter()
                .any(|d| d.pick.as_ref().is_some_and(|p| !p.free))
        );
        assert!(nonfree.hybrid);
        assert!(!nonfree.nonfree_packages().is_empty());
    }

    #[test]
    fn a_required_rule_is_on_without_the_tickbox() {
        let rules = Rules::builtin().unwrap();
        let report = Report {
            devices: vec![gpu((0x10de, 0x2e12), "0302", "none")],
            dmi: None,
            json: String::new(),
        };
        let p = plan(&report, &rules, false);
        assert!(p.required);
        assert!(p.nonfree_on(false));
        assert!(p.devices[0].pick.as_ref().is_some_and(|r| !r.free));
    }

    #[test]
    fn platform_rules_match_the_model_from_the_table() {
        let rules = Rules::builtin().unwrap();
        let report = Report {
            devices: vec![gpu((0x1002, 0x1586), "0300", "amdgpu")],
            dmi: Some(Dmi {
                vendor: "ASUSTeK COMPUTER INC.".into(),
                product: "ROG Flow Z13 GZ302EA".into(),
                chassis: "tablet".into(),
            }),
            json: String::new(),
        };
        let ids: Vec<String> = plan(&report, &rules, false)
            .platforms
            .into_iter()
            .map(|r| r.id)
            .collect();
        assert!(ids.len() >= 3, "{ids:?}");
        let plain = Report {
            devices: vec![],
            dmi: Some(Dmi {
                vendor: "Dell Inc.".into(),
                product: "OptiPlex".into(),
                chassis: "desktop".into(),
            }),
            json: String::new(),
        };
        assert!(plan(&plain, &rules, false).platforms.is_empty());
    }

    #[test]
    fn globs_and_unknown_keys() {
        assert!(glob("*ROG*", "ROG Flow Z13"));
        assert!(glob("ASUSTeK*", "ASUSTeK COMPUTER INC."));
        assert!(!glob("*GZ302*", "GZ301"));
        assert!(glob("qcom,adreno*", "qcom,adreno-43050c01"));
        let bad = Rules::parse("t", &|f| {
            Ok(if f == "graphics.toml" {
                "[[rule]]\nid='x'\nsets='y'\nmatch={vendor='10de'}\nnew_key=1\n".into()
            } else {
                String::new()
            })
        });
        assert!(bad.is_err());
    }
}
