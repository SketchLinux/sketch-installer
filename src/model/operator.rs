//! Sheet 1: region, the first account and the machine name.

use crate::model::{Msg, strength_bits};
use crate::secret::Secret;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keyboard {
    pub layout: &'static str,
    pub variant: &'static str,
    pub name: &'static str,
}

pub const KEYBOARDS: &[Keyboard] = &[
    Keyboard {
        layout: "us",
        variant: "",
        name: "English (US)",
    },
    Keyboard {
        layout: "us",
        variant: "intl",
        name: "English (US, international)",
    },
    Keyboard {
        layout: "us",
        variant: "dvorak",
        name: "English (Dvorak)",
    },
    Keyboard {
        layout: "gb",
        variant: "",
        name: "English (UK)",
    },
    Keyboard {
        layout: "de",
        variant: "",
        name: "German",
    },
    Keyboard {
        layout: "fr",
        variant: "",
        name: "French",
    },
    Keyboard {
        layout: "es",
        variant: "",
        name: "Spanish",
    },
    Keyboard {
        layout: "it",
        variant: "",
        name: "Italian",
    },
    Keyboard {
        layout: "jp",
        variant: "",
        name: "Japanese",
    },
];

/// `None` is "automatic": the time zone follows the location.
pub const ZONES: &[Option<&str>] = &[
    None,
    Some("America/New_York"),
    Some("America/Chicago"),
    Some("America/Los_Angeles"),
    Some("Europe/London"),
    Some("Europe/Berlin"),
    Some("Asia/Shanghai"),
    Some("Asia/Tokyo"),
    Some("UTC"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Locale {
    pub code: &'static str,
    pub name: &'static str,
    pub sample: &'static str,
}

pub const LOCALES: &[Locale] = &[
    Locale {
        code: "en_US.UTF-8",
        name: "English (US)",
        sample: "12/31/2026 · 1,234.5",
    },
    Locale {
        code: "en_GB.UTF-8",
        name: "English (UK)",
        sample: "31/12/2026 · 1,234.5",
    },
    Locale {
        code: "de_DE.UTF-8",
        name: "Deutsch",
        sample: "31.12.2026 · 1.234,5",
    },
    Locale {
        code: "fr_FR.UTF-8",
        name: "Français",
        sample: "31/12/2026 · 1 234,5",
    },
    Locale {
        code: "es_ES.UTF-8",
        name: "Español",
        sample: "31/12/2026 · 1.234,5",
    },
    Locale {
        code: "ja_JP.UTF-8",
        name: "日本語",
        sample: "2026/12/31 · 1,234.5",
    },
    Locale {
        code: "zh_CN.UTF-8",
        name: "中文",
        sample: "2026/12/31 · 1,234.5",
    },
];

/// Accounts of the base system; a person cannot take these names.
const RESERVED: &[&str] = &[
    "root",
    "bin",
    "daemon",
    "nobody",
    "sshd",
    "nixbld",
    "messagebus",
    "systemd-network",
    "polkituser",
    "greeter",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Root {
    /// No root password: the administrator uses sudo.
    #[default]
    Locked,
    /// Root gets the administrator's password.
    Same,
}

#[derive(Debug, Clone)]
pub struct Operator {
    pub keyboard: usize,
    pub zone: usize,
    pub locale: usize,
    pub full_name: String,
    pub user_name: String,
    /// Set once the person edits the user name; until then it follows the full name.
    pub user_touched: bool,
    pub host_name: String,
    pub password: Secret,
    pub password2: Secret,
    pub root: Root,
}

impl Default for Operator {
    fn default() -> Self {
        Self {
            keyboard: 0,
            zone: 0,
            locale: 0,
            full_name: String::new(),
            user_name: String::new(),
            user_touched: false,
            host_name: String::new(),
            password: Secret::default(),
            password2: Secret::default(),
            root: Root::Locked,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct OperatorCheck {
    pub full_name: Msg,
    pub user_name: Msg,
    pub host_name: Msg,
    pub password: Msg,
    pub password2: Msg,
    pub bits: u32,
    pub ok: bool,
}

impl Operator {
    pub fn keyboard(&self) -> Keyboard {
        KEYBOARDS.get(self.keyboard).copied().unwrap_or(Keyboard {
            layout: "us",
            variant: "",
            name: "English (US)",
        })
    }

    pub fn zone(&self) -> Option<&'static str> {
        ZONES.get(self.zone).copied().flatten()
    }

    pub fn locale(&self) -> Locale {
        LOCALES.get(self.locale).copied().unwrap_or(Locale {
            code: "en_US.UTF-8",
            name: "English (US)",
            sample: "12/31/2026 · 1,234.5",
        })
    }

    /// Sets the full name and, until the person edits it, derives the user
    /// name from its first word.
    pub fn set_full_name(&mut self, s: String) {
        self.full_name = s;
        if !self.user_touched {
            self.user_name = suggest_user_name(&self.full_name);
        }
    }

    pub fn check(&self) -> OperatorCheck {
        let mut c = OperatorCheck {
            ok: true,
            ..Default::default()
        };

        if self.full_name.trim().is_empty() {
            c.full_name = Msg::bad("Enter the name to show at login.");
            c.ok = false;
        } else if self.full_name.chars().any(char::is_control) {
            c.full_name = Msg::bad("Use letters, spaces and punctuation only.");
            c.ok = false;
        }

        match user_name_problem(&self.user_name) {
            Some(p) => {
                c.user_name = Msg::bad(p);
                c.ok = false;
            }
            None => c.user_name = Msg::good(format!("Home: /home/{}", self.user_name)),
        }

        match host_name_problem(&self.host_name) {
            Some(p) => {
                c.host_name = Msg::bad(p);
                c.ok = false;
            }
            None => c.host_name = Msg::good(format!("Reachable as {}.local", self.host_name)),
        }

        c.bits = strength_bits(self.password.expose());
        if self.password.is_empty() {
            c.password = Msg::note("At least 8 characters.");
            c.ok = false;
        } else if self.password.chars() < 8 {
            c.password = Msg::bad("Too short: use at least 8 characters.");
            c.ok = false;
        } else if c.bits < 50 {
            c.password = Msg::bad("Accepted, but easy to guess. A longer phrase is stronger.");
        } else {
            c.password = Msg::good("Strong enough.");
        }

        if self.password2.is_empty() {
            c.ok = false;
        } else if self.password2 != self.password {
            c.password2 = Msg::bad("The two passwords differ.");
            c.ok = false;
        } else {
            c.password2 = Msg::good("They match.");
        }
        c
    }
}

/// The first word of the full name, folded to what a user name allows.
pub fn suggest_user_name(full: &str) -> String {
    let first = full.split_whitespace().next().unwrap_or_default();
    let mut out: String = first
        .chars()
        .filter_map(|ch| {
            let ch = fold_accent(ch).to_ascii_lowercase();
            (ch.is_ascii_alphanumeric() || ch == '_' || ch == '-').then_some(ch)
        })
        .collect();
    while out.starts_with(|ch: char| !(ch.is_ascii_lowercase() || ch == '_')) {
        out.remove(0);
    }
    out.truncate(32);
    out
}

/// Latin letters with accents become their base letter; others are dropped later.
fn fold_accent(ch: char) -> char {
    match ch {
        'à'..='å' | 'À'..='Å' => 'a',
        'ç' | 'Ç' => 'c',
        'è'..='ë' | 'È'..='Ë' => 'e',
        'ì'..='ï' | 'Ì'..='Ï' => 'i',
        'ñ' | 'Ñ' => 'n',
        'ò'..='ö' | 'Ò'..='Ö' | 'ø' | 'Ø' => 'o',
        'ù'..='ü' | 'Ù'..='Ü' => 'u',
        'ý' | 'ÿ' | 'Ý' => 'y',
        _ => ch,
    }
}

pub fn user_name_problem(u: &str) -> Option<String> {
    if u.is_empty() {
        return Some("Enter a user name.".into());
    }
    let mut chars = u.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c == '_');
    let rest_ok =
        chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    if !first_ok || !rest_ok || u.len() > 32 {
        return Some("Start with a–z or _; then a–z, 0–9, _ or -; at most 32.".into());
    }
    if RESERVED.contains(&u) {
        return Some(format!("\"{u}\" belongs to the system. Choose another."));
    }
    None
}

pub fn host_name_problem(h: &str) -> Option<String> {
    if h.is_empty() {
        return Some("Enter a machine name.".into());
    }
    let ok_chars = h
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !ok_chars || h.starts_with('-') || h.ends_with('-') || h.len() > 63 {
        return Some("Use a–z, 0–9 and -, not at the start or end.".into());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_name_follows_full_name_until_edited() {
        let mut o = Operator::default();
        o.set_full_name("Ada Lovelace".into());
        assert_eq!(o.user_name, "ada");
        o.set_full_name("Émile Zola".into());
        assert_eq!(o.user_name, "emile");
        o.user_touched = true;
        o.user_name = "ez".into();
        o.set_full_name("Someone Else".into());
        assert_eq!(o.user_name, "ez");
        assert_eq!(suggest_user_name("42 Douglas"), "");
    }

    #[test]
    fn names_are_validated() {
        assert!(user_name_problem("ada").is_none());
        assert!(user_name_problem("_svc-1").is_none());
        assert!(user_name_problem("Ada").is_some());
        assert!(user_name_problem("1ada").is_some());
        assert!(user_name_problem("root").is_some());
        assert!(host_name_problem("analytical").is_none());
        assert!(host_name_problem("-x").is_some());
        assert!(host_name_problem("a_b").is_some());
    }

    #[test]
    fn passwords_must_match_and_be_long_enough() {
        let mut o = Operator::default();
        o.set_full_name("Ada Lovelace".into());
        o.host_name = "analytical".into();
        o.password = Secret::new("short");
        o.password2 = Secret::new("short");
        assert!(!o.check().ok);
        o.password = Secret::new("correct horse battery staple");
        o.password2 = Secret::new("correct horse battery stapel");
        assert!(!o.check().ok);
        o.password2 = Secret::new("correct horse battery staple");
        assert!(o.check().ok);
    }
}
