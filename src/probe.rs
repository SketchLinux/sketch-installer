//! Reading the machine: disks, CPU, TPM, network devices, WireGuard files
//! on sticks. Probes only read; the live implementation reads this machine,
//! the sample implementation returns the machine of the design review.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, MutexGuard};

use serde_json::Value;

use crate::error::{Error, Result};
use crate::log::{Kind, Logger};
use crate::model::disks::{Disk, DiskKind, Tpm};
use crate::model::hardware::{DevKind, Device, Dmi, Report, parse_facter};
use crate::model::kernel::{Arch, LEVEL2, LEVEL3, LEVEL4, Machine, parse_machine};
use crate::model::network::{Found, Iface, IfaceKind, Security, WifiNet};
use crate::nm;

pub trait System: Send + Sync {
    fn disks(&self) -> Result<Vec<Disk>>;
    fn machine(&self) -> Result<Machine>;
    fn tpm(&self) -> Tpm;
    fn network(&self, rescan: bool) -> Result<Found>;
    /// WireGuard configurations on mounted sticks: (path, text).
    fn wireguard_files(&self) -> Vec<(String, String)>;
    /// Names of the ZFS pools open on the live system.
    fn open_pools(&self) -> Result<Vec<String>>;
    /// The hardware report of nixos-facter.
    fn hardware(&self) -> Result<Report>;
}

/// True when the installer runs as root.
pub fn is_root() -> bool {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("Uid:"))
                .and_then(|u| u.split_whitespace().nth(1).map(|e| e == "0"))
        })
        .unwrap_or(false)
}

/// Mount points that belong to the live system on the installer stick.
const LIVE_MOUNTS: &[&str] = &["/iso", "/run/rootfsbase", "/nix/.ro-store"];

pub struct Live {
    pub log: Logger,
    /// The installer stick, when it cannot be found from the mounts.
    pub installer_device: Option<String>,
}

impl Live {
    fn read(&self, program: &str, args: &[&str]) -> Result<String> {
        self.log
            .line(Kind::Command, format!("{program} {}", args.join(" ")));
        let out = Command::new(program)
            .args(args)
            .env("LC_ALL", "C")
            .output()
            .map_err(|e| Error::Probe(format!("Could not run {program}: {e}")))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            self.log
                .fail(format!("exit {:?}: {err}", out.status.code()));
            return Err(Error::Probe(format!("{program} failed: {err}")));
        }
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    }
}

/// The stable name of each disk: kernel name → /dev/disk/by-id path.
fn by_id_names() -> BTreeMap<String, String> {
    let dir = Path::new("/dev/disk/by-id");
    let mut best: BTreeMap<String, (u8, String)> = BTreeMap::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return BTreeMap::new();
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.contains("-part") {
            continue;
        }
        let Ok(target) = std::fs::canonicalize(e.path()) else {
            continue;
        };
        let Some(dev) = target.file_name().map(|n| n.to_string_lossy().to_string()) else {
            continue;
        };
        let rank = by_id_rank(&name);
        let path = dir.join(&name).display().to_string();
        let better = best
            .get(&dev)
            .is_none_or(|(r, p)| rank < *r || (rank == *r && path.len() < p.len()));
        if better {
            best.insert(dev, (rank, path));
        }
    }
    best.into_iter().map(|(k, (_, p))| (k, p)).collect()
}

/// Names with the model and serial number read best; `wwn-` and `eui.` names last.
pub fn by_id_rank(name: &str) -> u8 {
    if name.starts_with("nvme-eui.") || name.starts_with("nvme-nvme.") {
        5
    } else if name.starts_with("wwn-") {
        4
    } else if ["nvme-", "ata-", "scsi-", "usb-", "virtio-", "mmc-"]
        .iter()
        .any(|p| name.starts_with(p))
    {
        1
    } else {
        3
    }
}

fn s(v: &Value, k: &str) -> String {
    v.get(k)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn flag(v: &Value, k: &str) -> bool {
    match v.get(k) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s == "1",
        Some(Value::Number(n)) => n.as_u64() == Some(1),
        _ => false,
    }
}

