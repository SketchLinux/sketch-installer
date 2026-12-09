//! Sheet 3, graphics, accelerators and platform rules: the devices and the
//! SMBIOS data of the hardware report (nixos-facter), matched against the
//! distribution's tables `hardware/graphics.toml`, `accelerators.toml` and
//! `platforms.toml`. The format of the tables is the distribution's
//! (`hardware/README.md` of SketchLinux/sketch), and the matching follows
//! its `lib/hardware.nix`, so the sheet shows what the installed system will
//! do. No driver and no model is named in this code.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use crate::error::{Error, Result};

/// A device of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub index: u64,
    pub name: String,
    pub vendor: Option<u64>,
    pub device: Option<u64>,
    /// PCI class and subclass as four hex digits ("0300"), or "".
    pub class: String,
    /// Devicetree compatible strings, from an `of:` module alias.
    pub compatible: Vec<String>,
    pub slot: String,
    /// The kernel driver bound now, or "none".
    pub driver: String,
}

impl Device {
    /// `vendor:device` in hex, or the first compatible string.
    pub fn id(&self) -> String {
        match (self.vendor, self.device, self.compatible.first()) {
            (Some(v), Some(d), _) => format!("{v:04x}:{d:04x}"),
            (_, _, Some(c)) => c.clone(),
            _ => "unknown".into(),
        }
    }

    pub fn is_display(&self) -> bool {
        self.class.starts_with("03")
    }
}

/// The machine model, from SMBIOS.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Dmi {
    pub vendor: String,
    pub product: String,
    pub board: String,
    /// SMBIOS chassis types (3 desktop, 10 notebook, 30 tablet, …).
    pub chassis: Vec<u64>,
}

impl Dmi {
    pub fn chassis_name(&self) -> String {
        let name = |c: u64| match c {
            3 => "desktop".to_string(),
            4 => "low profile desktop".into(),
            6 => "mini tower".into(),
            7 => "tower".into(),
            8 => "portable".into(),
            9 => "laptop".into(),
            10 => "notebook".into(),
            13 => "all in one".into(),
            14 => "sub notebook".into(),
            30 => "tablet".into(),
            31 => "convertible".into(),
            32 => "detachable".into(),
            35 => "mini PC".into(),
            n => format!("chassis type {n}"),
        };
        self.chassis
            .iter()
            .map(|c| name(*c))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// What the installer uses of a nixos-facter report, and the report itself.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    pub devices: Vec<Device>,
    pub dmi: Option<Dmi>,
    /// The report as nixos-facter wrote it, for `facter.json`.
    pub json: String,
}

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
            let base = id_value(d.get("base_class"));
            let sub = id_value(d.get("sub_class"));
            let class = match (base, sub) {
                (Some(b), Some(s)) => format!("{b:02x}{s:02x}"),
                (Some(b), None) => format!("{b:02x}"),
                _ => String::new(),
            };
            let alias = d
                .get("module_alias")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let slot = d
                .get("sysfs_bus_id")
                .or_else(|| d.get("sysfs_id"))
                .and_then(Value::as_str)
                .map_or_else(|| format!("index {index}"), str::to_string);
            let model = d.get("model").and_then(Value::as_str).map(str::to_string);
            let dev_name = id_name(d.get("device"))
                .or(model)
                .unwrap_or_else(|| "Unknown device".into());
            let name = match id_name(d.get("vendor")) {
                Some(v) if !dev_name.contains(&v) => format!("{v} {dev_name}"),
                _ => dev_name,
            };
            by_index.entry(index).or_insert(Device {
                index,
                name,
                vendor: id_value(d.get("vendor")),
                device: id_value(d.get("device")),
                class,
                compatible: compatibles(alias),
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
        let text = |t: &str, k: &str| {
            s.get(t)
                .and_then(|x| x.get(k))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_string()
        };
        let chassis = match s.get("chassis") {
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(|c| id_value(c.get("chassis_type")))
                .collect(),
            Some(c) => id_value(c.get("chassis_type")).into_iter().collect(),
            None => Vec::new(),
        };
        Dmi {
            vendor: text("system", "manufacturer"),
            product: text("system", "product"),
            board: text("board", "product"),
            chassis,
        }
    });
    Ok(Report {
        devices: by_index.into_values().collect(),
        dmi,
        json: json.to_string(),
    })
}

