//! Sheet 3: the kernel, from the fixed set of the distribution, offered
//! only when this machine's CPU can run it.

use std::collections::BTreeSet;

/// x86-64 micro-architecture levels, as /proc/cpuinfo names the flags
/// (lzcnt appears as `abm`).
pub const LEVEL2: &[&str] = &["cx16", "lahf_lm", "popcnt", "sse4_1", "sse4_2", "ssse3"];
pub const LEVEL3: &[&str] = &[
    "avx", "avx2", "bmi1", "bmi2", "f16c", "fma", "abm", "movbe", "xsave",
];
pub const LEVEL4: &[&str] = &["avx512f", "avx512bw", "avx512cd", "avx512dq", "avx512vl"];

pub fn level_flags(n: u8) -> &'static [&'static str] {
    match n {
        2 => LEVEL2,
        3 => LEVEL3,
        4 => LEVEL4,
        _ => &[],
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    X86_64,
    Aarch64,
    Other,
}

impl Arch {
    pub fn name(self) -> &'static str {
        match self {
            Arch::X86_64 => "x86_64",
            Arch::Aarch64 => "aarch64",
            Arch::Other => "unknown",
        }
    }
}

/// Hardware that needs its own kernel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Generic,
    NvidiaGb10,
    SnapdragonX,
}

/// What the installer reads from /proc/cpuinfo and the firmware.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    pub arch: Arch,
    pub cpu: String,
    pub family: String,
    pub platform_name: String,
    pub platform: Platform,
    /// The vendor is AMD and the family is 19h or later (Zen 3 and later).
    pub amd_zen3_or_later: bool,
    pub flags: BTreeSet<String>,
}

impl Machine {
    pub fn has(&self, f: &str) -> bool {
        self.flags.contains(f)
    }

    /// The x86-64 feature level, 1 to 4 (0 on other architectures).
    pub fn level(&self) -> u8 {
        if self.arch != Arch::X86_64 {
            return 0;
        }
        let mut l = 1;
        for n in 2..=4 {
            if level_flags(n).iter().all(|f| self.has(f)) {
                l = n;
            } else {
                break;
            }
        }
        l
    }

    /// AMD Zen 4 or Zen 5: an AMD CPU of family 19h or later with AVX-512.
    pub fn zen4_class(&self) -> bool {
        self.amd_zen3_or_later && self.level() >= 4
    }

    /// The flags of levels 2 to `n` that this CPU lacks.
    pub fn missing(&self, n: u8) -> Vec<&'static str> {
        (2..=n)
            .flat_map(level_flags)
            .copied()
            .filter(|f| !self.has(f))
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kernel {
    CachyZen4,
    CachyV4,
    CachyV3,
    CachyV2,
    Upstream,
    NvidiaGb10,
    SnapdragonX,
}

impl Kernel {
    /// The value of `sketch.kernel`.
    pub fn nix(self) -> &'static str {
        match self {
            Kernel::CachyZen4 => "cachyos-zen4",
            Kernel::CachyV4 => "cachyos-x86-64-v4",
            Kernel::CachyV3 => "cachyos-x86-64-v3",
            Kernel::CachyV2 => "cachyos-x86-64-v2",
            Kernel::Upstream => "upstream",
            Kernel::NvidiaGb10 => "nvidia-gb10",
            Kernel::SnapdragonX => "snapdragon-x",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kernel::CachyZen4 => "CachyOS · Zen 4 / Zen 5",
            Kernel::CachyV4 => "CachyOS · x86-64-v4",
            Kernel::CachyV3 => "CachyOS · x86-64-v3",
            Kernel::CachyV2 => "CachyOS · x86-64-v2",
            Kernel::Upstream => "Upstream",
            Kernel::NvidiaGb10 => "NVIDIA GB10",
            Kernel::SnapdragonX => "Snapdragon X",
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            Kernel::CachyZen4 => "Tuned for AMD Zen 4 and Zen 5; uses AVX-512.",
            Kernel::CachyV4 => "For CPUs with AVX-512.",
            Kernel::CachyV3 => "For CPUs with AVX2, most from about 2015 on.",
            Kernel::CachyV2 => "For older CPUs with SSE4.2.",
            Kernel::Upstream => {
                "The kernel of nixpkgs as Linux releases it. Runs on any CPU of this architecture \
                 and if this disk moves to another computer."
            }
            Kernel::NvidiaGb10 => {
                "NVIDIA's kernel for the GB10 platform, built from NV-Kernels with the DGX Spark \
                 configuration. The GPU driver and the container toolkit need it."
            }
            Kernel::SnapdragonX => {
                "The upstream kernel with the linux-sp11 patches: touch screen and pen over SPI, \
                 the Surface controller, USB-C and sound."
            }
        }
    }

