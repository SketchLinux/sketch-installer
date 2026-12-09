//! `sketch-installer-helper`: the only part of the installer that runs as
//! root. The installer's screens run as an ordinary user and send it one
//! typed operation at a time; the helper checks every argument again on its
//! own side, logs what it runs, and refuses anything that is not on its
//! list.
//!
//! The helper never runs a program or a system that its caller names. It
//! builds the new system itself, from the host's files the caller sends,
//! in a flake of its own under a root-only directory, and records what the
//! build gave; the disk scripts and `nixos-install` then run exactly those
//! outputs. Every other program has a fixed name, found in a PATH fixed
//! when the helper was built.
//!
//! Arming is the point of no return: the installer sends the chosen disks,
//! the helper reads them again itself and, when nothing changed, gives back
//! a token. Every operation that writes a disk or the new system needs that
//! token and may name only the armed disks.

use std::io::{BufRead, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::backend::real::Real;
use crate::backend::{Backend, Built, Cmd, Effect, Output};
use crate::error::{Error, Result};
use crate::hostnix::HostModel;
use crate::install::{POOL, by_id_paths, raw_device_names};
use crate::log::Logger;
use crate::probe::{Live, System};
use crate::secret::Secret;

/// Where the new system is mounted.
pub const ROOT: &str = "/mnt";
/// The passphrase file disko reads when it creates the pool.
pub const KEY_FILE: &str = "/tmp/zfs.key";
/// The helper's own state (the build, the armed disks) and log, root only.
pub const STATE_DIR: &str = "/run/sketch-installer-helper";
/// The flake the helper builds the new system from.
pub const FLAKE_DIR: &str = "/run/sketch-installer-helper/flake";
/// The distribution flake the build uses, fixed when the helper is built
/// (the live image registers `sketch` as the flake on the stick).
pub const SKETCH_FLAKE: &str = match option_env!("SKETCH_HELPER_FLAKE") {
    Some(f) => f,
    None => "sketch",
};
/// Where the helper finds its programs, fixed when it is built.
pub const HELPER_PATH: &str = match option_env!("SKETCH_HELPER_PATH") {
    Some(p) => p,
    None => "/run/wrappers/bin:/run/current-system/sw/bin",
};
/// What `nixos-enter` runs to install the boot loader.
pub const BOOTLOADER: &str =
    "NIXOS_INSTALL_BOOTLOADER=1 /nix/var/nix/profiles/system/bin/switch-to-configuration boot";
/// Programs the installer runs as its own user, never through the helper.
pub const USER_PROGRAMS: &[&str] = &[
    "nix",
    "nixos-generate-config",
    "mkpasswd",
    "rclone",
    "systemctl",
];

/// A disk the installer chose, as it read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArmDisk {
    pub by_id: String,
    pub size: u64,
}

/// Which disko script of the build to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Stage {
    Format,
    Mount,
}

/// Every operation the helper knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Op {
    /// The hardware report.
    Facter {},
    /// Build the system and its disk scripts from the host model: the
    /// helper renders the host file and reads the hardware itself.
    Build {
        model: Box<HostModel>,
    },
    /// Write the host files of the helper's own build into the new system.
    WriteConfig {},
    /// Check the chosen disks again and remember them: the point of no return.
    Arm {
        disks: Vec<ArmDisk>,
    },
    Disarm {},
    /// The partitions of an armed disk.
    ListParts {
        disk: String,
    },
    /// Erase the signatures on an armed disk or one of its partitions.
    Wipe {
        device: String,
    },
    /// Erase the partition table of an armed disk.
    Zap {
        disk: String,
    },
    Settle {},
    /// Run a disko script of the helper's own build.
    Disko {
        stage: Stage,
    },
    Unmount {},
    /// `zpool list` of rpool, or of every pool.
    PoolList {
        rpool: bool,
    },
    PoolExport {},
    PoolImport {},
    /// Load rpool's key; the passphrase comes as the request's secret.
    LoadKey {},
    /// `keystatus` or `keylocation` of rpool.
    PoolProperty {
        property: String,
    },
    Datasets {},
    Findmnt {
        path: String,
    },
    /// Copy the helper's own build into the new system.
    NixosInstall {},
    /// The closure of the built system as the new system's store sees it.
    StorePathInfo {},
    InstallBootLoader {},
    WriteFile {
        path: String,
        data: Vec<u8>,
        mode: u32,
    },
    ReadFile {
        path: String,
    },
    ReadDir {
        path: String,
    },
    Mkdir {
        path: String,
        mode: u32,
    },
    Remove {
        path: String,
    },
    /// Bring a NetworkManager profile up for a moment (it needs a file in /run).
    TestProfile {
        profile: String,
        device: Option<String>,
    },
}

/// One request: an operation, the token for operations past the point of
/// no return, and a secret for standard input.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub op: Op,
    pub token: Option<String>,
    pub secret: Option<String>,
}

/// What the helper answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Response {
    Output {
        code: i32,
        stdout: String,
        stderr: String,
    },
    Data {
        data: Vec<u8>,
    },
    Names {
        names: Vec<String>,
    },
    Armed {
        token: String,
    },
    Built {
        built: Built,
    },
    Done,
    Text {
        text: String,
    },
    Refused {
        message: String,
    },
    Failed {
        message: String,
    },
}

