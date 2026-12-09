//! The install: first the proofs, which write nothing to the chosen disks
//! (re-read the disks, build the whole system offline, check the disk plan
//! and the passphrase), then the point of no return, then the steps that
//! write the disks. Each step is checked before the next one starts, and
//! each can be run again after a failure.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::backend::{Backend, Cmd, Effect, Exec};
use crate::error::{Error, Result};
use crate::hostgen::{self, Data, nix_str};
use crate::log::Logger;
use crate::model::disks::{Disk, size_text};
use crate::probe::System;
use crate::secret::Secret;

/// Where disko's pool takes its passphrase from while it creates the pool
/// (fixed by the distribution's storage module).
pub const KEY_FILE: &str = "/tmp/zfs.key";
pub const POOL: &str = "rpool";
/// Datasets (and the snapshot) the distribution's storage module creates.
pub const DATASETS: &[&str] = &[
    "rpool/local/root",
    "rpool/local/root@blank",
    "rpool/local/nix",
    "rpool/safe/home",
    "rpool/safe/persist",
];

/// Where things are on the live system.
#[derive(Debug, Clone)]
pub struct Settings {
    /// The distribution flake on the stick, as a flake reference.
    pub sketch_flake: String,
    /// A scratch directory for the temporary flake.
    pub work: PathBuf,
    /// Where the new system is mounted.
    pub root: PathBuf,
    /// A writable place on the stick for the log when the install fails.
    pub stick_log_dir: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            sketch_flake: "path:/etc/sketch/flake".into(),
            work: PathBuf::from("/tmp/sketch-install"),
            root: PathBuf::from("/mnt"),
            stick_log_dir: None,
        }
    }
}

/// Everything the install needs, fixed when Install is pressed.
#[derive(Debug, Clone)]
pub struct Job {
    pub host: String,
    pub user: String,
    /// The chosen disks as they were read when they were chosen, in pick order.
    pub disks: Vec<Disk>,
    pub layout: String,
    pub passphrase: Secret,
    pub passphrase2: Secret,
    pub usb_unlock: bool,
    pub kernel: String,
    /// The host file with facter.json, and with a generic hardware.nix for
    /// when nixos-facter fails at install time.
    pub host_nix: String,
    pub host_nix_generic: String,
    /// Proprietary drivers are on; they are downloaded, so the build needs a network.
    pub nonfree: bool,
    pub secret_files: Vec<hostgen::File>,
}

impl Job {
    /// Builds the job from the sheets. Every sheet is checked again here,
    /// so a job that exists is one that passed all the checks.
    pub fn new(input: &hostgen::Input<'_>, tpm: &crate::model::disks::Tpm) -> Result<Job> {
        let c = input.choices;
        let op = c.operator.check();
        if !op.ok {
            return Err(Error::Invalid("Sheet 1 (Operator) is not complete.".into()));
        }
        let st = c.storage.check(input.disks, tpm);
        if !st.ok {
            return Err(Error::Invalid(format!(
                "Sheet 2 (Disks) is not complete: {}",
                st.layout.text
            )));
        }
        if !c.network.check(input.found).ok {
            return Err(Error::Invalid("Sheet 4 (Network) is not complete.".into()));
        }
        if !c.backup.check(c.network.online(input.found)).ok {
            return Err(Error::Invalid("Sheet 5 (Backup) is not complete.".into()));
        }
        if input.nonfree && c.nonfree && !c.network.online(input.found) {
            return Err(Error::Invalid(
                "Sheet 3 (Kernel): the proprietary drivers are downloaded during the install. Set up a network on sheet 4, or untick them."
                    .into(),
            ));
        }
        let disks: Vec<Disk> = c.storage.chosen(input.disks).into_iter().cloned().collect();
        if disks.is_empty() || disks.len() != c.storage.picked.len() {
            return Err(Error::Invalid("The chosen disks are not all there.".into()));
        }
        Ok(Job {
            host: c.operator.host_name.clone(),
            user: c.operator.user_name.clone(),
            disks,
            layout: c.storage.layout().name().to_string(),
            passphrase: c.storage.passphrase.clone(),
            passphrase2: c.storage.passphrase2.clone(),
            usb_unlock: c.storage.usb_unlock,
            kernel: input.kernel().nix().to_string(),
            host_nix: input.host_nix_with(true),
            host_nix_generic: input.host_nix_with(false),
            nonfree: input.nonfree,
            secret_files: input.secret_files(),
        })
    }