fn size(v: &Value) -> u64 {
    match v.get("size") {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0),
        Some(Value::String(s)) => s.parse().unwrap_or(0),
        _ => 0,
    }
}

fn mountpoints(v: &Value) -> Vec<String> {
    let mut out: Vec<String> = match v.get("mountpoints") {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    };
    if let Some(m) = v.get("mountpoint").and_then(Value::as_str) {
        out.push(m.to_string());
    }
    out
}

/// Turns `lsblk -J` output into disks. `holders` lists what holds each
/// block device open (device-mapper, RAID); `pool_devices` the devices of
/// open ZFS pools; `ids` the stable names.
pub fn parse_lsblk(
    json: &str,
    ids: &BTreeMap<String, String>,
    holders: &dyn Fn(&str) -> Vec<String>,
    pool_devices: &[String],
    installer_device: Option<&str>,
) -> Result<Vec<Disk>> {
    let v: Value = serde_json::from_str(json)
        .map_err(|e| Error::Probe(format!("lsblk printed something unexpected: {e}")))?;
    let mut disks = Vec::new();
    let empty = Vec::new();
    for d in v
        .get("blockdevices")
        .and_then(Value::as_array)
        .unwrap_or(&empty)
    {
        if s(d, "type") != "disk" {
            continue;
        }
        let name = s(d, "name");
        if name.starts_with("zram") || name.starts_with("ram") || name.starts_with("loop") {
            continue;
        }
        let children: Vec<&Value> = d
            .get("children")
            .and_then(Value::as_array)
            .map(|a| a.iter().collect())
            .unwrap_or_default();
        let tran = s(d, "tran");
        let kind = match tran.as_str() {
            "nvme" => DiskKind::Nvme,
            "sata" | "ata" => DiskKind::Sata,
            "usb" => DiskKind::Usb,
            _ if name.starts_with("vd") || tran == "virtio" => DiskKind::Virtual,
            _ => DiskKind::Other,
        };
        let mut in_use = Vec::new();
        let mut installer = installer_device.is_some_and(|i| i == name || i == s(d, "path"));
        for node in std::iter::once(d).chain(children.iter().copied()) {
            let node_name = s(node, "name");
            for m in mountpoints(node) {
                if LIVE_MOUNTS.contains(&m.as_str()) {
                    installer = true;
                } else if m == "[SWAP]" {
                    in_use.push(format!("Holds active swap on {node_name}"));
                } else {
                    in_use.push(format!("Mounted at {m}"));
                }
            }
            for h in holders(&node_name) {
                in_use.push(format!("In use by {h}"));
            }
            let path = s(node, "path");
            if pool_devices
                .iter()
                .any(|p| *p == path || p.ends_with(&format!("/{node_name}")))
            {
                in_use.push("Part of an open ZFS pool".into());
            }
        }
        if flag(d, "ro") {
            in_use.push("Read-only".into());
        }
        in_use.dedup();
        let mut fs: Vec<String> = children
            .iter()
            .map(|c| {
                let f = s(c, "fstype");
                let l = s(c, "label");
                match (f.is_empty(), l.is_empty()) {
                    (true, _) => String::new(),
                    (false, true) => f.to_uppercase(),
                    (false, false) => format!("{} {l}", f.to_uppercase()),
                }
            })
            .filter(|x| !x.is_empty())
            .collect();
        fs.dedup();
        let whole = s(d, "fstype");
        let holds = if children.is_empty() && whole.is_empty() {
            "Empty".to_string()
        } else if children.is_empty() {
            whole.to_uppercase()
        } else {
            let n = children.len();
            let parts = format!("{n} partition{}", if n == 1 { "" } else { "s" });
            if fs.is_empty() {
                parts
            } else {
                format!("{} · {parts}", fs.join(", "))
            }
        };
        let has_data = !(children.is_empty() && whole.is_empty());
        let model = s(d, "model");
        disks.push(Disk {
            by_id: ids.get(&name).cloned(),
            dev: name,
            model: if model.is_empty() {
                "Unknown model".into()
            } else {
                model
            },
            size: size(d),
            kind,
            holds: if installer {
                "This installer".into()
            } else {
                holds
            },
            has_data,
            in_use,
            installer,
        });
    }
    Ok(disks)
}