/// The match of a rule. Keys this installer does not use are ignored; a key
/// of the wrong type is an error.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct Match {
    pub class: Option<Vec<String>>,
    pub vendor: Option<u64>,
    pub device: Option<Vec<u64>>,
    pub device_ranges: Option<Vec<[u64; 2]>>,
    pub compatible: Option<Vec<String>>,
    pub system_vendor: Option<Vec<String>>,
    pub product_name: Option<Vec<String>>,
    pub product_name_prefix: Option<Vec<String>>,
    pub board_name: Option<Vec<String>>,
    pub chassis_type: Option<Vec<u64>>,
    pub has_device: Option<Box<Match>>,
}

impl Match {
    fn is_empty(&self) -> bool {
        *self == Match::default()
    }

    pub fn matches_device(&self, d: &Device) -> bool {
        if self.is_empty() {
            return false;
        }
        let class_ok = self
            .class
            .as_ref()
            .is_none_or(|c| c.iter().any(|p| d.class.starts_with(&p.to_lowercase())));
        let vendor_ok = self.vendor.is_none_or(|v| d.vendor == Some(v));
        let device_ok = self
            .device
            .as_ref()
            .is_none_or(|l| d.device.is_some_and(|x| l.contains(&x)));
        let range_ok = self.device_ranges.as_ref().is_none_or(|rs| {
            d.device
                .is_some_and(|x| rs.iter().any(|[a, b]| x >= *a && x <= *b))
        });
        let compat_ok = self
            .compatible
            .as_ref()
            .is_none_or(|cs| cs.iter().any(|c| d.compatible.contains(c)));
        class_ok && vendor_ok && device_ok && range_ok && compat_ok
    }

    pub fn matches_machine(&self, r: &Report) -> bool {
        if self.is_empty() {
            return false;
        }
        let dmi = r.dmi.clone().unwrap_or_default();
        let any_eq = |list: &Option<Vec<String>>, v: &str| {
            list.as_ref().is_none_or(|l| l.iter().any(|x| x == v))
        };
        any_eq(&self.system_vendor, &dmi.vendor)
            && any_eq(&self.product_name, &dmi.product)
            && self.product_name_prefix.as_ref().is_none_or(|l| {
                !dmi.product.is_empty() && l.iter().any(|p| dmi.product.starts_with(p.as_str()))
            })
            && any_eq(&self.board_name, &dmi.board)
            && self
                .chassis_type
                .as_ref()
                .is_none_or(|l| dmi.chassis.iter().any(|c| l.contains(c)))
            && self
                .has_device
                .as_ref()
                .is_none_or(|m| r.devices.iter().any(|d| m.matches_device(d)))
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Quirk {
    pub reason: String,
}

/// A rule of one of the tables.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Rule {
    pub id: String,
    /// What the rule installs, for people.
    pub description: String,
    pub priority: i64,
    pub free: bool,
    #[serde(default)]
    pub required: bool,
    /// Graphics: the GPU is part of the CPU.
    #[serde(default)]
    pub integrated: bool,
    /// Platforms: rules of one group compete; default: the id.
    pub group: Option<String>,
    /// Non-free rules: what is installed, for the tickbox.
    pub installs: Option<String>,
    pub nixos_hardware: Option<String>,
    #[serde(default)]
    pub quirks: Vec<Quirk>,
    #[serde(rename = "match")]
    pub matches: Match,
}

impl Rule {
    fn group(&self) -> &str {
        self.group.as_deref().unwrap_or(&self.id)
    }