    /// Mount points of the boot partitions, relative to the new root.
    pub fn esp_mounts(&self) -> Vec<String> {
        (0..self.disks.len().max(1))
            .map(|i| match i {
                0 => "/boot".to_string(),
                1 => "/boot-fallback".to_string(),
                i => format!("/boot-fallback{i}"),
            })
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Step {
    ReadDisks,
    WriteHostFiles,
    HashPasswords,
    BuildSystem,
    CheckPlan,
    CheckKey,
    RereadDisks,
    Partition,
    Unlock,
    CopySystem,
    WriteSettings,
    BootLoader,
    Finish,
}

/// The index of the first step that writes the chosen disks.
pub const POINT_OF_NO_RETURN: usize = 7;

impl Step {
    pub const ALL: [Step; 13] = [
        Step::ReadDisks,
        Step::WriteHostFiles,
        Step::HashPasswords,
        Step::BuildSystem,
        Step::CheckPlan,
        Step::CheckKey,
        Step::RereadDisks,
        Step::Partition,
        Step::Unlock,
        Step::CopySystem,
        Step::WriteSettings,
        Step::BootLoader,
        Step::Finish,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    /// True for the steps after the point of no return.
    pub fn writes_disks(self) -> bool {
        self.index() >= POINT_OF_NO_RETURN
    }

    pub fn title(self) -> &'static str {
        match self {
            Step::ReadDisks => "Reading the disks again",
            Step::WriteHostFiles => "Writing the host files",
            Step::HashPasswords => "Hashing the passwords",
            Step::BuildSystem => "Building the system",
            Step::CheckPlan => "Checking the disk plan",
            Step::CheckKey => "Checking the passphrase",
            Step::RereadDisks => "Reading the disks a last time",
            Step::Partition => "Partitioning the disks",
            Step::Unlock => "Opening the pool with your passphrase",
            Step::CopySystem => "Copying the system",
            Step::WriteSettings => "Writing your settings",
            Step::BootLoader => "Installing the boot loader",
            Step::Finish => "Closing the pool",
        }
    }

    /// The program that does the work, for the step list.
    pub fn tool(self) -> &'static str {
        match self {
            Step::ReadDisks | Step::RereadDisks => "lsblk",
            Step::WriteHostFiles => "nixos-facter",
            Step::HashPasswords => "mkpasswd",
            Step::BuildSystem => "nix build",
            Step::CheckPlan => "disko",
            Step::CheckKey => "zfs.key",
            Step::Partition => "disko",
            Step::Unlock => "zpool import",
            Step::CopySystem => "nixos-install",
            Step::WriteSettings => "/persist",
            Step::BootLoader => "systemd-boot",
            Step::Finish => "zpool export",
        }
    }

    pub fn detail(self, job: &Job) -> String {
        let n = job.disks.len();
        let s = if n == 1 { "" } else { "s" };
        match self {
            Step::ReadDisks => format!("{n} disk{s} · by-id path, size, in use"),
            Step::WriteHostFiles => {
                format!("hosts/{} · facter.json · in a temporary flake", job.host)
            }
            Step::HashPasswords => "yescrypt · the passwords never reach a file".into(),
            Step::BuildSystem => {
                "offline, from this stick · the system and the disk scripts".into()
            }
            Step::CheckPlan => format!("disko dry run · only the {n} chosen disk{s}"),
            Step::CheckKey => {
                if job.usb_unlock {
                    "passphrase and TPM 2.0".into()
                } else {
                    "passphrase".into()
                }
            }
            Step::RereadDisks => "nothing has changed since you chose them".into(),
            Step::Partition => format!(
                "disko · GPT · ESP + ZFS on {n} disk{s} · {}",
                job.layout.to_lowercase()
            ),
            Step::Unlock => "export, import, load the key · proves the passphrase".into(),
            Step::CopySystem => "from this stick · no download".into(),
            Step::WriteSettings => format!("hosts/{} · secrets · network profiles", job.host),
            Step::BootLoader => format!("systemd-boot on {} ESP{s}", n.max(1)),
            Step::Finish => "the log is copied into the new system".into(),
        }
    }

    /// Share of the total time, roughly.
    pub fn weight(self) -> f32 {
        match self {
            Step::ReadDisks | Step::HashPasswords | Step::CheckKey | Step::RereadDisks => 1.0,
            Step::WriteHostFiles | Step::WriteSettings | Step::Finish => 2.0,
            Step::CheckPlan | Step::Unlock => 3.0,
            Step::Partition => 5.0,
            Step::BootLoader => 8.0,
            Step::BuildSystem => 14.0,
            Step::CopySystem => 55.0,
        }
    }

    /// What the chosen disks hold when this step fails.
    pub fn disk_state(self) -> &'static str {
        match self {
            s if !s.writes_disks() => "The disks are untouched: nothing was written to them.",
            Step::Partition => {
                "The disks may be partly erased: their partition tables or the pool can be incomplete. \
                 Nothing on them can be used now. Retry this step to partition them again."
            }
            Step::Unlock => {
                "The disks are partitioned and the encrypted pool exists, but it could not be opened \
                 again. Retry this step, or start over to partition them again."
            }
            Step::CopySystem => {
                "The pool and its datasets exist; the system is partly copied. Retry this step: \
                 paths that are already there are kept."
            }
            Step::WriteSettings => {
                "The system is copied; your settings are partly written. Retry this step: every file \
                 is written again."
            }
            Step::BootLoader => {
                "The system and your settings are on the disks, but the machine cannot start from \
                 them yet. Retry this step."
            }
            _ => {
                "Sketch is installed, but the pool could not be closed cleanly. Retry this step; if \
                 it fails again, restarting the machine also closes it."
            }
        }
    }
}

