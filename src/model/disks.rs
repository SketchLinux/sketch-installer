//! Sheet 2: the disks, the pool layout, the boot partition and the
//! encryption passphrase.

use crate::model::{Msg, strength_bits};
use crate::secret::Secret;

/// The smallest disk the pool accepts: the system and room to update it.
pub const MIN_DISK_BYTES: u64 = 32_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskKind {
    Nvme,
    Sata,
    Usb,
    Virtual,
    Other,
}

impl DiskKind {
    pub fn label(self) -> &'static str {
        match self {
            DiskKind::Nvme => "NVMe SSD",
            DiskKind::Sata => "SATA",
            DiskKind::Usb => "USB",
            DiskKind::Virtual => "Virtual disk",
            DiskKind::Other => "Disk",
        }
    }
}

/// One whole disk as the installer found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disk {
    /// Kernel name, for example `nvme0n1`.
    pub dev: String,
    /// The stable path under /dev/disk/by-id, if the disk has one.
    pub by_id: Option<String>,
    pub model: String,
    pub size: u64,
    pub kind: DiskKind,
    /// What is on it now, for example "Empty" or "NTFS · 2 partitions".
    pub holds: String,
    /// True when it holds data that would be lost.
    pub has_data: bool,
    /// Why it cannot be part of the pool (mounted, swap, the installer stick, ...).
    pub in_use: Vec<String>,
    /// True for the stick the installer runs from.
    pub installer: bool,
}

impl Disk {
    /// Why this disk cannot be chosen, or `None` when it can.
    pub fn blocked(&self) -> Option<String> {
        if self.installer {
            return Some("This installer".into());
        }
        if let Some(why) = self.in_use.first() {
            return Some(why.clone());
        }
        if self.by_id.is_none() {
            return Some("No stable name under /dev/disk/by-id".into());
        }
        if self.size < MIN_DISK_BYTES {
            return Some(format!("Too small: needs {}", size_text(MIN_DISK_BYTES)));
        }
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Single,
    Stripe,
    Mirror,
    RaidZ(u8),
    Raid10,
}

impl Layout {
    pub const ALL: [Layout; 7] = [
        Layout::Single,
        Layout::Stripe,
        Layout::Mirror,
        Layout::RaidZ(1),
        Layout::RaidZ(2),
        Layout::RaidZ(3),
        Layout::Raid10,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Layout::Single => "Single",
            Layout::Stripe => "Stripe",
            Layout::Mirror => "Mirror",
            Layout::RaidZ(1) => "RAID-Z1",
            Layout::RaidZ(2) => "RAID-Z2",
            Layout::RaidZ(_) => "RAID-Z3",
            Layout::Raid10 => "Mirrors",
        }
    }

    pub fn sub(self) -> &'static str {
        match self {
            Layout::Single => "1 disk",
            Layout::Stripe => "RAID 0",
            Layout::Mirror => "RAID 1",
            Layout::RaidZ(1) => "parity 1",
            Layout::RaidZ(2) => "parity 2",
            Layout::RaidZ(_) => "parity 3",
            Layout::Raid10 => "RAID 10",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Layout::Single => "One disk, no redundancy: keep backups.",
            Layout::Stripe => "The disks add up, but one failed disk loses the whole pool.",
            Layout::Mirror => "Every disk holds a full copy; the pool lives while one disk does.",
            Layout::RaidZ(1) => "One disk's worth of parity: any one disk may fail.",
            Layout::RaidZ(2) => "Two disks' worth of parity: any two disks may fail.",
            Layout::RaidZ(_) => "Three disks' worth of parity: any three disks may fail.",
            Layout::Raid10 => {
                "Pairs of mirrors, in the order you picked: one disk of each pair may fail."
            }
        }
    }

    /// The same minimums as the distribution's storage module.
    pub fn min_disks(self) -> usize {
        match self {
            Layout::Single => 1,
            Layout::Stripe | Layout::Mirror => 2,
            Layout::RaidZ(p) => 2 + usize::from(p),
            Layout::Raid10 => 4,
        }
    }

    /// Why `n` disks do not fit this layout, or `None` when they do.
    pub fn misfit(self, n: usize) -> Option<String> {
        if self == Layout::Single && n != 1 {
            return Some("needs 1 disk".into());
        }
        if n < self.min_disks() {
            return Some(format!("needs ≥ {}", self.min_disks()));
        }
        if self == Layout::Raid10 && !n.is_multiple_of(2) {
            return Some("needs an even number".into());
        }
        if let Layout::RaidZ(p) = self
            && !(1..=3).contains(&p)
        {
            return Some("parity must be 1, 2 or 3".into());
        }
        None
    }

    /// A sensible layout for `n` disks.
    pub fn suggest(n: usize) -> Layout {
        match n {
            0 | 1 => Layout::Single,
            2 => Layout::Mirror,
            3 => Layout::RaidZ(1),
            4 => Layout::Raid10,
            _ => Layout::RaidZ(2),
        }
    }

    /// The ZFS vdev mode as the distribution's storage module names it.
    pub fn vdev_mode(self) -> &'static str {
        match self {
            Layout::Single | Layout::Stripe => "",
            Layout::Mirror | Layout::Raid10 => "mirror",
            Layout::RaidZ(1) => "raidz1",
            Layout::RaidZ(2) => "raidz2",
            Layout::RaidZ(_) => "raidz3",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EspSize {
    #[default]
    G1,
    G2,
    G4,
}

impl EspSize {
    pub const ALL: [EspSize; 3] = [EspSize::G1, EspSize::G2, EspSize::G4];

    /// The value of `sketch.storage.espSize`.
    pub fn nix(self) -> &'static str {
        match self {
            EspSize::G1 => "1G",
            EspSize::G2 => "2G",
            EspSize::G4 => "4G",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            EspSize::G1 => "1 GiB",
            EspSize::G2 => "2 GiB",
            EspSize::G4 => "4 GiB",
        }
    }

    pub fn sub(self) -> &'static str {
        match self {
            EspSize::G1 => "default",
            EspSize::G2 => "large kernels",
            EspSize::G4 => "room to spare",
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            EspSize::G1 => {
                "Holds the last 5 systems with their kernels. 1 GiB fits the CachyOS and upstream kernels."
            }
            EspSize::G2 => {
                "Room for larger kernels, such as the NVIDIA GB10 kernel, and their initrds."
            }
            EspSize::G4 => "Plenty of room; costs 4 GiB on every disk of the pool.",
        }
    }
}