/// The armed disks, as the helper keeps them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Armed {
    pub token: String,
    pub disks: Vec<ArmDisk>,
}

fn refused(m: impl Into<String>) -> Error {
    Error::Invalid(format!("the helper refused: {}", m.into()))
}

fn args(cmd: &Cmd) -> Vec<&str> {
    cmd.args.iter().map(String::as_str).collect()
}

impl Op {
    /// The command an operation runs, if it runs one. The disko scripts and
    /// the system come from the helper's own build.
    pub fn to_cmd(&self, built: Option<&Built>) -> Option<Cmd> {
        let c = |effect, prog: &str, a: &[&str]| Some(Cmd::new(effect, prog, a));
        match self {
            Op::Facter {} => c(Effect::Read, "nixos-facter", &[]),
            Op::ListParts { disk } => c(Effect::Read, "lsblk", &["-nrpo", "NAME", disk]),
            Op::Wipe { device } => c(Effect::Target, "wipefs", &["--all", "--force", device]),
            Op::Zap { disk } => c(Effect::Target, "sgdisk", &["--zap-all", disk]),
            Op::Settle {} => c(Effect::Read, "udevadm", &["settle"]),
            Op::Disko {
                stage: Stage::Format,
            } => c(Effect::Target, &built?.format, &[]),
            Op::Disko {
                stage: Stage::Mount,
            } => c(Effect::Target, &built?.mount, &[]),
            Op::Unmount {} => c(Effect::Target, "umount", &["-R", ROOT]),
            Op::PoolList { rpool: true } => {
                c(Effect::Read, "zpool", &["list", "-H", "-o", "name", POOL])
            }
            Op::PoolList { rpool: false } => {
                c(Effect::Read, "zpool", &["list", "-H", "-o", "name"])
            }
            Op::PoolExport {} => c(Effect::Target, "zpool", &["export", POOL]),
            Op::PoolImport {} => c(Effect::Target, "zpool", &["import", "-N", "-R", ROOT, POOL]),
            Op::LoadKey {} => c(Effect::Live, "zfs", &["load-key", POOL]),
            Op::PoolProperty { property } => c(
                Effect::Read,
                "zfs",
                &["get", "-H", "-o", "value", property, POOL],
            ),
            Op::Datasets {} => c(
                Effect::Read,
                "zfs",
                &[
                    "list",
                    "-H",
                    "-o",
                    "name",
                    "-t",
                    "filesystem,snapshot",
                    "-r",
                    POOL,
                ],
            ),
            Op::Findmnt { path } => c(Effect::Read, "findmnt", &["-n", "-o", "TARGET", path]),
            Op::NixosInstall {} => c(
                Effect::Target,
                "nixos-install",
                &[
                    "--root",
                    ROOT,
                    "--no-root-passwd",
                    "--no-channel-copy",
                    "--no-bootloader",
                    "--system",
                    &built?.toplevel,
                ],
            ),
            Op::StorePathInfo {} => c(
                Effect::Read,
                "nix",
                &[
                    "path-info",
                    "--offline",
                    "--recursive",
                    "--store",
                    ROOT,
                    &built?.toplevel,
                ],
            ),
            Op::InstallBootLoader {} => c(
                Effect::Target,
                "nixos-enter",
                &["--root", ROOT, "-c", BOOTLOADER],
            ),
            _ => None,
        }
    }

    /// The operation for a command the install runs, if there is one. The
    /// command must be exactly the operation's command; a script or a
    /// system is recognised only as an output of `built`.
    pub fn from_cmd(cmd: &Cmd, built: Option<&Built>) -> Option<Op> {
        let a = args(cmd);
        let last = || a.last().map(|s| s.to_string()).unwrap_or_default();
        let prog = cmd.program.as_str();
        let candidate = match (prog, a.first().copied()) {
            ("nixos-facter", _) => Op::Facter {},
            ("lsblk", _) => Op::ListParts { disk: last() },
            ("wipefs", _) => Op::Wipe { device: last() },
            ("sgdisk", _) => Op::Zap { disk: last() },
            ("udevadm", _) => Op::Settle {},
            ("umount", _) => Op::Unmount {},
            ("zpool", Some("list")) => Op::PoolList {
                rpool: a.len() == 5,
            },
            ("zpool", Some("export")) => Op::PoolExport {},
            ("zpool", Some("import")) => Op::PoolImport {},
            ("zfs", Some("load-key")) => Op::LoadKey {},
            ("zfs", Some("get")) => Op::PoolProperty {
                property: a.get(4).map(|s| s.to_string()).unwrap_or_default(),
            },
            ("zfs", Some("list")) => Op::Datasets {},
            ("findmnt", _) => Op::Findmnt { path: last() },
            ("nixos-install", _) => Op::NixosInstall {},
            ("nix", Some("path-info")) if a.contains(&"--store") => Op::StorePathInfo {},
            ("nixos-enter", _) => Op::InstallBootLoader {},
            (p, _) if built.is_some_and(|b| b.format == p) => Op::Disko {
                stage: Stage::Format,
            },
            (p, _) if built.is_some_and(|b| b.mount == p) => Op::Disko {
                stage: Stage::Mount,
            },
            _ => return None,
        };
        let same = candidate
            .to_cmd(built)
            .is_some_and(|c| c.program == cmd.program && c.args == cmd.args);
        same.then_some(candidate)
    }