/// What the proofs found, for the steps after them.
#[derive(Debug, Default)]
struct Found {
    /// How the hardware is described: (file name, contents, host file).
    hardware: Option<(String, String, String)>,
    hashes: BTreeMap<String, String>,
    toplevel: Option<String>,
    format_script: Option<String>,
    mount_script: Option<String>,
    paths: usize,
    /// Set when a step past the point of no return has started, so that a
    /// start over only closes a pool the installer opened itself.
    touched_target: bool,
    key_written: bool,
}

pub struct Installer<'a> {
    exec: Exec<'a>,
    system: &'a dyn System,
    job: &'a Job,
    settings: &'a Settings,
    found: Found,
}

fn missing(what: &str) -> Error {
    Error::Bug(format!("{what} is not known; an earlier step was skipped"))
}

impl<'a> Installer<'a> {
    pub fn new(
        backend: &'a dyn Backend,
        log: &'a Logger,
        system: &'a dyn System,
        job: &'a Job,
        settings: &'a Settings,
    ) -> Self {
        Self {
            exec: Exec { backend, log },
            system,
            job,
            settings,
            found: Found::default(),
        }
    }

    fn log(&self) -> &Logger {
        self.exec.log
    }

    fn root(&self, rel: &str) -> PathBuf {
        self.settings.root.join(rel.trim_start_matches('/'))
    }

    fn root_s(&self) -> String {
        self.settings.root.display().to_string()
    }

    fn flake_dir(&self) -> PathBuf {
        self.settings.work.join("flake")
    }

    fn attr(&self, tail: &str) -> String {
        format!(
            "path:{}#nixosConfigurations.{}.config.{tail}",
            self.flake_dir().display(),
            nix_str(&self.job.host)
        )
    }

    /// Runs one step. Panics inside are turned into errors, so a bug in a
    /// step stops the install cleanly instead of killing the installer.
    pub fn run(&mut self, step: Step, progress: &mut dyn FnMut(f32)) -> Result<()> {
        self.log()
            .head(format!("Step {}: {}", step.index() + 1, step.title()));
        if step.writes_disks() {
            self.found.touched_target = true;
        }
        let r = catch_unwind(AssertUnwindSafe(|| self.step(step, progress)));
        let r = r.unwrap_or_else(|p| {
            let what = p
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| p.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown".into());
            Err(Error::Bug(what))
        });
        match &r {
            Ok(()) => self.log().head(format!("Step {} done", step.index() + 1)),
            Err(e) => self
                .log()
                .fail(format!("Step {} failed: {e}", step.index() + 1)),
        }
        r
    }

    fn step(&mut self, step: Step, progress: &mut dyn FnMut(f32)) -> Result<()> {
        match step {
            Step::ReadDisks | Step::RereadDisks => self.check_disks(),
            Step::WriteHostFiles => self.write_host_files(),
            Step::HashPasswords => self.hash_passwords(),
            Step::BuildSystem => self.build(progress),
            Step::CheckPlan => self.check_plan(),
            Step::CheckKey => self.check_key(),
            Step::Partition => self.partition(progress),
            Step::Unlock => self.unlock(),
            Step::CopySystem => self.copy_system(progress),
            Step::WriteSettings => self.write_settings(),
            Step::BootLoader => self.boot_loader(),
            Step::Finish => self.finish(),
        }
    }

    // ---- proofs: nothing here writes the chosen disks ----

    fn check_disks(&mut self) -> Result<()> {
        let now = self.system.disks()?;
        let mut seen = BTreeSet::new();
        for want in &self.job.disks {
            let id = want
                .by_id
                .as_deref()
                .ok_or_else(|| Error::Invalid(format!("{} has no stable name.", want.dev)))?;
            if !seen.insert(id) {
                return Err(Error::Invalid(format!("{id} is chosen twice.")));
            }
            let Some(d) = now.iter().find(|d| d.by_id.as_deref() == Some(id)) else {
                return Err(Error::DisksChanged(format!(
                    "{} ({id}) is no longer there.",
                    want.dev
                )));
            };
            if d.size != want.size {
                return Err(Error::DisksChanged(format!(
                    "{id} now reports {} instead of {}.",
                    size_text(d.size),
                    size_text(want.size)
                )));
            }
            if d.installer {
                return Err(Error::DiskInUse(format!(
                    "{} is the stick this installer runs from.",
                    d.dev
                )));
            }
            if let Some(u) = d.in_use.first() {
                return Err(Error::DiskInUse(format!("{}: {u}.", d.dev)));
            }
            self.log().text(format!(
                "{id}: {} · {} · not in use",
                d.dev,
                size_text(d.size)
            ));
        }
        let pools = self.system.open_pools()?;
        if pools.iter().any(|p| p == POOL) {
            return Err(Error::DiskInUse(
                "A pool named rpool is already open on this live system. Export it in the terminal \
                 (zpool export rpool) before you install."
                    .into(),
            ));
        }
        Ok(())
    }