/// What the installer knows about the TPM.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Tpm {
    /// A TPM 2.0 was found; the text names it.
    pub found: Option<String>,
}

/// A group of disks of the pool, in the order the operator picked them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vdev {
    pub mode: &'static str,
    /// Positions in the pick order (0 is disk0, which holds /boot).
    pub members: Vec<usize>,
}

#[derive(Debug, Clone, Default)]
pub struct Storage {
    /// Chosen disks, by their /dev/disk/by-id path, in pick order.
    pub picked: Vec<String>,
    pub layout: Option<Layout>,
    pub esp: EspSize,
    pub passphrase: Secret,
    pub passphrase2: Secret,
    pub usb_unlock: bool,
}

#[derive(Debug, Clone, Default)]
pub struct StorageCheck {
    pub layout: Msg,
    pub passphrase: Msg,
    pub passphrase2: Msg,
    pub usb: Msg,
    pub bits: u32,
    pub warnings: Vec<String>,
    pub ok: bool,
}

/// Usable size, how many disks may fail, and how many boot copies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Figures {
    pub usable: Option<u64>,
    pub survives: String,
    pub boot_copies: usize,
}

impl Storage {
    pub fn layout(&self) -> Layout {
        self.layout
            .unwrap_or_else(|| Layout::suggest(self.picked.len()))
    }

    /// Adds or removes a disk; switches to a suggested layout when the
    /// current one no longer fits.
    pub fn toggle(&mut self, by_id: &str) {
        if let Some(at) = self.picked.iter().position(|p| p == by_id) {
            self.picked.remove(at);
        } else {
            self.picked.push(by_id.to_string());
        }
        if self.layout().misfit(self.picked.len()).is_some() {
            self.layout = Some(Layout::suggest(self.picked.len()));
        }
    }

    /// Drops picked disks that are no longer offered (after a new scan).
    pub fn retain_available(&mut self, disks: &[Disk]) {
        self.picked.retain(|p| {
            disks
                .iter()
                .any(|d| d.by_id.as_deref() == Some(p) && d.blocked().is_none())
        });
    }

    pub fn vdevs(&self) -> Vec<Vdev> {
        let n = self.picked.len();
        match self.layout() {
            Layout::Raid10 => (0..n / 2)
                .map(|i| Vdev {
                    mode: "mirror",
                    members: vec![2 * i, 2 * i + 1],
                })
                .collect(),
            l => vec![Vdev {
                mode: l.vdev_mode(),
                members: (0..n).collect(),
            }],
        }
    }