    /// Whether the operation needs the token of the armed disks.
    pub fn needs_token(&self) -> bool {
        match self {
            Op::Wipe { .. }
            | Op::Zap { .. }
            | Op::Disko { .. }
            | Op::Unmount {}
            | Op::PoolExport {}
            | Op::PoolImport {}
            | Op::NixosInstall {}
            | Op::InstallBootLoader {}
            | Op::WriteConfig {}
            | Op::Mkdir { .. } => true,
            Op::WriteFile { path, .. } | Op::Remove { path } => path != KEY_FILE,
            _ => false,
        }
    }

    /// Whether the operation uses the helper's build.
    fn needs_build(&self) -> bool {
        matches!(
            self,
            Op::Disko { .. } | Op::NixosInstall {} | Op::StorePathInfo {} | Op::WriteConfig {}
        )
    }
}

/// A path under the new system's mount point, with no `..` and nothing odd.
fn under_root(p: &str) -> bool {
    let path = Path::new(p);
    path.is_absolute()
        && path.starts_with(ROOT)
        && !p.contains('\0')
        && path
            .components()
            .all(|c| matches!(c, Component::RootDir | Component::Normal(_)))
}

fn by_id(p: &str) -> bool {
    let name = p.strip_prefix("/dev/disk/by-id/").unwrap_or_default();
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:+@-".contains(c))
}