    /// The hardware report of nixos-facter; when it fails, a generic
    /// hardware.nix from nixos-generate-config, with the reason in the log.
    fn describe_hardware(&self) -> Result<(String, String, String)> {
        let facter = self
            .exec
            .try_run(&Cmd::new(Effect::Read, "nixos-facter", &[]))?;
        let report = if facter.ok() {
            crate::model::hardware::parse_facter(&facter.stdout).map(|_| facter.stdout.clone())
        } else {
            Err(Error::Check(format!(
                "nixos-facter stopped with exit code {}",
                facter.code
            )))
        };
        match report {
            Ok(json) => Ok(("facter.json".into(), json, self.job.host_nix.clone())),
            Err(e) => {
                self.log().fail(format!(
                    "no hardware report ({e}); the system is described by a generic hardware.nix instead"
                ));
                let hw = self
                    .exec
                    .run(&Cmd::new(
                        Effect::Read,
                        "nixos-generate-config",
                        &["--no-filesystems", "--show-hardware-config"],
                    ))?
                    .stdout;
                if !hw.contains('{') {
                    return Err(Error::Check(
                        "nixos-generate-config printed no hardware configuration.".into(),
                    ));
                }
                Ok(("hardware.nix".into(), hw, self.job.host_nix_generic.clone()))
            }
        }
    }

    fn write_host_files(&mut self) -> Result<()> {
        let flake = self.flake_dir();
        let host_dir = flake.join("hosts").join(&self.job.host);
        self.exec.mkdir(&host_dir, 0o755, Effect::Live)?;
        let (name, body, host_nix) = self.describe_hardware()?;
        // A report left by an earlier attempt must not shadow a generic hardware.nix.
        for other in ["facter.json", "hardware.nix"] {
            if other != name {
                self.exec.remove(&host_dir.join(other), Effect::Live)?;
            }
        }
        let files = [
            (flake.join("flake.nix"), hostgen::flake_nix()),
            (host_dir.join("default.nix"), host_nix.clone()),
            (host_dir.join(&name), body.clone()),
        ];
        for (p, b) in &files {
            self.exec.write(p, b.as_bytes(), 0o644, Effect::Live)?;
            self.verify_file(p, b.as_bytes())?;
        }
        self.found.hardware = Some((name, body, host_nix));
        Ok(())
    }

    fn verify_file(&self, path: &Path, want: &[u8]) -> Result<()> {
        let got = self.exec.read(path)?;
        if got != want {
            return Err(Error::Check(format!(
                "{} does not read back as written.",
                path.display()
            )));
        }
        Ok(())
    }

    fn hash_passwords(&mut self) -> Result<()> {
        for f in &self.job.secret_files {
            let Data::PasswordHash(pw) = &f.data else {
                continue;
            };
            let out = self.exec.run(
                &Cmd::new(Effect::Read, "mkpasswd", &["--method=yescrypt", "--stdin"])
                    .stdin(pw.clone()),
            )?;
            let hash = out.stdout.trim().to_string();
            if !hash.starts_with("$y$") || hash.len() < 20 || hash.contains(char::is_whitespace) {
                return Err(Error::Check(
                    "mkpasswd did not print a yescrypt hash.".into(),
                ));
            }
            self.found.hashes.insert(f.path.clone(), hash);
        }
        Ok(())
    }

    fn nix_build(&self, tail: &str) -> Result<String> {
        let attr = self.attr(tail);
        let cmd = Cmd::new(
            Effect::Live,
            "nix",
            &[
                "build",
                "--no-link",
                "--print-out-paths",
                "--no-write-lock-file",
                "--override-input",
                "sketch",
            ],
        )
        .arg(&self.settings.sketch_flake);
        // Without proprietary drivers everything is on the stick; with them,
        // the drivers are downloaded.
        let cmd = if self.job.nonfree {
            cmd
        } else {
            cmd.arg("--offline")
        }
        .arg(attr);
        let out = self.exec.run(&cmd)?;
        let path = out
            .stdout
            .lines()
            .rev()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or_default();
        if !path.starts_with("/nix/store/") {
            return Err(Error::Check(format!(
                "nix build gave no store path for {tail}."
            )));
        }
        Ok(path.to_string())
    }