impl System for Live {
    fn disks(&self) -> Result<Vec<Disk>> {
        let json = self.read(
            "lsblk",
            &[
                "-J",
                "-b",
                "-o",
                "NAME,PATH,SIZE,MODEL,TRAN,TYPE,RO,FSTYPE,LABEL,MOUNTPOINTS",
            ],
        )?;
        let pools = self
            .read("zpool", &["status", "-P", "-L"])
            .unwrap_or_default();
        let pool_devices: Vec<String> = pools
            .split_whitespace()
            .filter(|w| w.starts_with("/dev/"))
            .map(str::to_string)
            .collect();
        let holders = |name: &str| -> Vec<String> {
            let mut dirs = vec![format!("/sys/class/block/{name}/holders")];
            dirs.dedup();
            dirs.iter()
                .filter_map(|d| std::fs::read_dir(d).ok())
                .flat_map(|rd| {
                    rd.flatten()
                        .map(|e| e.file_name().to_string_lossy().to_string())
                })
                .collect()
        };
        parse_lsblk(
            &json,
            &by_id_names(),
            &holders,
            &pool_devices,
            self.installer_device.as_deref(),
        )
    }

    fn machine(&self) -> Result<Machine> {
        let info = std::fs::read_to_string("/proc/cpuinfo")
            .map_err(|e| Error::Probe(format!("/proc/cpuinfo: {e}")))?;
        let arch = match std::env::consts::ARCH {
            "x86_64" => Arch::X86_64,
            "aarch64" => Arch::Aarch64,
            _ => Arch::Other,
        };
        let product = std::fs::read_to_string("/sys/class/dmi/id/product_name").unwrap_or_default();
        let compatible: Vec<String> = std::fs::read("/proc/device-tree/compatible")
            .map(|b| {
                b.split(|c| *c == 0)
                    .filter(|x| !x.is_empty())
                    .map(|x| String::from_utf8_lossy(x).to_string())
                    .collect()
            })
            .unwrap_or_default();
        Ok(parse_machine(&info, arch, &product, &compatible))
    }

    fn tpm(&self) -> Tpm {
        let major =
            std::fs::read_to_string("/sys/class/tpm/tpm0/tpm_version_major").unwrap_or_default();
        let found = (major.trim() == "2").then(|| {
            let desc = std::fs::read_to_string("/sys/class/tpm/tpm0/device/description")
                .unwrap_or_default();
            if desc.trim().is_empty() {
                "TPM 2.0 (/dev/tpm0)".to_string()
            } else {
                format!("TPM 2.0 · {}", desc.trim())
            }
        });
        Tpm { found }
    }

    fn network(&self, rescan: bool) -> Result<Found> {
        nm::scan(rescan)
    }

    fn wireguard_files(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut dirs = vec![std::path::PathBuf::from("/media")];
        for base in ["/run/media", "/media"] {
            if let Ok(rd) = std::fs::read_dir(base) {
                dirs.extend(rd.flatten().map(|e| e.path()));
            }
        }
        let mut mounts = Vec::new();
        for d in dirs {
            if let Ok(rd) = std::fs::read_dir(&d) {
                mounts.extend(rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
            }
        }
        for m in mounts {
            let Ok(rd) = std::fs::read_dir(&m) else {
                continue;
            };
            for e in rd.flatten() {
                let p = e.path();
                let small = e
                    .metadata()
                    .is_ok_and(|md| md.is_file() && md.len() < 65536);
                if small
                    && p.extension().is_some_and(|x| x == "conf")
                    && let Ok(text) = std::fs::read_to_string(&p)
                    && text.contains("[Interface]")
                {
                    out.push((p.display().to_string(), text));
                }
            }
        }
        out.sort();
        out.dedup_by(|a, b| a.0 == b.0);
        out
    }

    fn hardware(&self) -> Result<Report> {
        // nixos-facter reads the hardware as root; the live image gives the
        // installer's user sudo without a password.
        let json = if is_root() {
            self.read("nixos-facter", &[])?
        } else {
            self.read("sudo", &["-n", "nixos-facter"])?
        };
        parse_facter(&json)
    }

    fn open_pools(&self) -> Result<Vec<String>> {
        let out = self.read("zpool", &["list", "-H", "-o", "name"])?;
        Ok(out
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect())
    }
}

/// The machine of the design review: a workstation with two NVMe SSDs, two
/// SATA disks and the installer stick, a cable and a Wi-Fi card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleCpu {
    Zen5,
    Intel,
    RyzenAi,
    Z13,
    Old,
    Spark,
    Snapdragon,
}