fn device_name(d: &str) -> bool {
    !d.is_empty()
        && d.len() <= 15
        && d.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// The helper's state that a request is checked against.
#[derive(Debug, Clone, Default)]
pub struct State {
    pub armed: Option<Armed>,
    pub built: Option<Built>,
}

/// Checks a request against the helper's state. `parts` lists the
/// partitions of a disk, `script` reads a script of the build; both run only
/// when needed.
pub fn validate(
    req: &Request,
    state: &State,
    parts: &dyn Fn(&str) -> Result<Vec<String>>,
    script: &dyn Fn(&str) -> Result<String>,
) -> Result<()> {
    let op = &req.op;
    let armed = state.armed.as_ref();
    if op.needs_token() {
        match (armed, &req.token) {
            (Some(a), Some(t)) if *t == a.token => {}
            (None, _) => {
                return Err(refused(
                    "no disks are armed; this operation writes the disks",
                ));
            }
            _ => return Err(refused("the token does not match the armed disks")),
        }
    }
    if op.needs_build() && state.built.is_none() {
        return Err(refused("the helper has built no system yet"));
    }
    let is_armed = |d: &str| armed.is_some_and(|a| a.disks.iter().any(|x| x.by_id == d));
    match op {
        Op::Build { model } => {
            if armed.is_some() {
                return Err(refused(
                    "the disks are armed; the system can no longer change",
                ));
            }
            model.validate().map_err(|e| refused(e.to_string()))?;
        }
        Op::Arm { disks } => {
            if disks.is_empty() || disks.iter().any(|d| !by_id(&d.by_id) || d.size == 0) {
                return Err(refused(
                    "arm needs disks named under /dev/disk/by-id with their sizes",
                ));
            }
            let mut ids: Vec<&str> = disks.iter().map(|d| d.by_id.as_str()).collect();
            ids.sort_unstable();
            ids.dedup();
            if ids.len() != disks.len() {
                return Err(refused("a disk is named twice"));
            }
        }
        Op::ListParts { disk } | Op::Zap { disk } => {
            if !by_id(disk) || !is_armed(disk) {
                return Err(refused(format!("{disk} is not an armed disk")));
            }
        }
        Op::Wipe { device } => {
            let ok = if by_id(device) {
                is_armed(device)
            } else {
                let mut found = false;
                for d in armed.map(|a| a.disks.clone()).unwrap_or_default() {
                    if parts(&d.by_id)?.iter().any(|p| p == device) {
                        found = true;
                    }
                }
                found
            };
            if !ok {
                return Err(refused(format!(
                    "{device} is not an armed disk or one of its partitions"
                )));
            }
        }
        Op::Disko { stage } => {
            // A second guard on the helper's own script: it may name only
            // armed disks, and no disk by its kernel name.
            let built = state
                .built
                .as_ref()
                .ok_or_else(|| refused("the helper has built no system yet"))?;
            let path = if *stage == Stage::Format {
                &built.format
            } else {
                &built.mount
            };
            let text = script(path)?;
            if let Some(other) = by_id_paths(&text).iter().find(|d| !is_armed(d)) {
                return Err(refused(format!(
                    "the script names {other}, which is not armed"
                )));
            }
            if let Some(raw) = raw_device_names(&text).into_iter().next() {
                return Err(refused(format!("the script names {raw} directly")));
            }
        }
        Op::PoolProperty { property } => {
            if !["keystatus", "keylocation"].contains(&property.as_str()) {
                return Err(refused(format!(
                    "the property {property} is not one the installer reads"
                )));
            }
        }
        Op::Findmnt { path } | Op::ReadDir { path } => {
            if !under_root(path) {
                return Err(refused(format!("{path} is not under {ROOT}")));
            }
        }
        Op::WriteFile { path, mode, data } => {
            if !(under_root(path) || path == KEY_FILE) {
                return Err(refused(format!("{path} is not under {ROOT}")));
            }
            if ![0o600, 0o644].contains(mode) || (path == KEY_FILE && *mode != 0o600) {
                return Err(refused(format!("mode {mode:o} is not allowed for a file")));
            }
            if data.len() > 64 << 20 {
                return Err(refused("the file is too large"));
            }
        }
        Op::ReadFile { path } | Op::Remove { path } => {
            if !(under_root(path) || path == KEY_FILE) {
                return Err(refused(format!("{path} is not under {ROOT}")));
            }
        }
        Op::Mkdir { path, mode } => {
            if !under_root(path) || ![0o700, 0o755].contains(mode) {
                return Err(refused(format!("{path} (mode {mode:o}) is not allowed")));
            }
        }
        Op::LoadKey {} => {
            if req.secret.as_deref().is_none_or(str::is_empty) {
                return Err(refused("load-key needs the passphrase"));
            }
        }
        Op::TestProfile { profile, device } => {
            let ok = profile.len() < 65536
                && profile.contains("[connection]")
                && profile.lines().any(|l| l.starts_with("uuid="))
                && device.as_deref().is_none_or(device_name);
            if !ok {
                return Err(refused("the test profile is not a NetworkManager profile"));
            }
        }
        Op::Facter {}
        | Op::Disarm {}
        | Op::Settle {}
        | Op::Unmount {}
        | Op::PoolList { .. }
        | Op::PoolExport {}
        | Op::PoolImport {}
        | Op::Datasets {}
        | Op::NixosInstall {}
        | Op::StorePathInfo {}
        | Op::WriteConfig {}
        | Op::InstallBootLoader {} => {}
    }
    Ok(())
}

/// A path under `root` must stay there: the deepest part of it that exists,
/// with every link followed, is under `root`, and the path itself is not a
/// link.
pub fn contained(root: &Path, path: &Path) -> Result<()> {
    let escapes = || {
        refused(format!(
            "{} leads outside {}",
            path.display(),
            root.display()
        ))
    };
    let root = root.canonicalize().map_err(|e| Error::io(root, &e))?;
    if path
        .symlink_metadata()
        .is_ok_and(|m| m.file_type().is_symlink())
    {
        return Err(escapes());
    }
    let mut existing = path;
    while !existing.exists() {
        existing = existing.parent().ok_or_else(escapes)?;
    }
    let real = existing
        .canonicalize()
        .map_err(|e| Error::io(existing, &e))?;
    if real.starts_with(&root) {
        Ok(())
    } else {
        Err(escapes())
    }
}

/// The passphrase file may be read back only when the helper wrote it: a
/// regular file owned by root (in the sticky /tmp nobody else can replace it).
fn own_key_file() -> Result<()> {
    let m = Path::new(KEY_FILE)
        .symlink_metadata()
        .map_err(|e| Error::io(KEY_FILE, &e))?;
    if m.file_type().is_file() && m.uid() == 0 {
        Ok(())
    } else {
        Err(refused(format!("{KEY_FILE} is not the helper's own file")))
    }
}

// ---------------------------------------------------------------- the helper side

fn state_file(name: &str) -> PathBuf {
    Path::new(STATE_DIR).join(name)
}

fn load<T: for<'de> Deserialize<'de>>(name: &str) -> Option<T> {
    serde_json::from_slice(&std::fs::read(state_file(name)).ok()?).ok()
}

fn save<T: Serialize>(local: &Real, name: &str, value: &T) -> Result<()> {
    local.create_dir_all(Path::new(STATE_DIR), 0o700, Effect::Live)?;
    let json = serde_json::to_vec(value).map_err(|e| Error::Bug(e.to_string()))?;
    local.write_file(&state_file(name), &json, 0o600, Effect::Live)
}

fn token() -> Result<String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|e| Error::Bug(format!("no randomness for the token: {e}")))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// Reads the disks itself and arms them when nothing changed.
fn arm(disks: &[ArmDisk], log: &Logger, local: &Real) -> Result<String> {
    let system = Live {
        log: log.clone(),
        installer_device: None,
        helper: Vec::new(),
    };
    let now = system.disks()?;
    for want in disks {
        let Some(d) = now
            .iter()
            .find(|d| d.by_id.as_deref() == Some(want.by_id.as_str()))
        else {
            return Err(Error::DisksChanged(format!(
                "{} is no longer there.",
                want.by_id
            )));
        };
        if d.size != want.size {
            return Err(Error::DisksChanged(format!(
                "{} changed its size.",
                want.by_id
            )));
        }
        if let Some(why) = d.blocked() {
            return Err(Error::DiskInUse(format!("{}: {why}.", d.dev)));
        }
    }
    if system.open_pools()?.iter().any(|p| p == POOL) {
        return Err(Error::DiskInUse(
            "a pool named rpool is already open".into(),
        ));
    }
    let armed = Armed {
        token: token()?,
        disks: disks.to_vec(),
    };
    save(local, "armed.json", &armed)?;
    Ok(armed.token)
}