    /// What the tickbox message names for this rule.
    pub fn installs_text(&self) -> String {
        self.installs
            .clone()
            .unwrap_or_else(|| self.description.clone())
    }
}

#[derive(Debug, Deserialize)]
struct Table {
    #[serde(default)]
    rule: Vec<Rule>,
}

/// The three tables, and where they came from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules {
    pub graphics: Vec<Rule>,
    pub accelerators: Vec<Rule>,
    pub platforms: Vec<Rule>,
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

impl Rules {
    /// Parses the three tables; `get` returns the text of a table by file name.
    pub fn parse(source: &str, get: &dyn Fn(&str) -> Result<String>) -> Result<Rules> {
        let table = |f: &str| -> Result<Vec<Rule>> {
            let t: Table = toml::from_str(&get(f)?)
                .map_err(|e| Error::Probe(format!("{source}/{f} could not be read: {e}")))?;
            let mut seen = std::collections::BTreeSet::new();
            if let Some(dup) = t.rule.iter().find(|r| !seen.insert(r.id.clone())) {
                return Err(Error::Probe(format!(
                    "{source}/{f}: the id {} is used twice",
                    dup.id
                )));
            }
            Ok(t.rule)
        };
        Ok(Rules {
            graphics: table("graphics.toml")?,
            accelerators: table("accelerators.toml")?,
            platforms: table("platforms.toml")?,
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

/// The rule that applies to a device or a platform group, and the non-free
/// rules that would apply with proprietary drivers on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub device: Option<Device>,
    pub group: Option<String>,
    pub rule: Option<Rule>,
    pub nonfree_available: Vec<Rule>,
}

/// The rule with the highest priority; the first in the table for a tie.
fn best<'a>(rules: impl Iterator<Item = &'a Rule>) -> Option<&'a Rule> {
    rules.fold(None, |acc: Option<&Rule>, r| match acc {
        Some(a) if a.priority >= r.priority => Some(a),
        _ => Some(r),
    })
}

fn choose(nonfree: bool, matches: &[&Rule]) -> (Option<Rule>, Vec<Rule>) {
    let allowed = |r: &Rule| r.free || r.required || nonfree;
    let rule = best(matches.iter().copied().filter(|r| allowed(r)));
    let available = matches
        .iter()
        .filter(|r| !allowed(r) && rule.is_none_or(|x| r.priority > x.priority))
        .map(|r| (*r).clone())
        .collect();
    (rule.cloned(), available)
}

fn for_devices(report: &Report, nonfree: bool, table: &[Rule]) -> Vec<Entry> {
    report
        .devices
        .iter()
        .filter_map(|d| {
            let matches: Vec<&Rule> = table
                .iter()
                .filter(|r| r.matches.matches_device(d))
                .collect();
            if matches.is_empty() {
                return None;
            }
            let (rule, nonfree_available) = choose(nonfree, &matches);
            Some(Entry {
                device: Some(d.clone()),
                group: None,
                rule,
                nonfree_available,
            })
        })
        .collect()
}

fn for_machine(report: &Report, nonfree: bool, table: &[Rule]) -> Vec<Entry> {
    let mut groups: BTreeMap<String, Vec<&Rule>> = BTreeMap::new();
    for r in table.iter().filter(|r| r.matches.matches_machine(report)) {
        groups.entry(r.group().to_string()).or_default().push(r);
    }
    groups
        .into_iter()
        .map(|(group, matches)| {
            let (rule, nonfree_available) = choose(nonfree, &matches);
            Entry {
                device: None,
                group: Some(group),
                rule,
                nonfree_available,
            }
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    pub graphics: Vec<Entry>,
    pub accelerators: Vec<Entry>,
    pub platforms: Vec<Entry>,
    /// Display devices no graphics rule matches.
    pub unmatched_displays: Vec<Device>,
    /// A non-free rule matches something, so the tickbox is offered.
    pub offered: bool,
    /// A rule that applies is required and not free (it applies without the tickbox).
    pub required: bool,
    /// What the proprietary drivers install, for the tickbox message.
    pub installs: Vec<String>,
    /// A non-free GPU rule and an integrated GPU rule both apply: PRIME offload.
    pub hybrid: bool,
}

impl Plan {
    /// Whether the proprietary drivers are on: the tickbox, or a required rule.
    pub fn nonfree_on(&self, ticked: bool) -> bool {
        self.required || (ticked && self.offered)
    }

    /// The device entries, graphics first.
    pub fn devices(&self) -> impl Iterator<Item = &Entry> {
        self.graphics.iter().chain(&self.accelerators)
    }
}

pub fn plan(report: &Report, rules: &Rules, ticked: bool) -> Plan {
    let select = |nonfree: bool| {
        (
            for_devices(report, nonfree, &rules.graphics),
            for_devices(report, nonfree, &rules.accelerators),
            for_machine(report, nonfree, &rules.platforms),
        )
    };
    let (g0, a0, p0) = select(false);
    let all0: Vec<&Entry> = g0.iter().chain(&a0).chain(&p0).collect();
    let offered = all0.iter().any(|e| !e.nonfree_available.is_empty());
    let required = all0
        .iter()
        .any(|e| e.rule.as_ref().is_some_and(|r| r.required && !r.free));
    let mut installs: Vec<String> = all0
        .iter()
        .flat_map(|e| e.nonfree_available.first().map(Rule::installs_text))
        .collect();
    installs.dedup();
    let (graphics, accelerators, platforms) = select(ticked);
    let hybrid = graphics
        .iter()
        .filter_map(|e| e.rule.as_ref())
        .any(|r| !r.free)
        && graphics
            .iter()
            .filter_map(|e| e.rule.as_ref())
            .any(|r| r.integrated);
    let unmatched_displays = report
        .devices
        .iter()
        .filter(|d| d.is_display() && !graphics.iter().any(|e| e.device.as_ref() == Some(d)))
        .cloned()
        .collect();
    Plan {
        graphics,
        accelerators,
        platforms,
        unmatched_displays,
        offered,
        required,
        installs,
        hybrid,
    }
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

    fn ids(es: &[Entry]) -> Vec<String> {
        es.iter()
            .filter_map(|e| e.rule.as_ref().map(|r| r.id.clone()))
            .collect()
    }

    #[test]
    fn the_distribution_tables_parse() {
        let r = Rules::builtin().unwrap();
        assert!(!r.graphics.is_empty() && !r.accelerators.is_empty() && !r.platforms.is_empty());
        assert!(r.graphics.iter().any(|x| x.required && !x.free));
    }

    #[test]
    fn reports_list_each_device_once_with_its_class_and_compatibles() {
        let d = report("desktop");
        assert_eq!(d.devices.iter().filter(|x| x.is_display()).count(), 2);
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
        assert_eq!(report("rog").dmi.unwrap().chassis, vec![32]);
        assert!(parse_facter("{}").is_err());
    }

    #[test]
    fn free_drivers_unless_ticked_and_prime_offload_with_both() {
        let rules = Rules::builtin().unwrap();
        let free = plan(&report("desktop"), &rules, false);
        assert!(free.offered && !free.required);
        assert!(
            free.graphics
                .iter()
                .all(|e| e.rule.as_ref().is_some_and(|r| r.free))
        );
        assert!(!free.installs.is_empty());
        let on = plan(&report("desktop"), &rules, true);
        assert!(
            on.graphics
                .iter()
                .any(|e| e.rule.as_ref().is_some_and(|r| !r.free))
        );
        let laptop = plan(&report("laptop"), &rules, true);
        assert!(laptop.hybrid);
        assert!(ids(&laptop.accelerators).contains(&"intel-npu".to_string()));
    }

    #[test]
    fn platform_rules_and_devicetree_rules_match() {
        let rules = Rules::builtin().unwrap();
        let rog = plan(&report("rog"), &rules, false);
        let p = ids(&rog.platforms);
        assert!(
            p.contains(&"asus-rog".to_string()) && p.contains(&"tablet".to_string()),
            "{p:?}"
        );
        assert!(
            rog.platforms
                .iter()
                .any(|e| e.rule.as_ref().is_some_and(|r| !r.quirks.is_empty()))
        );
        let sd = plan(&report("snapdragon"), &rules, false);
        assert!(ids(&sd.graphics).contains(&"freedreno".to_string()));
        assert!(sd.offered);
    }

    #[test]
    fn a_required_rule_applies_without_the_tickbox() {
        let rules = Rules::builtin().unwrap();
        let json = r#"{"hardware":{"graphics_card":[{"index":1,"base_class":{"value":3},"sub_class":{"value":2},
            "vendor":{"value":4318},"device":{"value":11794},"sysfs_bus_id":"000f:01:00.0"}]},"smbios":{}}"#;
        let p = plan(&parse_facter(json).unwrap(), &rules, false);
        assert!(p.required && p.nonfree_on(false));
        assert!(
            p.graphics
                .iter()
                .all(|e| e.rule.as_ref().is_some_and(|r| !r.free))
        );
    }

    #[test]
    fn unknown_keys_are_ignored_and_wrong_types_rejected() {
        let rule = |extra: &str| {
            Rules::parse("t", &|f| {
                Ok(if f == "graphics.toml" {
                    format!(
                        "[[rule]]\nid='x'\ndescription='y'\npriority=1\nfree=true\n{extra}\n[rule.match]\nvendor=0x10de\n"
                    )
                } else {
                    String::new()
                })
            })
        };
        assert!(rule("settings = { a = 1 }\nnew_key = 'ok'").is_ok());
        assert!(rule("priority2 = 3").is_ok());
        assert!(rule("required = 'yes'").is_err());
        let dup = Rules::parse("t", &|f| {
            Ok(if f == "graphics.toml" {
                "[[rule]]\nid='x'\ndescription='y'\npriority=1\nfree=true\nmatch={vendor=1}\n[[rule]]\nid='x'\ndescription='y'\npriority=1\nfree=true\nmatch={vendor=1}\n".into()
            } else {
                String::new()
            })
        });
        assert!(dup.is_err());
    }
}