    fn build(&mut self, progress: &mut dyn FnMut(f32)) -> Result<()> {
        let toplevel = self.nix_build("system.build.toplevel")?;
        progress(0.6);
        let format = self.nix_build("system.build.formatScript")?;
        progress(0.75);
        let mount = self.nix_build("system.build.mountScript")?;
        progress(0.9);
        let out = self.exec.run(
            &Cmd::new(
                Effect::Read,
                "nix",
                &["path-info", "--offline", "--recursive"],
            )
            .arg(&toplevel),
        )?;
        let paths = out
            .stdout
            .lines()
            .filter(|l| l.starts_with("/nix/store/"))
            .count();
        if paths == 0 {
            return Err(Error::Check("The built system has no store paths.".into()));
        }
        self.log().text(format!(
            "system {toplevel}: {paths} store paths, all on this stick"
        ));
        self.found.toplevel = Some(toplevel);
        self.found.format_script = Some(format);
        self.found.mount_script = Some(mount);
        self.found.paths = paths;
        Ok(())
    }

    fn check_plan(&mut self) -> Result<()> {
        let want: Vec<String> = self
            .job
            .disks
            .iter()
            .filter_map(|d| d.by_id.clone())
            .collect();
        // The plan as Nix evaluates it: disk0, disk1, ... in pick order.
        let cmd = Cmd::new(
            Effect::Read,
            "nix",
            &[
                "eval",
                "--offline",
                "--json",
                "--no-write-lock-file",
                "--override-input",
                "sketch",
            ],
        )
        .arg(&self.settings.sketch_flake)
        .arg(self.attr("disko.devices.disk"));
        let out = self.exec.run(&cmd)?;
        let plan: serde_json::Value = serde_json::from_str(out.stdout.trim())
            .map_err(|e| Error::Check(format!("The disk plan could not be read: {e}")))?;
        let obj = plan
            .as_object()
            .ok_or_else(|| Error::Check("The disk plan is not a set of disks.".into()))?;
        if obj.len() != want.len() {
            return Err(Error::Check(format!(
                "The disk plan has {} disks; you chose {}.",
                obj.len(),
                want.len()
            )));
        }
        for (i, id) in want.iter().enumerate() {
            let dev = obj
                .get(&format!("disk{i}"))
                .and_then(|d| d.get("device"))
                .and_then(serde_json::Value::as_str);
            if dev != Some(id.as_str()) {
                return Err(Error::Check(format!(
                    "The disk plan puts {} at disk{i}, where you chose {id}.",
                    dev.unwrap_or("nothing")
                )));
            }
        }
        // The script that will write the disks: it may name only the chosen disks.
        let script_path = self
            .found
            .format_script
            .clone()
            .ok_or_else(|| missing("the disk script"))?;
        let script = String::from_utf8_lossy(&self.exec.read(Path::new(&script_path))?).to_string();
        let named = by_id_paths(&script);
        let chosen: BTreeSet<String> = want.iter().cloned().collect();
        if let Some(other) = named.difference(&chosen).next() {
            return Err(Error::Check(format!(
                "The disk script names {other}, which you did not choose."
            )));
        }
        if let Some(absent) = chosen.difference(&named).next() {
            return Err(Error::Check(format!(
                "The disk script does not name {absent}."
            )));
        }
        if let Some(raw) = raw_device_names(&script).into_iter().next() {
            return Err(Error::Check(format!(
                "The disk script names {raw} directly; only /dev/disk/by-id names are safe."
            )));
        }
        self.log().text(format!(
            "disk plan: {} · the script names only the chosen disks",
            want.join(", ")
        ));
        Ok(())
    }

    fn check_key(&mut self) -> Result<()> {
        let pw = &self.job.passphrase;
        if pw.chars() < 8 || pw.expose().len() > 512 {
            return Err(Error::Invalid(
                "The disk passphrase must have 8 characters to 512 bytes.".into(),
            ));
        }
        if self.job.passphrase2 != *pw {
            return Err(Error::Invalid("The two disk passphrases differ.".into()));
        }
        let key = Path::new(KEY_FILE);
        self.found.key_written = true;
        self.exec
            .write(key, pw.expose().as_bytes(), 0o600, Effect::Live)?;
        self.verify_file(key, pw.expose().as_bytes())?;
        if self.job.usb_unlock && self.system.tpm().found.is_none() {
            return Err(Error::Invalid(
                "USB key unlock is on, but no TPM 2.0 is found now. Turn it off on sheet 2.".into(),
            ));
        }
        Ok(())
    }

    // ---- past the point of no return ----

    fn try_cmd(&self, effect: Effect, program: &str, args: &[&str]) -> Result<bool> {
        Ok(self.exec.try_run(&Cmd::new(effect, program, args))?.ok())
    }

    fn release(&self) -> Result<()> {
        let root = self.root_s();
        self.try_cmd(Effect::Target, "umount", &["-R", &root])?;
        self.try_cmd(Effect::Target, "zpool", &["export", POOL])?;
        Ok(())
    }