fn check_file(op: &Op) -> Result<()> {
    let root = Path::new(ROOT);
    match op {
        Op::WriteFile { path, .. } | Op::Remove { path } if path == KEY_FILE => {
            // Written anew through a temporary file; a link at the name is replaced, not followed.
            Ok(())
        }
        Op::ReadFile { path } if path == KEY_FILE => own_key_file(),
        Op::WriteFile { path, .. }
        | Op::Remove { path }
        | Op::ReadFile { path }
        | Op::ReadDir { path }
        | Op::Mkdir { path, .. } => contained(root, Path::new(path)),
        _ => Ok(()),
    }
}

fn execute(
    req: Request,
    state: &State,
    log: &Logger,
    local: &Real,
    line: &mut dyn FnMut(&str),
) -> Result<Response> {
    if let Some(mut cmd) = req.op.to_cmd(state.built.as_ref()) {
        cmd.stdin = req.secret.map(Secret::new);
        log.line(crate::log::Kind::Command, cmd.to_string());
        let out = local.run(&cmd, line)?;
        log.text(format!("exit {}", out.code));
        return Ok(Response::Output {
            code: out.code,
            stdout: out.stdout,
            stderr: out.stderr,
        });
    }
    log.line(crate::log::Kind::Command, short(&req.op));
    check_file(&req.op)?;
    Ok(match req.op {
        Op::Build { model } => {
            let built = local.build(&model, line)?;
            save(local, "built.json", &built)?;
            Response::Built { built }
        }
        Op::WriteConfig {} => {
            let built = state
                .built
                .as_ref()
                .ok_or_else(|| refused("the helper has built no system yet"))?;
            local.write_config(built)?;
            Response::Done
        }
        Op::Arm { disks } => Response::Armed {
            token: arm(&disks, log, local)?,
        },
        Op::Disarm {} => {
            local.remove_file(&state_file("armed.json"), Effect::Live)?;
            Response::Done
        }
        Op::WriteFile { path, data, mode } => {
            local.write_file(Path::new(&path), &data, mode, Effect::Target)?;
            Response::Done
        }
        Op::ReadFile { path } => Response::Data {
            data: local.read_file(Path::new(&path))?,
        },
        Op::ReadDir { path } => Response::Names {
            names: local.read_dir(Path::new(&path))?,
        },
        Op::Mkdir { path, mode } => {
            local.create_dir_all(Path::new(&path), mode, Effect::Target)?;
            contained(Path::new(ROOT), Path::new(&path))?;
            Response::Done
        }
        Op::Remove { path } => {
            local.remove_file(Path::new(&path), Effect::Target)?;
            Response::Done
        }
        Op::TestProfile { profile, device } => {
            let file = PathBuf::from(
                "/run/NetworkManager/system-connections/sketch-installer-test.nmconnection",
            );
            Response::Text {
                text: crate::nm::try_profile(&file, &Secret::new(profile), device.as_deref())?,
            }
        }
        other => return Err(Error::Bug(format!("{} has no way to run", short(&other)))),
    })
}

/// An operation for the log, without file contents or secrets.
fn short(op: &Op) -> String {
    match op {
        Op::WriteFile { path, data, mode } => {
            format!("write {path} ({} bytes, mode {mode:o})", data.len())
        }
        Op::TestProfile { device, .. } => format!(
            "test a network profile on {}",
            device.as_deref().unwrap_or("any device")
        ),
        Op::Build { model } => format!("build the system of {}", model.host),
        other => format!("{other:?}"),
    }
}

/// The helper program: one request on standard input; lines of output as
/// `l <line>`, then the response as `r <json>` on standard output.
pub fn main() -> std::process::ExitCode {
    let log = Logger::open(state_file("helper.log"));
    let local = Real {
        signin_browser: String::new(),
        scratch: PathBuf::from(STATE_DIR),
        path: Some(HELPER_PATH.to_string()),
    };
    let mut out = std::io::stdout().lock();
    let mut emit = |prefix: &str, s: &str| {
        let _ = writeln!(out, "{prefix} {s}");
        let _ = out.flush();
    };
    let mut input = String::new();
    let response = match std::io::stdin().take(96 << 20).read_to_string(&mut input) {
        Err(e) => Response::Failed {
            message: format!("the request could not be read: {e}"),
        },
        Ok(_) => match serde_json::from_str::<Request>(&input) {
            Err(e) => {
                log.fail(format!("refused a request that is not on the list: {e}"));
                Response::Refused {
                    message: format!("not an operation of the helper: {e}"),
                }
            }
            Ok(req) => {
                let state = State {
                    armed: load("armed.json"),
                    built: load("built.json"),
                };
                let parts = |disk: &str| -> Result<Vec<String>> {
                    let cmd = Cmd::new(Effect::Read, "lsblk", &["-nrpo", "NAME", disk]);
                    let o = local.run(&cmd, &mut |_| {})?;
                    Ok(o.stdout.lines().skip(1).map(str::to_string).collect())
                };
                let script = |p: &str| -> Result<String> {
                    Ok(String::from_utf8_lossy(&local.read_file(Path::new(p))?).to_string())
                };
                match validate(&req, &state, &parts, &script) {
                    Err(e) => {
                        log.fail(format!("refused {}: {e}", short(&req.op)));
                        Response::Refused {
                            message: e.to_string(),
                        }
                    }
                    Ok(()) => match execute(req, &state, &log, &local, &mut |l| emit("l", l)) {
                        Ok(r) => r,
                        Err(e) => {
                            log.fail(e.to_string());
                            Response::Failed {
                                message: e.to_string(),
                            }
                        }
                    },
                }
            }
        },
    };
    let json = serde_json::to_string(&response)
        .unwrap_or_else(|_| "{\"result\":\"failed\",\"message\":\"no answer\"}".into());
    emit("r", &json);
    std::process::ExitCode::SUCCESS
}