    /// The picked disks, looked up in `disks`, in pick order.
    pub fn chosen<'a>(&self, disks: &'a [Disk]) -> Vec<&'a Disk> {
        self.picked
            .iter()
            .filter_map(|p| {
                disks
                    .iter()
                    .find(|d| d.by_id.as_deref() == Some(p.as_str()))
            })
            .collect()
    }

    pub fn figures(&self, disks: &[Disk]) -> Figures {
        let chosen = self.chosen(disks);
        let sizes: Vec<u64> = chosen.iter().map(|d| d.size).collect();
        let n = sizes.len();
        let smallest = sizes.iter().copied().min().unwrap_or(0);
        if n == 0 {
            return Figures {
                usable: None,
                survives: "—".into(),
                boot_copies: 0,
            };
        }
        let (usable, survives) = match self.layout() {
            Layout::Single | Layout::Stripe => (sizes.iter().sum(), "0 disks".to_string()),
            Layout::Mirror => (
                smallest,
                format!("{} disk{}", n - 1, if n > 2 { "s" } else { "" }),
            ),
            Layout::Raid10 => (
                sizes
                    .chunks(2)
                    .map(|c| c.iter().copied().min().unwrap_or(0))
                    .sum(),
                "1 per pair".to_string(),
            ),
            Layout::RaidZ(p) => (
                (n.saturating_sub(usize::from(p)) as u64) * smallest,
                format!("any {p}"),
            ),
        };
        // ZFS keeps about 3 % for its own use.
        Figures {
            usable: Some(usable / 100 * 97),
            survives,
            boot_copies: n,
        }
    }

    pub fn check(&self, disks: &[Disk], tpm: &Tpm) -> StorageCheck {
        let mut c = StorageCheck {
            ok: true,
            ..Default::default()
        };
        let l = self.layout();
        let n = self.picked.len();
        let chosen = self.chosen(disks);

        if n == 0 {
            c.layout = Msg::bad("Pick at least one disk in Table 1.");
            c.ok = false;
        } else if chosen.len() != n {
            c.layout = Msg::bad("A picked disk is no longer there. Pick the disks again.");
            c.ok = false;
        } else if let Some(why) = l.misfit(n) {
            c.layout = Msg::bad(format!("{} {why}.", l.name()));
            c.ok = false;
        } else {
            c.layout = Msg::note(l.description());
        }
        if let Some(d) = chosen.iter().find(|d| d.blocked().is_some()) {
            c.layout = Msg::bad(format!(
                "{} cannot be used: {}.",
                d.dev,
                d.blocked().unwrap_or_default()
            ));
            c.ok = false;
        }

        c.bits = strength_bits(self.passphrase.expose());
        if self.passphrase.is_empty() {
            c.passphrase = Msg::note("At least 8 characters; a long phrase is best.");
            c.ok = false;
        } else if self.passphrase.chars() < 8 {
            c.passphrase = Msg::bad("Too short: ZFS needs at least 8 characters.");
            c.ok = false;
        } else if self.passphrase.expose().len() > 512 {
            c.passphrase = Msg::bad("Too long: ZFS takes at most 512 bytes.");
            c.ok = false;
        } else if c.bits < 60 {
            c.passphrase = Msg::bad("Accepted, but this guards all your data: make it longer.");
        } else {
            c.passphrase = Msg::good("Strong enough.");
        }
        if self.passphrase2.is_empty() {
            c.ok = false;
        } else if self.passphrase2 != self.passphrase {
            c.passphrase2 = Msg::bad("The two passphrases differ.");
            c.ok = false;
        } else {
            c.passphrase2 = Msg::good("They match. Nobody can recover it if it is lost.");
        }

        c.usb = match &tpm.found {
            Some(name) => Msg::note(format!(
                "{name} found. Set up your USB key in the Sketch Control Panel after installation."
            )),
            None => Msg::note(
                "No TPM 2.0 found on this machine, so a USB key cannot be sealed to it. You type \
                 the passphrase at boot.",
            ),
        };
        if self.usb_unlock && tpm.found.is_none() {
            c.usb = Msg::bad("USB key unlock needs a TPM 2.0, and none was found.");
            c.ok = false;
        }

        c.warnings = self.warnings(disks);
        c
    }

    fn warnings(&self, disks: &[Disk]) -> Vec<String> {
        let mut w = Vec::new();
        let chosen = self.chosen(disks);
        for d in &chosen {
            if d.has_data {
                w.push(format!(
                    "{} holds {}: it is erased on the last sheet.",
                    d.dev, d.holds
                ));
            }
        }
        match self.layout() {
            Layout::Stripe => w.push("No redundancy: one failed disk loses the whole pool.".into()),
            Layout::Single => {
                w.push("No redundancy: keep backups (Sketch Control Panel · Backup).".into())
            }
            _ => {}
        }
        for v in self.vdevs() {
            if v.mode.is_empty() {
                continue;
            }
            let members: Vec<&&Disk> = v.members.iter().filter_map(|&i| chosen.get(i)).collect();
            let mut kinds: Vec<&str> = members.iter().map(|d| d.kind.label()).collect();
            kinds.dedup();
            if kinds.len() > 1 {
                w.push(format!(
                    "A {} mixes {}: it runs at the speed of the slowest.",
                    v.mode,
                    kinds.join(" and ")
                ));
            }
            let sizes: Vec<u64> = members.iter().map(|d| d.size).collect();
            if let (Some(&max), Some(&min)) = (sizes.iter().max(), sizes.iter().min())
                && max / 11 * 10 > min
            {
                w.push(format!(
                    "Each disk of a {} gives only {}, the size of the smallest.",
                    v.mode,
                    size_text(min)
                ));
            }
        }
        w.dedup();
        w
    }
}