    fn partition(&mut self, progress: &mut dyn FnMut(f32)) -> Result<()> {
        let format = self
            .found
            .format_script
            .clone()
            .ok_or_else(|| missing("the disk script"))?;
        let mount = self
            .found
            .mount_script
            .clone()
            .ok_or_else(|| missing("the mount script"))?;
        // The point of no return: the helper checks the disks once more
        // and from now on writes only these.
        let armed: Vec<(String, u64)> = self
            .job
            .disks
            .iter()
            .filter_map(|d| d.by_id.clone().map(|id| (id, d.size)))
            .collect();
        self.exec.arm(&armed)?;
        // A retry starts from a clean state.
        self.release()?;
        let n = self.job.disks.len().max(1) as f32;
        for (i, d) in self.job.disks.iter().enumerate() {
            let id = d
                .by_id
                .clone()
                .ok_or_else(|| missing("a disk's stable name"))?;
            let out = self
                .exec
                .run(&Cmd::new(Effect::Read, "lsblk", &["-nrpo", "NAME"]).arg(&id))?;
            for part in out
                .stdout
                .lines()
                .skip(1)
                .map(str::trim)
                .filter(|p| !p.is_empty())
            {
                self.exec.run(&Cmd::new(
                    Effect::Target,
                    "wipefs",
                    &["--all", "--force", part],
                ))?;
            }
            self.exec
                .run(&Cmd::new(Effect::Target, "wipefs", &["--all", "--force"]).arg(&id))?;
            self.exec
                .run(&Cmd::new(Effect::Target, "sgdisk", &["--zap-all"]).arg(&id))?;
            progress((i + 1) as f32 / n * 0.3);
        }
        self.exec
            .run(&Cmd::new(Effect::Read, "udevadm", &["settle"]))?;
        self.exec.run(&Cmd::new(Effect::Target, &format, &[]))?;
        progress(0.8);
        self.exec.run(&Cmd::new(Effect::Target, &mount, &[]))?;
        self.verify_pool()?;
        self.verify_mounts()
    }

    fn verify_pool(&self) -> Result<()> {
        let name = self.exec.run(&Cmd::new(
            Effect::Read,
            "zpool",
            &["list", "-H", "-o", "name", POOL],
        ))?;
        if name.stdout.trim() != POOL {
            return Err(Error::Check("The pool rpool is not open.".into()));
        }
        let loc = self.exec.run(&Cmd::new(
            Effect::Read,
            "zfs",
            &["get", "-H", "-o", "value", "keylocation", POOL],
        ))?;
        if loc.stdout.trim() != "prompt" {
            return Err(Error::Check(
                "The pool does not ask for the passphrase at boot (keylocation is not prompt)."
                    .into(),
            ));
        }
        let list = self.exec.run(&Cmd::new(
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
        ))?;
        let have: BTreeSet<&str> = list.stdout.lines().map(str::trim).collect();
        if let Some(m) = DATASETS.iter().find(|d| !have.contains(*d)) {
            return Err(Error::Check(format!("The dataset {m} is missing.")));
        }
        Ok(())
    }

    fn verify_mounts(&self) -> Result<()> {
        let mut want = vec![
            "/".to_string(),
            "/nix".into(),
            "/home".into(),
            "/persist".into(),
        ];
        want.extend(self.job.esp_mounts());
        for m in want {
            let p = self.root(&m).display().to_string();
            let p = p.trim_end_matches('/').to_string();
            let p = if p.is_empty() { "/".to_string() } else { p };
            let out = self.exec.try_run(&Cmd::new(
                Effect::Read,
                "findmnt",
                &["-n", "-o", "TARGET", &p],
            ))?;
            if !out.ok() || out.stdout.trim() != p {
                return Err(Error::Check(format!("{p} is not mounted.")));
            }
        }
        Ok(())
    }

    fn unlock(&mut self) -> Result<()> {
        let mount = self
            .found
            .mount_script
            .clone()
            .ok_or_else(|| missing("the mount script"))?;
        self.release()?;
        let root = self.root_s();
        self.exec.run(&Cmd::new(
            Effect::Target,
            "zpool",
            &["import", "-N", "-R", &root, POOL],
        ))?;
        let loaded = self.exec.try_run(
            &Cmd::new(Effect::Live, "zfs", &["load-key", POOL]).stdin(self.job.passphrase.clone()),
        )?;
        if !loaded.ok() {
            return Err(Error::Check(
                "The passphrase did not open the pool. The pool on the disks does not match the \
                 passphrase you set; start over to create it again."
                    .into(),
            ));
        }
        let status = self.exec.run(&Cmd::new(
            Effect::Read,
            "zfs",
            &["get", "-H", "-o", "value", "keystatus", POOL],
        ))?;
        if status.stdout.trim() != "available" {
            return Err(Error::Check(
                "The pool's key is not loaded after the passphrase was given.".into(),
            ));
        }
        self.exec.run(&Cmd::new(Effect::Target, &mount, &[]))?;
        self.verify_pool()?;
        self.verify_mounts()
    }

    /// Before a step that writes into the new system: open and mount the
    /// pool again if it is not (after a retry, for example).
    fn ensure_mounted(&mut self) -> Result<()> {
        let root = self.root_s();
        let mounted = self
            .exec
            .try_run(&Cmd::new(
                Effect::Read,
                "findmnt",
                &["-n", "-o", "TARGET", &root],
            ))?
            .ok();
        if mounted {
            return self.verify_mounts();
        }
        self.log()
            .text("the new system is not mounted; opening the pool again");
        self.unlock()
    }