// ---------------------------------------------------------------- the installer side

/// Sends one request to the helper (`command` is how it is started, for
/// example `sudo -n sketch-installer-helper`) and gives each output line to `line`.
pub fn call(command: &[String], req: &Request, line: &mut dyn FnMut(&str)) -> Result<Response> {
    let (prog, rest) = command
        .split_first()
        .ok_or_else(|| Error::Bug("no helper command".into()))?;
    let spawn_err = |e: std::io::Error| Error::Spawn {
        program: prog.clone(),
        message: e.to_string(),
    };
    let mut child = Command::new(prog)
        .args(rest)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(spawn_err)?;
    let body = serde_json::to_vec(req).map_err(|e| Error::Bug(e.to_string()))?;
    if let Some(mut stdin) = child.stdin.take() {
        std::thread::spawn(move || {
            let _ = stdin.write_all(&body);
        });
    }
    let mut response = None;
    if let Some(stdout) = child.stdout.take() {
        for l in std::io::BufReader::new(stdout)
            .lines()
            .map_while(std::result::Result::ok)
        {
            if let Some(text) = l.strip_prefix("l ") {
                line(text);
            } else if let Some(json) = l.strip_prefix("r ") {
                response = serde_json::from_str::<Response>(json).ok();
            }
        }
    }
    let mut err = String::new();
    if let Some(mut stderr) = child.stderr.take() {
        let _ = stderr.read_to_string(&mut err);
    }
    let _ = child.wait();
    response.ok_or_else(|| Error::Spawn {
        program: prog.clone(),
        message: format!(
            "the helper gave no answer (is it allowed to run as root?) {}",
            err.trim()
        ),
    })
}

/// Turns a response into the installer's types.
pub fn into_output(r: Response) -> Result<Output> {
    match r {
        Response::Output {
            code,
            stdout,
            stderr,
        } => Ok(Output {
            code,
            stdout,
            stderr,
        }),
        other => Err(unexpected(other)),
    }
}

