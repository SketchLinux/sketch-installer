//! What the operator chooses on the sheets, and the rules each choice must
//! meet. Everything here is pure: no file, disk or network is touched.

pub mod backup;
pub mod disks;
pub mod hardware;
pub mod kernel;
pub mod network;
pub mod operator;

use std::collections::BTreeSet;

pub use backup::Backup;
pub use disks::Storage;
pub use kernel::Machine;
pub use network::Network;
pub use operator::Operator;

/// How a message under a field reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tone {
    #[default]
    Note,
    Good,
    Bad,
}

/// A message under a field.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Msg {
    pub tone: Tone,
    pub text: String,
}

impl Msg {
    pub fn note(t: impl Into<String>) -> Self {
        Self {
            tone: Tone::Note,
            text: t.into(),
        }
    }
    pub fn good(t: impl Into<String>) -> Self {
        Self {
            tone: Tone::Good,
            text: t.into(),
        }
    }
    pub fn bad(t: impl Into<String>) -> Self {
        Self {
            tone: Tone::Bad,
            text: t.into(),
        }
    }
    pub fn is_bad(&self) -> bool {
        self.tone == Tone::Bad
    }
}

/// A rough strength estimate of a password, in bits: the size of the
/// alphabet it draws from, over its length (repeats count less).
pub fn strength_bits(pw: &str) -> u32 {
    if pw.is_empty() {
        return 0;
    }
    let mut pool = 0u32;
    if pw.chars().any(|c| c.is_ascii_lowercase()) {
        pool += 26;
    }
    if pw.chars().any(|c| c.is_ascii_uppercase()) {
        pool += 26;
    }
    if pw.chars().any(|c| c.is_ascii_digit()) {
        pool += 10;
    }
    if pw.chars().any(|c| !(c.is_ascii_alphanumeric() || c == '_')) {
        pool += 33;
    }
    let unique = pw.chars().collect::<BTreeSet<_>>().len() as f64;
    let len = pw.chars().count() as f64;
    let bits = f64::from(pool.max(2)).log2() * len.min(unique * 1.5);
    bits.round() as u32
}

/// Every choice of the seven sheets.
#[derive(Debug, Clone, Default)]
pub struct Choices {
    pub operator: Operator,
    pub storage: Storage,
    pub kernel: Option<kernel::Kernel>,
    /// The tickbox for proprietary drivers.
    pub nonfree: bool,
    pub network: Network,
    pub backup: Backup,
}

/// The sheets of the installer, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Sheet {
    Operator,
    Disks,
    Kernel,
    Network,
    Backup,
    Review,
    Install,
}

impl Sheet {
    pub const ALL: [Sheet; 7] = [
        Sheet::Operator,
        Sheet::Disks,
        Sheet::Kernel,
        Sheet::Network,
        Sheet::Backup,
        Sheet::Review,
        Sheet::Install,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn name(self) -> &'static str {
        match self {
            Sheet::Operator => "Operator",
            Sheet::Disks => "Disks",
            Sheet::Kernel => "Kernel",
            Sheet::Network => "Network",
            Sheet::Backup => "Backup",
            Sheet::Review => "Review",
            Sheet::Install => "Install",
        }
    }

    pub fn next(self) -> Option<Sheet> {
        Sheet::ALL.get(self.index() + 1).copied()
    }

    pub fn prev(self) -> Option<Sheet> {
        self.index()
            .checked_sub(1)
            .and_then(|i| Sheet::ALL.get(i).copied())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strength_grows_with_length_and_alphabet() {
        assert_eq!(strength_bits(""), 0);
        assert!(strength_bits("aaaaaaaa") < strength_bits("abcdefgh"));
        assert!(strength_bits("correct horse battery staple") >= 60);
        assert!(strength_bits("Tr0ub4dor&3") > strength_bits("troubador"));
    }
}