    fn copy_system(&mut self, progress: &mut dyn FnMut(f32)) -> Result<()> {
        let toplevel = self
            .found
            .toplevel
            .clone()
            .ok_or_else(|| missing("the built system"))?;
        self.ensure_mounted()?;
        let root = self.root_s();
        let total = self.found.paths.max(1) as f32;
        let mut copied = 0usize;
        let cmd = Cmd::new(
            Effect::Target,
            "nixos-install",
            &[
                "--root",
                &root,
                "--no-root-passwd",
                "--no-channel-copy",
                "--no-bootloader",
                "--system",
            ],
        )
        .arg(&toplevel);
        self.exec.run_with(&cmd, &mut |l| {
            if l.starts_with("copying path") {
                copied += 1;
                progress((copied as f32 / total).min(0.97));
            }
        })?;
        let out = self.exec.run(
            &Cmd::new(
                Effect::Read,
                "nix",
                &["path-info", "--offline", "--recursive", "--store", &root],
            )
            .arg(&toplevel),
        )?;
        let have = out
            .stdout
            .lines()
            .filter(|l| l.starts_with("/nix/store/"))
            .count();
        if have != self.found.paths {
            return Err(Error::Check(format!(
                "The copied system is incomplete: {have} of {} store paths.",
                self.found.paths
            )));
        }
        Ok(())
    }

    fn write_settings(&mut self) -> Result<()> {
        self.ensure_mounted()?;
        let (hw_name, hw, host_nix) = self
            .found
            .hardware
            .clone()
            .ok_or_else(|| missing("the hardware description"))?;
        let host_dir = self.root(&format!("{}/hosts/{}", hostgen::CONFIG_DIR, self.job.host));
        self.exec.mkdir(&host_dir, 0o755, Effect::Target)?;
        self.exec
            .mkdir(&self.root(hostgen::SECRETS), 0o700, Effect::Target)?;
        self.exec
            .mkdir(&self.root(hostgen::NM_DIR), 0o700, Effect::Target)?;
        self.exec
            .mkdir(&self.root("/persist/var/log"), 0o755, Effect::Target)?;
        let mut files: Vec<(String, Vec<u8>, u32)> = vec![
            (
                format!("{}/flake.nix", hostgen::CONFIG_DIR),
                hostgen::flake_nix().into_bytes(),
                0o644,
            ),
            (
                format!(
                    "{}/hosts/{}/default.nix",
                    hostgen::CONFIG_DIR,
                    self.job.host
                ),
                host_nix.into_bytes(),
                0o644,
            ),
            (
                format!("{}/hosts/{}/{hw_name}", hostgen::CONFIG_DIR, self.job.host),
                hw.into_bytes(),
                0o644,
            ),
        ];
        for f in &self.job.secret_files {
            let bytes = match &f.data {
                Data::Text(t) => t.clone().into_bytes(),
                Data::Secret(s) => s.expose().as_bytes().to_vec(),
                Data::PasswordHash(_) => {
                    let h = self
                        .found
                        .hashes
                        .get(&f.path)
                        .ok_or_else(|| missing("a password hash"))?;
                    format!("{h}\n").into_bytes()
                }
            };
            files.push((f.path.clone(), bytes, f.mode));
        }
        for (path, bytes, mode) in &files {
            let p = self.root(path);
            self.exec.write(&p, bytes, *mode, Effect::Target)?;
            self.verify_file(&p, bytes)?;
        }
        Ok(())
    }

