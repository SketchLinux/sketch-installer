//! What the installer does to the machine, behind one trait: the real
//! implementation runs programs and writes files, the dry run only logs and
//! answers like a machine would, and the fake injects failures for tests.

pub mod real;
pub mod sim;
pub mod split;

use std::fmt;
use std::path::Path;

use crate::error::{Error, Result};
use crate::hostnix::HostModel;
use crate::log::{Kind, Logger};
use crate::model::backup::{SignIn, Target};
use crate::model::network::WgConfig;
use crate::secret::Secret;

/// What a command or a write changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Effect {
    /// Reads only.
    Read,
    /// Changes the live system only (files under /tmp, the network).
    Live,
    /// Changes the chosen disks or the system on them.
    Target,
}

/// A program to run. Secrets go on standard input, never in the arguments,
/// so they never reach the log.
#[derive(Debug, Clone)]
pub struct Cmd {
    pub program: String,
    pub args: Vec<String>,
    pub stdin: Option<Secret>,
    pub effect: Effect,
}

impl Cmd {
    pub fn new(effect: Effect, program: &str, args: &[&str]) -> Self {
        Self {
            program: program.to_string(),
            args: args.iter().map(|a| a.to_string()).collect(),
            stdin: None,
            effect,
        }
    }

    pub fn arg(mut self, a: impl Into<String>) -> Self {
        self.args.push(a.into());
        self
    }

    pub fn stdin(mut self, s: Secret) -> Self {
        self.stdin = Some(s);
        self
    }
}

impl fmt::Display for Cmd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&quote(&self.program))?;
        for a in &self.args {
            write!(f, " {}", quote(a))?;
        }
        if self.stdin.is_some() {
            f.write_str(" < (secret on standard input)")?;
        }
        Ok(())
    }
}