pub struct Sample {
    disks: Mutex<Vec<Disk>>,
    cpu: SampleCpu,
    tpm: bool,
    wifi: bool,
}

pub fn sample_disks() -> Vec<Disk> {
    let d = |dev: &str, id: &str, model: &str, size: u64, kind, holds: &str| Disk {
        dev: dev.into(),
        by_id: Some(format!("/dev/disk/by-id/{id}")),
        model: model.into(),
        size,
        kind,
        holds: holds.into(),
        has_data: holds != "Empty",
        in_use: vec![],
        installer: false,
    };
    let mut stick = d(
        "sdc",
        "usb-SanDisk_Extreme_Pro_32GB_4C530001",
        "SanDisk Extreme Pro",
        32_017_047_552,
        DiskKind::Usb,
        "This installer",
    );
    stick.installer = true;
    vec![
        d(
            "nvme0n1",
            "nvme-Samsung_SSD_990_PRO_2TB_S7KHNJ0W512381",
            "Samsung SSD 990 PRO",
            2_000_398_934_016,
            DiskKind::Nvme,
            "Empty",
        ),
        d(
            "nvme1n1",
            "nvme-WD_BLACK_SN850X_2000GB_23461Y800712",
            "WD_BLACK SN850X",
            2_000_398_934_016,
            DiskKind::Nvme,
            "NTFS · Windows",
        ),
        d(
            "sda",
            "ata-ST8000VN004-3CP101_WWZ4KQ7M",
            "Seagate IronWolf",
            8_001_563_222_016,
            DiskKind::Sata,
            "ext4 · 1 partition",
        ),
        d(
            "sdb",
            "ata-ST8000VN004-3CP101_WWZ4KR2P",
            "Seagate IronWolf",
            8_001_563_222_016,
            DiskKind::Sata,
            "Empty",
        ),
        stick,
    ]
}