    fn boot_loader(&mut self) -> Result<()> {
        self.ensure_mounted()?;
        let root = self.root_s();
        self.exec.run(&Cmd::new(
            Effect::Target,
            "nixos-enter",
            &[
                "--root",
                &root,
                "-c",
                "NIXOS_INSTALL_BOOTLOADER=1 /nix/var/nix/profiles/system/bin/switch-to-configuration boot",
            ],
        ))?;
        for esp in self.job.esp_mounts() {
            let entries = self
                .exec
                .list(&self.root(&format!("{esp}/loader/entries")))?;
            if !entries.iter().any(|e| e.ends_with(".conf")) {
                return Err(Error::Check(format!("{esp} has no boot entry.")));
            }
            let efi = self.exec.list(&self.root(&format!("{esp}/EFI/systemd")))?;
            if efi.is_empty() {
                return Err(Error::Check(format!("{esp} has no systemd-boot.")));
            }
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<()> {
        let root = self.root_s();
        let mounted = self.try_cmd(Effect::Read, "findmnt", &["-n", "-o", "TARGET", &root])?;
        if mounted {
            self.log()
                .text(format!("copying the log to {}", hostgen::LOG_PATH));
            let log = self.log().contents();
            self.exec
                .write(&self.root(hostgen::LOG_PATH), &log, 0o600, Effect::Target)?;
        }
        self.exec.remove(Path::new(KEY_FILE), Effect::Live)?;
        self.found.key_written = false;
        self.release()?;
        let open = self.try_cmd(Effect::Read, "zpool", &["list", "-H", "-o", "name", POOL])?;
        if open {
            return Err(Error::Check("The pool is still open.".into()));
        }
        self.exec.disarm()?;
        self.found.touched_target = false;
        Ok(())
    }

    /// Undoes what the installer itself opened on the live system (mounts,
    /// the pool, the key file), before starting over or after a cancel.
    pub fn clean_up(&mut self) {
        self.log().head("Cleaning up");
        if self.found.touched_target {
            let _ = self.release();
            let _ = self.exec.disarm();
            self.found.touched_target = false;
        }
        if self.found.key_written {
            let _ = self.exec.remove(Path::new(KEY_FILE), Effect::Live);
            self.found.key_written = false;
        }
    }

    /// Copies the log onto the stick after a failure, when there is a place for it.
    pub fn save_log_to_stick(&self) -> Option<PathBuf> {
        let dir = self.settings.stick_log_dir.as_ref()?;
        let path = dir.join("sketch-install-failed.log");
        let log = self.log().contents();
        match self.exec.write(&path, &log, 0o600, Effect::Live) {
            Ok(()) => Some(path),
            Err(_) => None,
        }
    }
}

/// Every `/dev/disk/by-id/...` path a script names.
pub fn by_id_paths(script: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = script;
    while let Some(at) = rest.find("/dev/disk/by-id/") {
        let tail = rest.get(at..).unwrap_or_default();
        let end = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || "/._:+@-".contains(c)))
            .unwrap_or(tail.len());
        let path = tail.get(..end).unwrap_or_default();
        // A partition of a chosen disk counts as that disk.
        let disk = match path.rfind("-part") {
            Some(i)
                if path
                    .get(i + 5..)
                    .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())) =>
            {
                path.get(..i).unwrap_or(path)
            }
            _ => path,
        };
        out.insert(disk.to_string());
        rest = tail.get(end..).unwrap_or_default();
    }
    out
}

/// Kernel device names (`/dev/sda`, `/dev/nvme0n1`, ...) a script uses directly.
pub fn raw_device_names(script: &str) -> BTreeSet<String> {
    const PREFIXES: &[&str] = &[
        "/dev/sd",
        "/dev/nvme",
        "/dev/vd",
        "/dev/mmcblk",
        "/dev/hd",
        "/dev/xvd",
    ];
    script
        .split(|c: char| c.is_whitespace() || "\"'=;()".contains(c))
        .filter(|w| PREFIXES.iter().any(|p| w.starts_with(p)))
        .map(str::to_string)
        .collect()
}

/// What happens next, after a step failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Retry,
    /// Clean up and go back to the review sheet.
    StartOver,
}

#[derive(Debug, Clone)]
pub enum Event {
    Started(Step),
    Progress(Step, f32),
    Done(Step),
    /// The proofs passed; the next step writes the disks.
    PastNoReturn,
    Failed {
        step: Step,
        error: Error,
        /// Where the log was copied on the stick, if it was.
        saved_log: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Installed,
    /// Cancelled before the point of no return: the disks are untouched.
    Cancelled,
    /// The operator chose to start over after a failure.
    StartOver,
}

/// Runs the steps in order. Before each proof the cancel flag is checked;
/// after the point of no return it is not (stopping half way would leave
/// the disks worse). After a failure, nothing else runs until `decide`
/// answers.
pub fn drive(
    inst: &mut Installer<'_>,
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(Event),
    decide: &mut dyn FnMut(Step, &Error) -> Decision,
) -> Outcome {
    let mut i = 0;
    while let Some(&step) = Step::ALL.get(i) {
        // The last chance to cancel is just before the first step that writes the disks.
        if step.index() <= POINT_OF_NO_RETURN && cancel.load(Ordering::SeqCst) {
            inst.log()
                .head("Cancelled before anything was written to the disks");
            inst.clean_up();
            return Outcome::Cancelled;
        }
        if step.index() == POINT_OF_NO_RETURN {
            inst.log()
                .head("Point of no return: the next steps write the chosen disks");
            emit(Event::PastNoReturn);
        }
        emit(Event::Started(step));
        let result = inst.run(step, &mut |f| {
            emit(Event::Progress(step, f.clamp(0.0, 1.0)))
        });
        match result {
            Ok(()) => {
                emit(Event::Done(step));
                i += 1;
            }
            Err(error) => {
                let saved_log = inst.save_log_to_stick();
                emit(Event::Failed {
                    step,
                    error: error.clone(),
                    saved_log,
                });
                match decide(step, &error) {
                    Decision::Retry => inst
                        .log()
                        .head(format!("Retrying step {}", step.index() + 1)),
                    Decision::StartOver => {
                        inst.clean_up();
                        return Outcome::StartOver;
                    }
                }
            }
        }
    }
    Outcome::Installed
}