/// Quotes an argument for the log the way a shell would read it.
fn quote(s: &str) -> String {
    let plain = !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=@,+%#".contains(c));
    if plain {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Output {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Output {
    pub fn ok(&self) -> bool {
        self.code == 0
    }
}

/// What the network test needs to bring a Wi-Fi connection up for a moment.
#[derive(Debug, Clone)]
pub struct WifiTest {
    pub device: String,
    /// The NetworkManager keyfile of the profile, as it is saved.
    pub profile: Secret,
}

/// What the build gave: the system, the disk scripts, the disk plan
/// (`disko.devices.disk` as JSON), and the host files it was built from.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Built {
    pub toplevel: String,
    pub format: String,
    pub mount: String,
    pub plan: String,
    pub host: String,
    /// default.nix, rendered from the host model.
    pub host_nix: String,
    /// "facter.json" (the builder's own hardware report) or "hardware.nix".
    pub hardware_name: String,
    pub hardware: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Real,
    DryRun,
    Fake,
}

pub trait Backend: Send + Sync {
    fn mode(&self) -> Mode;

    /// Runs a program to its end, giving each line of output to `line` as it
    /// comes. A non-zero exit is an `Ok` output; `Err` means it could not run.
    fn run(&self, cmd: &Cmd, line: &mut dyn FnMut(&str)) -> Result<Output>;

    /// Writes a file atomically (a temporary file, then a rename) with `mode`.
    fn write_file(&self, path: &Path, data: &[u8], mode: u32, effect: Effect) -> Result<()>;
    fn read_file(&self, path: &Path) -> Result<Vec<u8>>;
    /// Names in a directory.
    fn read_dir(&self, path: &Path) -> Result<Vec<String>>;
    fn create_dir_all(&self, path: &Path, mode: u32, effect: Effect) -> Result<()>;
    fn remove_file(&self, path: &Path, effect: Effect) -> Result<()>;

    /// Starts a program and does not wait for it (the terminal, power off).
    fn spawn(&self, cmd: &Cmd) -> Result<()>;

    /// Brings a Wi-Fi profile up for a moment without saving it; says what
    /// was reached.
    fn test_wifi(&self, test: &WifiTest) -> Result<String>;
    /// Brings a WireGuard tunnel up for a moment without saving it.
    fn test_wireguard(&self, cfg: &WgConfig, profile: &Secret) -> Result<String>;
    /// Signs in to a cloud drive and returns the rclone configuration.
    fn sign_in(&self, target: Target, proton: Option<(&str, &Secret, &str)>) -> Result<SignIn>;

    /// Builds the system and its disk scripts from the host model: renders
    /// the host file, describes the hardware itself, and builds.
    fn build(&self, model: &HostModel, line: &mut dyn FnMut(&str)) -> Result<Built>;

    /// Writes the host files the system was built from into the new system
    /// (`/persist/etc/nixos`).
    fn write_config(&self, built: &Built) -> Result<()>;

    /// The point of no return: the chosen disks (by-id path and size) are
    /// checked once more and may be written from now on.
    fn arm(&self, _disks: &[(String, u64)]) -> Result<()> {
        Ok(())
    }

    /// The disks may no longer be written.
    fn disarm(&self) -> Result<()> {
        Ok(())
    }
}

/// Runs commands through a backend and logs every one with its exit code
/// and output.
pub struct Exec<'a> {
    pub backend: &'a dyn Backend,
    pub log: &'a Logger,
}

impl Exec<'_> {
    /// Runs `cmd`; a non-zero exit becomes [`Error::Command`].
    pub fn run(&self, cmd: &Cmd) -> Result<Output> {
        self.run_with(cmd, &mut |_| {})
    }

    pub fn run_with(&self, cmd: &Cmd, each: &mut dyn FnMut(&str)) -> Result<Output> {
        let out = self.try_run_with(cmd, each)?;
        if out.ok() {
            Ok(out)
        } else {
            let mut output = out.stderr.clone();
            if output.trim().is_empty() {
                output = out.stdout.clone();
            }
            Err(Error::Command {
                program: cmd.program.clone(),
                code: out.code,
                output,
            })
        }
    }

    /// Runs `cmd` and returns its output whatever the exit code.
    pub fn try_run(&self, cmd: &Cmd) -> Result<Output> {
        self.try_run_with(cmd, &mut |_| {})
    }

    pub fn try_run_with(&self, cmd: &Cmd, each: &mut dyn FnMut(&str)) -> Result<Output> {
        self.log.line(Kind::Command, cmd.to_string());
        let log = self.log;
        let result = self.backend.run(cmd, &mut |l: &str| {
            log.text(l);
            each(l);
        });
        match &result {
            Ok(o) if o.ok() => log.text("exit 0"),
            Ok(o) => log.fail(format!("exit {}", o.code)),
            Err(e) => log.fail(e.to_string()),
        }
        result
    }

    pub fn write(&self, path: &Path, data: &[u8], mode: u32, effect: Effect) -> Result<()> {
        self.log.line(
            Kind::Command,
            format!(
                "write {} (mode {mode:o}, {} bytes)",
                path.display(),
                data.len()
            ),
        );
        let r = self.backend.write_file(path, data, mode, effect);
        if let Err(e) = &r {
            self.log.fail(e.to_string());
        }
        r
    }

    pub fn mkdir(&self, path: &Path, mode: u32, effect: Effect) -> Result<()> {
        self.log.line(
            Kind::Command,
            format!("mkdir -p -m {mode:o} {}", path.display()),
        );
        let r = self.backend.create_dir_all(path, mode, effect);
        if let Err(e) = &r {
            self.log.fail(e.to_string());
        }
        r
    }

    pub fn remove(&self, path: &Path, effect: Effect) -> Result<()> {
        self.log
            .line(Kind::Command, format!("rm -f {}", path.display()));
        self.backend.remove_file(path, effect)
    }

    pub fn build(&self, model: &HostModel) -> Result<Built> {
        self.log.line(
            Kind::Command,
            format!(
                "build the system of {}{}",
                model.host,
                if model.nonfree {
                    " (proprietary drivers may be downloaded)"
                } else {
                    ", offline"
                }
            ),
        );
        let log = self.log;
        let r = self.backend.build(model, &mut |l: &str| log.text(l));
        match &r {
            Ok(b) => log.text(format!(
                "system {} · disk scripts {} {} · hardware from {}",
                b.toplevel, b.format, b.mount, b.hardware_name
            )),
            Err(e) => log.fail(e.to_string()),
        }
        r
    }

    pub fn write_config(&self, built: &Built) -> Result<()> {
        self.log.line(
            Kind::Command,
            format!(
                "write hosts/{}/default.nix and {} into the new system",
                built.host, built.hardware_name
            ),
        );
        let r = self.backend.write_config(built);
        if let Err(e) = &r {
            self.log.fail(e.to_string());
        }
        r
    }

    pub fn arm(&self, disks: &[(String, u64)]) -> Result<()> {
        let names: Vec<&str> = disks.iter().map(|(d, _)| d.as_str()).collect();
        self.log
            .line(Kind::Command, format!("arm the disks {}", names.join(" ")));
        let r = self.backend.arm(disks);
        if let Err(e) = &r {
            self.log.fail(e.to_string());
        }
        r
    }

    pub fn disarm(&self) -> Result<()> {
        self.log.line(Kind::Command, "disarm the disks");
        self.backend.disarm()
    }

    pub fn read(&self, path: &Path) -> Result<Vec<u8>> {
        self.backend.read_file(path)
    }

    pub fn list(&self, path: &Path) -> Result<Vec<String>> {
        self.backend.read_dir(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_print_like_a_shell_and_hide_stdin() {
        let c = Cmd::new(Effect::Read, "zfs", &["get", "-H", "it's"]).stdin(Secret::new("pw"));
        assert_eq!(
            c.to_string(),
            "zfs get -H 'it'\\''s' < (secret on standard input)"
        );
    }
}