impl Sample {
    pub fn new(cpu: SampleCpu, tpm: bool, wifi: bool) -> Self {
        Self {
            disks: Mutex::new(sample_disks()),
            cpu,
            tpm,
            wifi,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Disk>> {
        self.disks.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Changes the disks, as if one was swapped or mounted (for tests).
    pub fn set_disks(&self, disks: Vec<Disk>) {
        *self.lock() = disks;
    }
}

impl System for Sample {
    fn disks(&self) -> Result<Vec<Disk>> {
        Ok(self.lock().clone())
    }

    fn machine(&self) -> Result<Machine> {
        let x86 = |vendor: &str,
                   family: u32,
                   model: u32,
                   name: &str,
                   flags: Vec<&str>,
                   product: &str| {
            let info = format!(
                "vendor_id\t: {vendor}\ncpu family\t: {family}\nmodel\t\t: {model}\nmodel name\t: {name}\nflags\t\t: fpu {}\n",
                flags.join(" ")
            );
            parse_machine(&info, Arch::X86_64, product, &[])
        };
        let all = [LEVEL2, LEVEL3, LEVEL4].concat();
        Ok(match self.cpu {
            SampleCpu::Zen5 => x86(
                "AuthenticAMD",
                26,
                68,
                "AMD Ryzen 9 9950X 16-Core Processor",
                all,
                "Desktop · UEFI",
            ),
            SampleCpu::Intel => x86(
                "GenuineIntel",
                6,
                170,
                "Intel Core Ultra 7 155H",
                [LEVEL2, LEVEL3].concat(),
                "Laptop · UEFI",
            ),
            SampleCpu::RyzenAi => x86(
                "AuthenticAMD",
                26,
                36,
                "AMD Ryzen AI 9 HX 370",
                all,
                "Laptop · UEFI",
            ),
            SampleCpu::Z13 => x86(
                "AuthenticAMD",
                26,
                112,
                "AMD Ryzen AI Max+ 395 w/ Radeon 8060S",
                all,
                "ROG Flow Z13 GZ302EA",
            ),
            SampleCpu::Old => x86(
                "GenuineIntel",
                6,
                58,
                "Intel Core i5-3470",
                [LEVEL2, &["avx", "f16c", "xsave"]].concat(),
                "Desktop · UEFI",
            ),
            SampleCpu::Spark => parse_machine(
                "processor\t: 0\nFeatures\t: fp asimd sve2\nCPU implementer\t: 0x41\n",
                Arch::Aarch64,
                "NVIDIA DGX Spark",
                &[],
            ),
            SampleCpu::Snapdragon => parse_machine(
                "processor\t: 0\nFeatures\t: fp asimd\nCPU implementer\t: 0x51\n",
                Arch::Aarch64,
                "",
                &["microsoft,denali".into(), "qcom,x1e80100".into()],
            ),
        })
    }

    fn tpm(&self) -> Tpm {
        Tpm {
            found: self.tpm.then(|| "TPM 2.0 · firmware TPM".to_string()),
        }
    }

    fn network(&self, _rescan: bool) -> Result<Found> {
        let mut ifaces = vec![Iface {
            dev: "enp5s0".into(),
            kind: IfaceKind::Ethernet,
            hw: "Realtek RTL8125 · 2.5 Gb/s".into(),
            state: "Cable connected · 192.168.1.37 by DHCP".into(),
            connected: true,
        }];
        let mut nets = Vec::new();
        if self.wifi {
            ifaces.push(Iface {
                dev: "wlp194s0".into(),
                kind: IfaceKind::Wifi,
                hw: "MediaTek MT7925 · Wi-Fi 7".into(),
                state: "Ready · not connected".into(),
                connected: false,
            });
            let n = |ssid: &str, strength, freq_mhz, security| WifiNet {
                ssid: ssid.into(),
                strength,
                freq_mhz,
                security,
            };
            nets = vec![
                n("Atelier", 92, 6115, Security::Wpa3),
                n("Atelier-2G", 74, 2437, Security::Wpa2),
                n("eduroam", 63, 5500, Security::Eap),
                n("Corner Café", 48, 5180, Security::Open),
                n("DIRECT-7F-Printer", 30, 2412, Security::Wpa2),
            ];
        }
        Ok(Found { ifaces, nets })
    }

    fn wireguard_files(&self) -> Vec<(String, String)> {
        vec![
            (
                "/run/media/usb/home-router.conf".into(),
                "[Interface]\nPrivateKey = yAnz5TF+lXXJte14tji3zlMNq+hd2rYUIgJBgB3fBmk=\nAddress = 10.66.0.2/32, fd66::2/128\nDNS = 10.66.0.1\n\n[Peer]\nPublicKey = xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=\nAllowedIPs = 0.0.0.0/0, ::/0\nEndpoint = vpn.example.net:51820\nPersistentKeepalive = 25\n".into(),
            ),
            (
                "/run/media/usb/office-only.conf".into(),
                "[Interface]\nPrivateKey = 2B4xfJmQyNTv5hN8n0lP6K1Q3h7Yq8zV7lJmQ5r2x0E=\nAddress = 172.20.4.17/32\n\n[Peer]\nPublicKey = HIgo9xNzJMWLKASShiTqIybxZ0U3wGLiUeJ1PKf8ykw=\nAllowedIPs = 172.20.0.0/16, 10.10.0.0/16\nEndpoint = gw.example.org:51820\n".into(),
            ),
        ]
    }

    fn open_pools(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    fn hardware(&self) -> Result<Report> {
        Ok(sample_report(self.cpu))
    }
}

/// The hardware report of a sample machine, as in the design review.
pub fn sample_report(cpu: SampleCpu) -> Report {
    let pci = |v: u16, d: u16, class: &str, name: &str, slot: &str, drv: &str| Device {
        kind: if class.starts_with("03") {
            DevKind::Gpu
        } else {
            DevKind::Npu
        },
        name: name.into(),
        pci: Some((v, d)),
        compatible: None,
        class: class.into(),
        slot: slot.into(),
        driver: drv.into(),
    };
    let dt = |kind, c: &str, name: &str, drv: &str| Device {
        kind,
        name: name.into(),
        pci: None,
        compatible: Some(c.into()),
        class: "platform".into(),
        slot: "devicetree".into(),
        driver: drv.into(),
    };
    let dmi = |v: &str, p: &str, c: &str| {
        Some(Dmi {
            vendor: v.into(),
            product: p.into(),
            chassis: c.into(),
        })
    };
    let (devices, dmi) = match cpu {
        SampleCpu::Zen5 => (
            vec![
                pci(
                    0x10de,
                    0x2704,
                    "0300",
                    "NVIDIA GeForce RTX 4080",
                    "0000:01:00.0",
                    "nouveau",
                ),
                pci(
                    0x1002,
                    0x13c0,
                    "0300",
                    "AMD Radeon graphics (integrated)",
                    "0000:7c:00.0",
                    "amdgpu",
                ),
            ],
            dmi("Micro-Star International Co., Ltd.", "MS-7E12", "desktop"),
        ),
        SampleCpu::Intel => (
            vec![
                pci(
                    0x8086,
                    0x7d55,
                    "0300",
                    "Intel Arc graphics (integrated)",
                    "0000:00:02.0",
                    "i915",
                ),
                pci(
                    0x8086,
                    0x7d1d,
                    "1200",
                    "Intel NPU",
                    "0000:00:0b.0",
                    "intel_vpu",
                ),
            ],
            dmi("LENOVO", "ThinkPad X1 Carbon Gen 12", "notebook"),
        ),
        SampleCpu::RyzenAi => (
            vec![
                pci(
                    0x1002,
                    0x150e,
                    "0300",
                    "AMD Radeon 890M (integrated)",
                    "0000:c4:00.0",
                    "amdgpu",
                ),
                pci(
                    0x1022,
                    0x17f0,
                    "1180",
                    "AMD XDNA 2 NPU",
                    "0000:c5:00.1",
                    "amdxdna",
                ),
            ],
            dmi(
                "Framework",
                "Laptop 13 (AMD Ryzen AI 300 Series)",
                "notebook",
            ),
        ),
        SampleCpu::Z13 => (
            vec![
                pci(
                    0x1002,
                    0x1586,
                    "0300",
                    "AMD Radeon 8060S (integrated)",
                    "0000:c4:00.0",
                    "amdgpu",
                ),
                pci(
                    0x1022,
                    0x17f0,
                    "1180",
                    "AMD XDNA 2 NPU",
                    "0000:c5:00.1",
                    "amdxdna",
                ),
            ],
            dmi("ASUSTeK COMPUTER INC.", "ROG Flow Z13 GZ302EA", "tablet"),
        ),
        SampleCpu::Old => (
            vec![pci(
                0x8086,
                0x0152,
                "0300",
                "Intel HD Graphics 2500",
                "0000:00:02.0",
                "i915",
            )],
            dmi("Dell Inc.", "OptiPlex 7010", "desktop"),
        ),
        SampleCpu::Spark => (
            vec![pci(
                0x10de,
                0x2e12,
                "0302",
                "NVIDIA GB10 (Blackwell, integrated)",
                "000f:01:00.0",
                "none",
            )],
            dmi("NVIDIA", "DGX Spark", "desktop"),
        ),
        SampleCpu::Snapdragon => (
            vec![
                dt(
                    DevKind::Gpu,
                    "qcom,adreno-43050c01",
                    "Qualcomm Adreno X1-85",
                    "msm",
                ),
                dt(
                    DevKind::Npu,
                    "qcom,fastrpc",
                    "Qualcomm Hexagon NPU",
                    "fastrpc",
                ),
            ],
            dmi(
                "Microsoft Corporation",
                "Microsoft Surface Pro, 11th Edition",
                "detachable",
            ),
        ),
    };
    Report {
        devices,
        dmi,
        json: "{\"version\":1,\"hardware\":{},\"smbios\":{}}\n".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LSBLK: &str = r#"{"blockdevices":[
      {"name":"zram0","path":"/dev/zram0","size":65425375232,"model":null,"tran":null,"type":"disk","ro":false,"fstype":"swap","label":null,"mountpoints":["[SWAP]"]},
      {"name":"nvme0n1","path":"/dev/nvme0n1","size":2048408248320,"model":"EG6 KIOXIA 2048GB","tran":"nvme","type":"disk","ro":false,"fstype":null,"label":null,"mountpoints":[null],
       "children":[{"name":"nvme0n1p1","path":"/dev/nvme0n1p1","size":1073741824,"model":null,"tran":"nvme","type":"part","ro":false,"fstype":"vfat","label":"ESP","mountpoints":["/boot"]},
                   {"name":"nvme0n1p2","path":"/dev/nvme0n1p2","size":2047333105664,"model":null,"tran":"nvme","type":"part","ro":false,"fstype":"zfs_member","label":"rpool","mountpoints":[null]}]},
      {"name":"sda","path":"/dev/sda","size":"64000000000","model":"Stick","tran":"usb","type":"disk","ro":"0","fstype":null,"label":null,"mountpoints":[null],
       "children":[{"name":"sda1","path":"/dev/sda1","size":"64000000000","type":"part","fstype":"iso9660","label":"SKETCH","mountpoints":["/iso"]}]},
      {"name":"vda","path":"/dev/vda","size":107374182400,"model":null,"tran":null,"type":"disk","ro":false,"fstype":null,"label":null,"mountpoints":[null]}
    ]}"#;

    #[test]
    fn lsblk_output_becomes_disks_with_their_use() {
        let mut ids = BTreeMap::new();
        ids.insert(
            "nvme0n1".to_string(),
            "/dev/disk/by-id/nvme-EG6_KIOXIA_2048GB_X".to_string(),
        );
        ids.insert("vda".to_string(), "/dev/disk/by-id/virtio-root".to_string());
        let disks =
            parse_lsblk(LSBLK, &ids, &|_| vec![], &["/dev/nvme0n1p2".into()], None).unwrap();
        assert_eq!(disks.len(), 3);
        let nvme = &disks[0];
        assert!(nvme.in_use.contains(&"Mounted at /boot".to_string()));
        assert!(
            nvme.in_use
                .contains(&"Part of an open ZFS pool".to_string())
        );
        assert_eq!(nvme.holds, "VFAT ESP, ZFS_MEMBER rpool · 2 partitions");
        assert!(nvme.blocked().is_some());
        let stick = &disks[1];
        assert!(stick.installer);
        assert_eq!(stick.size, 64_000_000_000);
        assert!(stick.blocked().is_some());
        let vda = &disks[2];
        assert_eq!(vda.kind, DiskKind::Virtual);
        assert_eq!(vda.holds, "Empty");
        assert!(vda.blocked().is_none());
    }

    #[test]
    fn readable_by_id_names_win() {
        assert!(by_id_rank("nvme-Samsung_SSD_990_PRO_2TB_S7K") < by_id_rank("nvme-eui.0025385b"));
        assert!(by_id_rank("ata-ST8000VN004") < by_id_rank("wwn-0x5000c500"));
    }
}