    /// The chain from the hardware to the scheduler, for fixed platforms.
    pub fn chain(self) -> &'static [&'static str] {
        match self {
            Kernel::NvidiaGb10 => &[
                "NV-Kernels",
                "DGX Spark config",
                "ZFS + ARM SIMD",
                "scx_lavd",
            ],
            Kernel::SnapdragonX => &[
                "Linux upstream",
                "linux-sp11 patches",
                "ZFS + ARM SIMD",
                "scx_lavd",
            ],
            _ => &[],
        }
    }

    /// The feature level a disk with this kernel needs, on x86-64.
    pub fn needs_level(self) -> u8 {
        match self {
            Kernel::CachyZen4 | Kernel::CachyV4 => 4,
            Kernel::CachyV3 => 3,
            Kernel::CachyV2 => 2,
            _ => 1,
        }
    }
}

/// One line of the kernel table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub kernel: Kernel,
    /// Why this CPU cannot run it, or `None` when it can.
    pub blocked: Option<String>,
}

/// Every kernel of this architecture, best first, with the reason when the
/// CPU cannot run it. Empty for a platform with a fixed kernel.
pub fn offers(m: &Machine) -> Vec<Offer> {
    if fixed(m).is_some() {
        return Vec::new();
    }
    let lacks = |n: u8| {
        let miss = m.missing(n);
        let shown: Vec<&str> = miss.iter().take(3).copied().collect();
        let more = miss.len().saturating_sub(3);
        let mut s = format!("this CPU lacks {}", shown.join(", "));
        if more > 0 {
            s.push_str(&format!(" and {more} more"));
        }
        s
    };
    match m.arch {
        Arch::X86_64 => vec![
            Offer {
                kernel: Kernel::CachyZen4,
                blocked: (!m.zen4_class()).then(|| "needs an AMD Zen 4 or Zen 5 CPU".to_string()),
            },
            Offer {
                kernel: Kernel::CachyV4,
                blocked: (m.level() < 4).then(|| lacks(4)),
            },
            Offer {
                kernel: Kernel::CachyV3,
                blocked: (m.level() < 3).then(|| lacks(3)),
            },
            Offer {
                kernel: Kernel::CachyV2,
                blocked: (m.level() < 2).then(|| lacks(2)),
            },
            Offer {
                kernel: Kernel::Upstream,
                blocked: None,
            },
        ],
        Arch::Aarch64 => vec![
            Offer {
                kernel: Kernel::Upstream,
                blocked: None,
            },
            Offer {
                kernel: Kernel::NvidiaGb10,
                blocked: Some("needs an NVIDIA GB10 machine".into()),
            },
            Offer {
                kernel: Kernel::SnapdragonX,
                blocked: Some("needs a Snapdragon X machine".into()),
            },
        ],
        Arch::Other => vec![Offer {
            kernel: Kernel::Upstream,
            blocked: None,
        }],
    }
}

/// The kernel this platform must use, if it has one.
pub fn fixed(m: &Machine) -> Option<Kernel> {
    match m.platform {
        Platform::NvidiaGb10 => Some(Kernel::NvidiaGb10),
        Platform::SnapdragonX => Some(Kernel::SnapdragonX),
        Platform::Generic => None,
    }
}

pub fn recommended(m: &Machine) -> Kernel {
    if let Some(k) = fixed(m) {
        return k;
    }
    offers(m)
        .into_iter()
        .find(|o| o.blocked.is_none())
        .map_or(Kernel::Upstream, |o| o.kernel)
}

/// The kernel to use: the operator's pick if this machine can run it,
/// otherwise the recommendation.
pub fn effective(m: &Machine, pick: Option<Kernel>) -> Kernel {
    if let Some(k) = fixed(m) {
        return k;
    }
    match pick {
        Some(k)
            if offers(m)
                .iter()
                .any(|o| o.kernel == k && o.blocked.is_none()) =>
        {
            k
        }
        _ => recommended(m),
    }
}