pub fn unexpected(r: Response) -> Error {
    match r {
        Response::Refused { message } => Error::Invalid(message),
        Response::Failed { message } => Error::Check(format!("the helper: {message}")),
        other => Error::Bug(format!("the helper answered {other:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn built() -> Built {
        Built {
            toplevel: "/nix/store/aaa-nixos-system".into(),
            format: "/nix/store/bbb-disko-format".into(),
            mount: "/nix/store/ccc-disko-mount".into(),
            plan: "{}".into(),
            host: "analytical".into(),
            host_nix: "{ }".into(),
            hardware_name: "facter.json".into(),
            hardware: "{}".into(),
        }
    }

    fn state(armed: bool, with_build: bool) -> State {
        State {
            armed: armed.then(|| Armed {
                token: "t0k3n".into(),
                disks: vec![ArmDisk {
                    by_id: "/dev/disk/by-id/nvme-A".into(),
                    size: 1000,
                }],
            }),
            built: with_build.then(built),
        }
    }

    fn req(op: Op, token: Option<&str>) -> Request {
        Request {
            op,
            token: token.map(str::to_string),
            secret: None,
        }
    }

    fn check(r: &Request, st: &State) -> Result<()> {
        validate(
            r,
            st,
            &|_| Ok(vec!["/dev/nvme0n1p1".into(), "/dev/nvme0n1p2".into()]),
            &|_| Ok("device=/dev/disk/by-id/nvme-A\nsgdisk /dev/disk/by-id/nvme-A-part1\n".into()),
        )
    }

    #[test]
    fn operations_off_the_list_are_refused() {
        for bad in [
            r#"{"op":{"op":"run","program":"sh","args":["-c","rm -rf /"]}}"#,
            r#"{"op":{"op":"wipe","device":"/dev/sda","extra":1}}"#,
            r#"{"op":{"op":"facter"},"shell":"yes"}"#,
            r#"{"op":{"op":"unmount"},"token":5}"#,
            // The caller never names a script or a system.
            r#"{"op":{"op":"disko","stage":"format","script":"/nix/store/x-evil"},"token":"t","secret":null}"#,
            r#"{"op":{"op":"disko","script":"/nix/store/x-evil"},"token":"t","secret":null}"#,
            r#"{"op":{"op":"nixos-install","system":"/nix/store/x-evil"},"token":"t","secret":null}"#,
            r#"{"op":{"op":"store-path-info","system":"/nix/store/x-evil"},"token":null,"secret":null}"#,
        ] {
            assert!(serde_json::from_str::<Request>(bad).is_err(), "{bad}");
        }
        assert!(
            serde_json::from_str::<Request>(r#"{"op":{"op":"facter"},"token":null,"secret":null}"#)
                .is_ok()
        );
    }

    #[test]
    fn nothing_runs_from_a_build_the_helper_did_not_make() {
        let disko = req(
            Op::Disko {
                stage: Stage::Format,
            },
            Some("t0k3n"),
        );
        assert!(check(&disko, &state(true, false)).is_err());
        assert!(check(&disko, &state(true, true)).is_ok());
        assert!(
            check(
                &req(Op::NixosInstall {}, Some("t0k3n")),
                &state(true, false)
            )
            .is_err()
        );
        assert!(check(&req(Op::StorePathInfo {}, None), &state(false, false)).is_err());
        // Commands map to the helper's own outputs only.
        let b = built();
        let own = Cmd::new(Effect::Target, &b.format, &[]);
        assert_eq!(
            Op::from_cmd(&own, Some(&b)),
            Some(Op::Disko {
                stage: Stage::Format
            })
        );
        assert_eq!(
            Op::from_cmd(
                &Cmd::new(Effect::Target, "/nix/store/zzz-other", &[]),
                Some(&b)
            ),
            None
        );
        assert_eq!(Op::from_cmd(&own, None), None);
        let other_system = Cmd::new(
            Effect::Target,
            "nixos-install",
            &[
                "--root",
                ROOT,
                "--no-root-passwd",
                "--no-channel-copy",
                "--no-bootloader",
                "--system",
                "/nix/store/zzz",
            ],
        );
        assert_eq!(Op::from_cmd(&other_system, Some(&b)), None);
    }

    #[test]
    fn the_build_is_fixed_once_the_disks_are_armed() {
        let model = crate::hostnix::tests::model();
        let build = |m: HostModel| req(Op::Build { model: Box::new(m) }, None);
        assert!(check(&build(model.clone()), &state(false, false)).is_ok());
        assert!(check(&build(model.clone()), &state(true, true)).is_err());
        let mut bad = model.clone();
        bad.host = "../x".into();
        assert!(check(&build(bad), &state(false, false)).is_err());
        let mut bad = model;
        bad.kernel = "x\"; system.activationScripts.a = \"".into();
        assert!(check(&build(bad), &state(false, false)).is_err());
    }

    #[test]
    fn a_build_from_nix_text_is_refused() {
        for bad in [
            r#"{"op":{"op":"build","input":{"host":"a","host_nix":"{ }","hardware_name":"facter.json","hardware":"","download":false}},"token":null,"secret":null}"#,
            r#"{"op":{"op":"build","model":{"host":"a"},"host_nix":"{ }"},"token":null,"secret":null}"#,
        ] {
            assert!(serde_json::from_str::<Request>(bad).is_err(), "{bad}");
        }
        let mut json = serde_json::to_value(Request {
            op: Op::Build {
                model: Box::new(crate::hostnix::tests::model()),
            },
            token: None,
            secret: None,
        })
        .unwrap();
        assert!(serde_json::from_value::<Request>(json.clone()).is_ok());
        json["op"]["model"]["hardware"] = serde_json::json!("{ }");
        assert!(serde_json::from_value::<Request>(json).is_err());
        // Writing the configuration needs the build and the token.
        assert!(check(&req(Op::WriteConfig {}, Some("t0k3n")), &state(true, false)).is_err());
        assert!(check(&req(Op::WriteConfig {}, None), &state(true, true)).is_err());
        assert!(check(&req(Op::WriteConfig {}, Some("t0k3n")), &state(true, true)).is_ok());
    }

    #[test]
    fn writing_the_disks_needs_the_token_and_only_armed_disks() {
        let zap = |d: &str, t| req(Op::Zap { disk: d.into() }, t);
        assert!(
            check(
                &zap("/dev/disk/by-id/nvme-A", Some("t0k3n")),
                &state(true, false)
            )
            .is_ok()
        );
        assert!(check(&zap("/dev/disk/by-id/nvme-A", None), &state(true, false)).is_err());
        assert!(
            check(
                &zap("/dev/disk/by-id/nvme-A", Some("wrong")),
                &state(true, false)
            )
            .is_err()
        );
        assert!(
            check(
                &zap("/dev/disk/by-id/nvme-A", Some("t0k3n")),
                &state(false, false)
            )
            .is_err()
        );
        assert!(
            check(
                &zap("/dev/disk/by-id/nvme-B", Some("t0k3n")),
                &state(true, false)
            )
            .is_err()
        );
        assert!(check(&zap("/dev/sda", Some("t0k3n")), &state(true, false)).is_err());
        let wipe = |d: &str| req(Op::Wipe { device: d.into() }, Some("t0k3n"));
        assert!(check(&wipe("/dev/nvme0n1p2"), &state(true, false)).is_ok());
        assert!(check(&wipe("/dev/sdb1"), &state(true, false)).is_err());
    }

    #[test]
    fn the_helpers_own_script_may_name_only_armed_disks() {
        let st = state(true, true);
        let r = req(
            Op::Disko {
                stage: Stage::Format,
            },
            Some("t0k3n"),
        );
        let with =
            |text: &'static str| validate(&r, &st, &|_| Ok(vec![]), &|_| Ok(text.to_string()));
        assert!(with("device=/dev/disk/by-id/nvme-A\n").is_ok());
        assert!(with("device=/dev/disk/by-id/nvme-B\n").is_err());
        assert!(with("wipefs /dev/sda\n").is_err());
    }

    #[test]
    fn paths_stay_under_the_mount_point() {
        let st = state(true, false);
        let w = |p: &str, mode| {
            req(
                Op::WriteFile {
                    path: p.into(),
                    data: vec![1],
                    mode,
                },
                Some("t0k3n"),
            )
        };
        assert!(check(&w("/mnt/persist/secrets/ada.hash", 0o600), &st).is_ok());
        assert!(check(&w("/mnt/../etc/shadow", 0o600), &st).is_err());
        assert!(check(&w("/etc/shadow", 0o600), &st).is_err());
        assert!(check(&w("/mnt/x", 0o4755), &st).is_err());
        assert!(check(&w("/mntx/a", 0o600), &st).is_err());
        let none = state(false, false);
        assert!(
            check(
                &req(
                    Op::WriteFile {
                        path: KEY_FILE.into(),
                        data: vec![1],
                        mode: 0o600
                    },
                    None
                ),
                &none
            )
            .is_ok()
        );
        assert!(
            check(
                &req(
                    Op::WriteFile {
                        path: KEY_FILE.into(),
                        data: vec![1],
                        mode: 0o644
                    },
                    None
                ),
                &none
            )
            .is_err()
        );
        assert!(
            check(
                &req(
                    Op::ReadDir {
                        path: "/home".into()
                    },
                    None
                ),
                &none
            )
            .is_err()
        );
        assert!(
            check(
                &req(
                    Op::PoolProperty {
                        property: "encryption".into()
                    },
                    None
                ),
                &none
            )
            .is_err()
        );
    }

    #[test]
    fn links_out_of_the_mount_point_are_refused() {
        let base = std::env::temp_dir().join(format!("sketch-helper-test-{}", std::process::id()));
        let root = base.join("mnt");
        let outside = base.join("outside");
        std::fs::create_dir_all(root.join("persist")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("escape")).unwrap();
        std::os::unix::fs::symlink(outside.join("f"), root.join("persist/link")).unwrap();
        assert!(contained(&root, &root.join("persist/new-file")).is_ok());
        assert!(contained(&root, &root.join("persist/new/deeper/file")).is_ok());
        assert!(contained(&root, &root.join("escape/file")).is_err());
        assert!(contained(&root, &root.join("escape/new/deeper")).is_err());
        assert!(contained(&root, &root.join("persist/link")).is_err());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn arm_checks_its_disks() {
        let one = |id: &str| ArmDisk {
            by_id: id.into(),
            size: 1,
        };
        let none = state(false, false);
        assert!(
            check(
                &req(
                    Op::Arm {
                        disks: vec![one("/dev/disk/by-id/nvme-A")]
                    },
                    None
                ),
                &none
            )
            .is_ok()
        );
        let twice = Op::Arm {
            disks: vec![one("/dev/disk/by-id/nvme-A"), one("/dev/disk/by-id/nvme-A")],
        };
        assert!(check(&req(twice, None), &none).is_err());
        assert!(
            check(
                &req(
                    Op::Arm {
                        disks: vec![one("/dev/sda")]
                    },
                    None
                ),
                &none
            )
            .is_err()
        );
    }

    #[test]
    fn commands_round_trip_and_others_have_no_operation() {
        let b = built();
        for op in [
            Op::Facter {},
            Op::Unmount {},
            Op::PoolList { rpool: true },
            Op::PoolList { rpool: false },
            Op::Datasets {},
            Op::InstallBootLoader {},
            Op::NixosInstall {},
            Op::StorePathInfo {},
            Op::Disko {
                stage: Stage::Mount,
            },
        ] {
            let cmd = op.to_cmd(Some(&b)).unwrap();
            assert_eq!(Op::from_cmd(&cmd, Some(&b)), Some(op));
        }
        assert_eq!(
            Op::from_cmd(
                &Cmd::new(Effect::Target, "zpool", &["destroy", POOL]),
                Some(&b)
            ),
            None
        );
        assert_eq!(
            Op::from_cmd(&Cmd::new(Effect::Target, "umount", &["-R", "/"]), Some(&b)),
            None
        );
        assert_eq!(
            Op::from_cmd(&Cmd::new(Effect::Target, "sh", &["-c", "x"]), Some(&b)),
            None
        );
    }
}
