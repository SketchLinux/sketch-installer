//! Sheet 5: how many local snapshots to keep, and an optional remote backup.

use crate::model::Msg;
use crate::secret::Secret;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalKeep {
    pub hourly: u32,
    pub daily: u32,
    pub weekly: u32,
}

impl Default for LocalKeep {
    fn default() -> Self {
        Self {
            hourly: 24,
            daily: 14,
            weekly: 8,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteKeep {
    pub daily: u32,
    pub weekly: u32,
    pub monthly: u32,
}

impl Default for RemoteKeep {
    fn default() -> Self {
        Self {
            daily: 7,
            weekly: 4,
            monthly: 6,
        }
    }
}

/// Upper limits of the counters.
pub const MAX_HOURLY: u32 = 168;
pub const MAX_DAILY: u32 = 90;
pub const MAX_WEEKLY: u32 = 52;
pub const MAX_MONTHLY: u32 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Target {
    #[default]
    Skip,
    Disk,
    Sftp,
    S3,
    Proton,
    GoogleDrive,
    OneDrive,
    Dropbox,
}

impl Target {
    pub const ALL: [Target; 8] = [
        Target::Skip,
        Target::Disk,
        Target::Sftp,
        Target::S3,
        Target::Proton,
        Target::GoogleDrive,
        Target::OneDrive,
        Target::Dropbox,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Target::Skip => "Skip",
            Target::Disk => "External disk",
            Target::Sftp => "Another machine",
            Target::S3 => "S3 storage",
            Target::Proton => "Proton Drive",
            Target::GoogleDrive => "Google Drive",
            Target::OneDrive => "OneDrive",
            Target::Dropbox => "Dropbox",
        }
    }

    pub fn sub(self) -> &'static str {
        match self {
            Target::Skip => "Control Panel later",
            Target::Disk => "USB",
            Target::Sftp => "SFTP",
            Target::S3 => "any S3 service",
            Target::Proton => "user + 2FA",
            Target::GoogleDrive | Target::OneDrive | Target::Dropbox => "sign in",
        }
    }

    pub fn needs_network(self) -> bool {
        !matches!(self, Target::Skip | Target::Disk)
    }

    /// The preset of `services.sketch-backup.targets.<name>`.
    pub fn preset(self) -> Option<&'static str> {
        match self {
            Target::Proton => Some("proton-drive"),
            Target::GoogleDrive => Some("google-drive"),
            Target::OneDrive => Some("onedrive"),
            Target::Dropbox => Some("dropbox"),
            _ => None,
        }
    }

    /// The provider's sign-in host, for targets that sign in on a web page.
    pub fn web(self) -> Option<&'static str> {
        match self {
            Target::GoogleDrive => Some("accounts.google.com"),
            Target::OneDrive => Some("login.microsoftonline.com"),
            Target::Dropbox => Some("www.dropbox.com"),
            _ => None,
        }
    }

    /// The domains the sign-in may show pages from (a domain covers its
    /// subdomains): the sign-in page of `web` and the pages it may pass
    /// through, such as Microsoft's page for personal accounts.
    pub fn web_domains(self) -> &'static [&'static str] {
        match self {
            Target::GoogleDrive => &["accounts.google.com", "accounts.youtube.com"],
            Target::OneDrive => &[
                "login.microsoftonline.com",
                "login.microsoft.com",
                "login.live.com",
                "account.live.com",
            ],
            Target::Dropbox => &["www.dropbox.com"],
            _ => &[],
        }
    }

    /// The rclone backend type and remote name.
    pub fn rclone(self) -> Option<(&'static str, &'static str)> {
        match self {
            Target::Proton => Some(("protondrive", "protondrive")),
            Target::GoogleDrive => Some(("drive", "gdrive")),
            Target::OneDrive => Some(("onedrive", "onedrive")),
            Target::Dropbox => Some(("dropbox", "dropbox")),
            _ => None,
        }
    }
}

/// The token a provider's sign-in page gave back, and the account it names.
#[derive(Debug, Clone)]
pub struct SignIn {
    pub account: String,
    pub token: Secret,
}

#[derive(Debug, Clone, Default)]
pub struct Fields {
    pub disk: Option<String>,
    pub host: String,
    pub user: String,
    pub path: String,
    pub endpoint: String,
    pub bucket: String,
    pub key_id: String,
    pub secret: Secret,
    pub proton_user: String,
    pub proton_pass: Secret,
    pub proton_2fa: String,
}

#[derive(Debug, Clone)]
pub struct Backup {
    pub local: LocalKeep,
    pub remote: RemoteKeep,
    pub target: Target,
    pub fields: Fields,
    pub signed_in: Option<SignIn>,
    /// The key that encrypts the remote backup, made once per install.
    pub recovery_key: Secret,
    pub key_saved: bool,
}