/// Sizes as disk makers print them: decimal TB and GB.
pub fn size_text(b: u64) -> String {
    if b >= 1_000_000_000_000 {
        let tb = b as f64 / 1e12;
        if b >= 10_000_000_000_000 {
            format!("{tb:.0} TB")
        } else {
            format!("{tb:.1} TB")
        }
    } else {
        format!("{:.0} GB", b as f64 / 1e9)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn disk(dev: &str, size: u64) -> Disk {
        Disk {
            dev: dev.into(),
            by_id: Some(format!("/dev/disk/by-id/nvme-{dev}")),
            model: "Test".into(),
            size,
            kind: DiskKind::Nvme,
            holds: "Empty".into(),
            has_data: false,
            in_use: vec![],
            installer: false,
        }
    }

    #[test]
    fn layouts_follow_the_distribution_minimums() {
        assert!(Layout::Single.misfit(1).is_none());
        assert!(Layout::Single.misfit(2).is_some());
        assert!(Layout::Stripe.misfit(1).is_some());
        assert!(Layout::Mirror.misfit(2).is_none());
        assert!(Layout::RaidZ(1).misfit(2).is_some());
        assert!(Layout::RaidZ(1).misfit(3).is_none());
        assert!(Layout::RaidZ(2).misfit(3).is_some());
        assert!(Layout::RaidZ(3).misfit(5).is_none());
        assert!(Layout::Raid10.misfit(4).is_none());
        assert!(Layout::Raid10.misfit(5).is_some());
        assert!(Layout::Raid10.misfit(6).is_none());
    }

    #[test]
    fn raid10_pairs_disks_in_pick_order() {
        let mut s = Storage::default();
        for d in ["a", "b", "c", "d"] {
            s.toggle(d);
        }
        assert_eq!(s.layout(), Layout::Raid10);
        assert_eq!(
            s.vdevs(),
            vec![
                Vdev {
                    mode: "mirror",
                    members: vec![0, 1]
                },
                Vdev {
                    mode: "mirror",
                    members: vec![2, 3]
                },
            ]
        );
        s.toggle("b");
        assert_eq!(s.layout(), Layout::RaidZ(1));
        assert_eq!(s.picked, vec!["a", "c", "d"]);
    }

    #[test]
    fn blocked_disks_and_usb_unlock_without_tpm_fail_the_check() {
        let mut disks = vec![
            disk("nvme0n1", 2_000_000_000_000),
            disk("sdc", 32_000_000_000),
        ];
        disks[1].installer = true;
        let mut s = Storage {
            passphrase: Secret::new("vellum plotter ink 1946"),
            passphrase2: Secret::new("vellum plotter ink 1946"),
            ..Default::default()
        };
        s.toggle("/dev/disk/by-id/nvme-nvme0n1");
        let tpm = Tpm {
            found: Some("TPM 2.0".into()),
        };
        assert!(s.check(&disks, &tpm).ok);
        s.usb_unlock = true;
        assert!(s.check(&disks, &tpm).ok);
        assert!(!s.check(&disks, &Tpm::default()).ok);
        s.usb_unlock = false;
        s.toggle("/dev/disk/by-id/nvme-sdc");
        assert!(!s.check(&disks, &tpm).ok);
    }

    #[test]
    fn figures_count_parity_and_pairs() {
        let disks: Vec<Disk> = (0..4)
            .map(|i| disk(&format!("d{i}"), 1_000_000_000_000))
            .collect();
        let mut s = Storage::default();
        for d in &disks {
            s.toggle(d.by_id.as_deref().unwrap());
        }
        s.layout = Some(Layout::RaidZ(2));
        assert_eq!(s.figures(&disks).usable, Some(2_000_000_000_000 / 100 * 97));
        s.layout = Some(Layout::Raid10);
        assert_eq!(s.figures(&disks).survives, "1 per pair");
    }
}