/// Reads the fields the installer needs from /proc/cpuinfo, plus firmware
/// strings (DMI product name, device-tree compatible list).
pub fn parse_machine(
    cpuinfo: &str,
    arch: Arch,
    dmi_product: &str,
    dt_compatible: &[String],
) -> Machine {
    let field = |key: &str| {
        cpuinfo.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            (k.trim() == key).then(|| v.trim().to_string())
        })
    };
    let flags: BTreeSet<String> = field("flags")
        .or_else(|| field("Features"))
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let vendor = field("vendor_id").unwrap_or_default();
    let family_num = field("cpu family").and_then(|f| f.parse::<u32>().ok());
    let model_num = field("model").and_then(|f| f.parse::<u32>().ok());

    let gb10 = dmi_product.contains("GB10") || dmi_product.contains("DGX Spark");
    let snapdragon = dt_compatible
        .iter()
        .any(|c| c.starts_with("qcom,x1e") || c.starts_with("qcom,x1p"));
    let platform = if gb10 {
        Platform::NvidiaGb10
    } else if snapdragon {
        Platform::SnapdragonX
    } else {
        Platform::Generic
    };

    let cpu = field("model name").unwrap_or_else(|| match platform {
        Platform::NvidiaGb10 => "NVIDIA GB10 · Cortex-X925 + Cortex-A725".into(),
        Platform::SnapdragonX => "Qualcomm Snapdragon X".into(),
        Platform::Generic => "Unknown processor".into(),
    });
    let family = match (vendor.as_str(), family_num, model_num) {
        ("AuthenticAMD", Some(f), _) => format!("AMD family {f:X}h"),
        ("GenuineIntel", Some(f), Some(m)) => format!("Intel family {f} model {m:X}h"),
        _ if arch == Arch::Aarch64 => "Arm".to_string(),
        _ => "—".to_string(),
    };
    let platform_name = match platform {
        Platform::NvidiaGb10 => format!("NVIDIA GB10 ({})", dmi_product.trim()),
        Platform::SnapdragonX => {
            let board = dt_compatible.first().cloned().unwrap_or_default();
            format!("Snapdragon X ({board})")
        }
        Platform::Generic if !dmi_product.trim().is_empty() => dmi_product.trim().to_string(),
        Platform::Generic => "—".to_string(),
    };
    Machine {
        arch,
        cpu,
        family,
        platform_name,
        platform,
        amd_zen3_or_later: vendor == "AuthenticAMD" && family_num.is_some_and(|f| f >= 0x19),
        flags,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn x86(vendor: &str, family: u32, flags: &[&str]) -> Machine {
        let info = format!(
            "vendor_id\t: {vendor}\ncpu family\t: {family}\nmodel\t\t: 97\nmodel name\t: Test CPU\nflags\t\t: fpu {}\n",
            flags.join(" ")
        );
        parse_machine(&info, Arch::X86_64, "Desktop", &[])
    }

    fn all_flags() -> Vec<&'static str> {
        [LEVEL2, LEVEL3, LEVEL4].concat()
    }

    #[test]
    fn zen5_gets_the_zen4_kernel() {
        let m = x86("AuthenticAMD", 26, &all_flags());
        assert_eq!(m.level(), 4);
        assert!(m.zen4_class());
        assert_eq!(recommended(&m), Kernel::CachyZen4);
        assert!(offers(&m).iter().all(|o| o.blocked.is_none()));
    }

    #[test]
    fn intel_without_avx512_gets_v3_and_v4_is_blocked_with_reason() {
        let m = x86("GenuineIntel", 6, &[LEVEL2, LEVEL3].concat());
        assert_eq!(m.level(), 3);
        assert_eq!(recommended(&m), Kernel::CachyV3);
        let v4 = offers(&m)
            .into_iter()
            .find(|o| o.kernel == Kernel::CachyV4)
            .unwrap();
        assert!(v4.blocked.unwrap().contains("avx512f"));
        // An AVX-512 Intel CPU is still not Zen 4 class.
        let m = x86("GenuineIntel", 6, &all_flags());
        assert_eq!(recommended(&m), Kernel::CachyV4);
    }

    #[test]
    fn old_cpu_falls_back_to_v2_and_a_blocked_pick_is_replaced() {
        let m = x86(
            "GenuineIntel",
            6,
            &[LEVEL2, &["avx", "f16c", "xsave"]].concat(),
        );
        assert_eq!(m.level(), 2);
        assert_eq!(effective(&m, Some(Kernel::CachyV3)), Kernel::CachyV2);
        assert_eq!(effective(&m, Some(Kernel::Upstream)), Kernel::Upstream);
        let m = x86("GenuineIntel", 6, &["popcnt"]);
        assert_eq!(recommended(&m), Kernel::Upstream);
    }

    #[test]
    fn fixed_platforms_from_firmware() {
        let info = "processor\t: 0\nFeatures\t: fp asimd sve2\nCPU implementer\t: 0x41\n";
        let spark = parse_machine(info, Arch::Aarch64, "Dell Pro Max with GB10 FCM1253", &[]);
        assert_eq!(fixed(&spark), Some(Kernel::NvidiaGb10));
        assert!(offers(&spark).is_empty());
        let sp = parse_machine(
            info,
            Arch::Aarch64,
            "",
            &["microsoft,denali".into(), "qcom,x1e80100".into()],
        );
        assert_eq!(effective(&sp, Some(Kernel::Upstream)), Kernel::SnapdragonX);
        let other = parse_machine(info, Arch::Aarch64, "Raspberry Pi", &[]);
        assert_eq!(recommended(&other), Kernel::Upstream);
    }
}