impl Default for Backup {
    fn default() -> Self {
        Self {
            local: LocalKeep::default(),
            remote: RemoteKeep::default(),
            target: Target::Skip,
            fields: Fields::default(),
            signed_in: None,
            recovery_key: recovery_key(),
            key_saved: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct BackupCheck {
    pub target: Msg,
    pub key: Msg,
    pub ok: bool,
    /// What the status line says when Next is pressed too early.
    pub blocker: Option<&'static str>,
}

impl Backup {
    pub fn target_ok(&self) -> bool {
        let f = &self.fields;
        let set = |s: &str| !s.trim().is_empty();
        match self.target {
            Target::Skip => true,
            Target::Disk => f.disk.is_some(),
            Target::Sftp => set(&f.host) && set(&f.user) && set(&f.path),
            Target::S3 => {
                set(&f.endpoint) && set(&f.bucket) && set(&f.key_id) && !f.secret.is_empty()
            }
            Target::Proton => set(&f.proton_user) && !f.proton_pass.is_empty(),
            Target::GoogleDrive | Target::OneDrive | Target::Dropbox => self.signed_in.is_some(),
        }
    }

    pub fn check(&self, online: bool) -> BackupCheck {
        let mut c = BackupCheck {
            ok: true,
            ..Default::default()
        };
        c.target = Msg::note(match self.target {
            Target::Skip => {
                "No remote backup now. Set one up any time in the Control Panel · Backup."
            }
            t if t.needs_network() && !online => "This needs a network: set one up on sheet 4.",
            t if t.web().is_some() => {
                "Signs in on the provider's own page; Sketch never sees your password."
            }
            Target::Sftp => {
                "Add this machine's SSH key on the server after the first boot (Control Panel · Backup)."
            }
            Target::Disk => {
                "This disk is erased at install and keeps an encrypted backup repository."
            }
            _ => "",
        });
        if self.target.needs_network() && !online {
            c.target = Msg::bad("This needs a network: set one up on sheet 4.");
            c.ok = false;
            c.blocker = Some("Set up a network on sheet 4, or choose Skip.");
        }
        if !self.target_ok() {
            c.ok = false;
            c.blocker = Some(if self.target.web().is_some() {
                "Sign in first, or choose Skip."
            } else {
                "Fill in the target, or choose Skip."
            });
        }
        let key_ok = self.target == Target::Skip || self.key_saved;
        c.key = if key_ok {
            Msg::note(
                "Saved on this machine in /persist/secrets. Without this key nobody, Sketch included, \
                 can read the backup.",
            )
        } else {
            Msg::bad(
                "Without this key nobody can read the backup if this machine is lost. Keep a copy \
                 away from it.",
            )
        };
        if !key_ok {
            c.ok = false;
            c.blocker = c
                .blocker
                .or(Some("Confirm that you saved the recovery key."));
        }
        c
    }

    /// The restic repository of the remote target.
    pub fn repository(&self, host: &str) -> Option<String> {
        let f = &self.fields;
        let or = |s: &str, d: &str| {
            let t = s.trim();
            if t.is_empty() {
                d.to_string()
            } else {
                t.to_string()
            }
        };
        let rclone = |remote: &str| format!("rclone:{remote}:Sketch/{host}");
        match self.target {
            Target::Skip => None,
            Target::Disk => Some("/run/media/backup/restic".into()),
            Target::Sftp => Some(format!(
                "sftp:{}@{}:{}/{host}",
                or(&f.user, "backup"),
                or(&f.host, "nas.local"),
                or(&f.path, "/srv/backup").trim_end_matches('/')
            )),
            Target::S3 => Some(format!(
                "s3:{}/{}/{host}",
                or(&f.endpoint, "https://s3.example.com").trim_end_matches('/'),
                or(&f.bucket, "bucket")
            )),
            t => t.rclone().map(|(_, remote)| rclone(remote)),
        }
    }
}

/// 15 characters from an alphabet without look-alikes, in groups of five.
pub fn recovery_key() -> Secret {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut bytes = [0u8; 15];
    // Without randomness there is no key: an empty key keeps the sheet from
    // completing, and the screen asks to retry.
    if getrandom::fill(&mut bytes).is_err() {
        return Secret::default();
    }
    let chars: Vec<char> = bytes
        .iter()
        .map(|b| char::from(ALPHABET.get(usize::from(*b) % 32).copied().unwrap_or(b'A')))
        .collect();
    let groups: Vec<String> = chars.chunks(5).map(|c| c.iter().collect()).collect();
    Secret::new(groups.join("-"))
}

/// How far back copies reach, in hours, for the timeline.
pub fn local_span_hours(k: &LocalKeep) -> u32 {
    if k.weekly > 0 {
        k.weekly * 168
    } else if k.daily > 0 {
        k.daily * 24
    } else {
        k.hourly.max(1)
    }
}

pub fn remote_span_hours(k: &RemoteKeep) -> u32 {
    if k.monthly > 0 {
        k.monthly * 730
    } else if k.weekly > 0 {
        k.weekly * 168
    } else {
        k.daily * 24
    }
}

pub fn human_span(h: u32) -> String {
    if h >= 24 * 60 {
        format!("{} months", (h as f32 / 24.0 / 30.0).round())
    } else if h >= 24 * 14 {
        format!("{} weeks", (h as f32 / 168.0).round())
    } else if h >= 48 {
        format!("{} days", (h as f32 / 24.0).round())
    } else {
        format!("{h} hours")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_keys_are_grouped_and_differ() {
        let a = recovery_key();
        let b = recovery_key();
        assert_eq!(a.expose().len(), 17);
        assert_eq!(a.expose().matches('-').count(), 2);
        assert_ne!(a, b);
    }

    #[test]
    fn a_remote_needs_its_fields_a_network_and_the_saved_key() {
        let mut b = Backup {
            target: Target::Sftp,
            ..Default::default()
        };
        assert!(!b.check(true).ok);
        b.fields.host = "nas.local".into();
        b.fields.user = "backup".into();
        b.fields.path = "/srv/backup/".into();
        assert!(!b.check(true).ok);
        b.key_saved = true;
        assert!(b.check(true).ok);
        assert!(!b.check(false).ok);
        assert_eq!(
            b.repository("analytical").unwrap(),
            "sftp:backup@nas.local:/srv/backup/analytical"
        );
        let skip = Backup::default();
        assert!(skip.check(false).ok);
    }
}
