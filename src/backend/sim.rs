//! A simulated machine behind the backend trait. The dry run uses it to walk
//! the whole install without touching anything (it only logs, and answers
//! like a machine would, slowly enough to watch); the fake uses it to inject
//! a failure at any operation and to record what ran.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use super::{Backend, Built, Cmd, Effect, Mode, Output, WifiTest};
use crate::error::{Error, Result};
use crate::hostnix::HostModel;
use crate::model::backup::{SignIn, Target};
use crate::model::network::WgConfig;
use crate::secret::Secret;

/// How many store paths the simulated system has.
const PATHS: usize = 2417;

const PACKAGES: &[&str] = &[
    "glibc-2.44",
    "systemd-260.1",
    "linux-7.3.4",
    "zfs-kernel-2.4.4",
    "niri-unstable",
    "mesa-26.3.1",
    "pipewire-1.6.2",
    "firefox-unwrapped",
    "noto-fonts-cjk-sans",
    "sketch-control-panel-0.1.0",
    "fcitx5-rime-5.1.13",
    "linux-firmware",
];

/// A small hardware report, as nixos-facter writes one.
const SAMPLE_REPORT: &str = r#"{"version":1,"system":"x86_64-linux","hardware":{"graphics_card":[{"vendor":{"name":"ATI Technologies Inc","value":4098},"device":{"name":"Radeon graphics","value":5000},"base_class":{"name":"Display controller","value":3},"sub_class":{"name":"VGA compatible controller","value":0},"sysfs_bus_id":"0000:7c:00.0","driver":"amdgpu"}]},"smbios":{"system":{"manufacturer":"Example","product":"Workstation"}}}"#;

/// What an injected fault does to the operation it hits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// The program exits with code 1, or the file operation fails.
    Fail,
    /// The program cannot be started.
    Missing,
    /// The program exits with 0 but prints nothing; a read returns nothing.
    Garbage,
}

/// One operation the backend was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Op {
    pub what: String,
    pub effect: Effect,
    /// The fault that hit it, if any.
    pub fault: Option<Fault>,
}

#[derive(Default)]
struct State {
    ops: Vec<Op>,
    cmds: Vec<Cmd>,
    files: BTreeMap<PathBuf, Vec<u8>>,
    formatted: bool,
    imported: bool,
    key_loaded: bool,
    mounted: BTreeSet<String>,
    copied: bool,
}

pub struct Sim {
    mode: Mode,
    /// Slows the dry run down so that the film and the log can be watched.
    pace: bool,
    /// Operation number and fault to inject.
    fault: Option<(usize, Fault)>,
    state: Mutex<State>,
}

impl Sim {
    pub fn dry_run(pace: bool) -> Self {
        Self {
            mode: Mode::DryRun,
            pace,
            fault: None,
            state: Mutex::default(),
        }
    }

    pub fn fake() -> Self {
        Self {
            mode: Mode::Fake,
            pace: false,
            fault: None,
            state: Mutex::default(),
        }
    }

    /// Injects `fault` into operation number `at` (counting from 0).
    pub fn with_fault(mut self, at: usize, fault: Fault) -> Self {
        self.fault = Some((at, fault));
        self
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn ops(&self) -> Vec<Op> {
        self.lock().ops.clone()
    }

    /// Every command run, in order.
    pub fn cmds(&self) -> Vec<Cmd> {
        self.lock().cmds.clone()
    }

    pub fn op_count(&self) -> usize {
        self.lock().ops.len()
    }

    pub fn file(&self, path: &str) -> Option<Vec<u8>> {
        self.lock().files.get(Path::new(path)).cloned()
    }

    pub fn pool_imported(&self) -> bool {
        self.lock().imported
    }

    /// Records an operation and returns the fault to apply to it.
    fn record(&self, what: String, effect: Effect) -> Option<Fault> {
        let mut s = self.lock();
        let n = s.ops.len();
        let fault = self.fault.and_then(|(at, f)| (at == n).then_some(f));
        s.ops.push(Op {
            what,
            effect,
            fault,
        });
        fault
    }

    fn sleep(&self, ms: u64) {
        if self.pace {
            std::thread::sleep(Duration::from_millis(ms));
        }
    }

    /// The disks the host file written into the temporary flake names, in order.
    fn disks_in_flake(&self, flake: &str) -> Vec<String> {
        let s = self.lock();
        let Some((_, text)) = s
            .files
            .iter()
            .find(|(p, _)| p.starts_with(flake) && p.ends_with("default.nix"))
        else {
            return Vec::new();
        };
        let text = String::from_utf8_lossy(text);
        text.split('"')
            .filter(|t| t.starts_with("/dev/disk/by-id/"))
            .map(str::to_string)
            .collect()
    }

    fn passphrase(&self) -> Option<Vec<u8>> {
        self.lock().files.get(Path::new("/tmp/zfs.key")).cloned()
    }

    fn esp_mounts(n: usize) -> Vec<String> {
        (0..n.max(1))
            .map(|i| match i {
                0 => "/mnt/boot".to_string(),
                1 => "/mnt/boot-fallback".to_string(),
                i => format!("/mnt/boot-fallback{i}"),
            })
            .collect()
    }

    fn mount_all(&self, disks: usize) {
        let mut s = self.lock();
        for m in ["/mnt", "/mnt/nix", "/mnt/home", "/mnt/persist"] {
            s.mounted.insert(m.to_string());
        }
        for m in Self::esp_mounts(disks) {
            s.mounted.insert(m);
        }
    }

    /// Answers a command the way the machine would.
    fn answer(&self, cmd: &Cmd, line: &mut dyn FnMut(&str)) -> Output {
        let a: Vec<&str> = cmd.args.iter().map(String::as_str).collect();
        let ok = |stdout: String| Output {
            code: 0,
            stdout,
            stderr: String::new(),
        };
        let fail = |code: i32, stderr: &str| Output {
            code,
            stdout: String::new(),
            stderr: stderr.to_string(),
        };
        let prog = cmd.program.as_str();
        match (prog, a.first().copied()) {
            ("umount", _) => {
                let mut s = self.lock();
                if s.mounted.is_empty() {
                    fail(32, "umount: /mnt: not mounted.")
                } else {
                    s.mounted.clear();
                    ok(String::new())
                }
            }
            ("zpool", Some("list")) => {
                let s = self.lock();
                let named = a.last().is_some_and(|x| *x == "rpool");
                match (s.imported, named) {
                    (true, _) => ok("rpool\n".into()),
                    (false, true) => fail(1, "cannot open 'rpool': no such pool"),
                    (false, false) => ok(String::new()),
                }
            }
            ("zpool", Some("export")) => {
                let mut s = self.lock();
                if s.imported {
                    s.imported = false;
                    s.key_loaded = false;
                    s.mounted.clear();
                    ok(String::new())
                } else {
                    fail(1, "cannot open 'rpool': no such pool")
                }
            }
            ("zpool", Some("import")) => {
                let mut s = self.lock();
                if s.formatted && !s.imported {
                    s.imported = true;
                    ok(String::new())
                } else {
                    fail(1, "cannot import 'rpool': no such pool available")
                }
            }
            ("zfs", Some("load-key")) => {
                let key = self.passphrase();
                let mut s = self.lock();
                let given = cmd.stdin.as_ref().map(|k| k.expose().as_bytes().to_vec());
                if s.imported && given.is_some() && given == key {
                    s.key_loaded = true;
                    ok("1 / 1 key(s) successfully loaded\n".into())
                } else {
                    fail(255, "Key load error: Incorrect key provided for 'rpool'.")
                }
            }
            ("zfs", Some("get")) => {
                let s = self.lock();
                if !s.imported {
                    return fail(1, "cannot open 'rpool': dataset does not exist");
                }
                if a.contains(&"keystatus") {
                    ok(if s.key_loaded { "available\n" } else { "unavailable\n" }.into())
                } else {
                    ok("prompt\n".into())
                }
            }
            ("zfs", Some("list")) => {
                let s = self.lock();
                if !s.imported {
                    return fail(1, "cannot open 'rpool': dataset does not exist");
                }
                ok([
                    "rpool",
                    "rpool/local",
                    "rpool/local/nix",
                    "rpool/local/root",
                    "rpool/local/root@blank",
                    "rpool/safe",
                    "rpool/safe/home",
                    "rpool/safe/persist",
                ]
                .map(|d| format!("{d}\n"))
                .concat())
            }
            ("lsblk", _) => {
                let disk = a.last().copied().unwrap_or_default();
                let s = self.lock();
                if s.formatted {
                    ok(format!("{disk}\n{disk}-part1\n{disk}-part2\n"))
                } else {
                    ok(format!("{disk}\n"))
                }
            }
            ("findmnt", _) => {
                let target = a.last().copied().unwrap_or_default();
                if self.lock().mounted.contains(target) {
                    ok(format!("{target}\n"))
                } else {
                    fail(1, "")
                }
            }
            ("nix", Some("build")) => {
                self.sleep(1500);
                let attr = a.last().copied().unwrap_or_default();
                let host = attr.split('"').nth(1).unwrap_or("machine").to_string();
                let flake = attr.trim_start_matches("path:").split('#').next().unwrap_or_default();
                let disks = self.disks_in_flake(flake);
                let path = if attr.ends_with(".toplevel") {
                    format!("/nix/store/0v6sj9cp2wkb4x1q-nixos-system-{host}-26.11")
                } else if attr.ends_with(".formatScript") {
                    let p = "/nix/store/1h3kd9wq8vz7y5m2-disko-format".to_string();
                    let mut script = String::from("#!/bin/sh\nset -efux\n");
                    for (i, d) in disks.iter().enumerate() {
                        script.push_str(&format!(
                            "device={d}\nsgdisk --new=1:0:+1G --change-name=1:disk-disk{i}-ESP-disk{i} \"$device\"\n"
                        ));
                    }
                    script.push_str("zpool create -f rpool ...\n");
                    self.lock().files.insert(PathBuf::from(&p), script.into_bytes());
                    p
                } else {
                    "/nix/store/2k4ld8xp7qz6n3c1-disko-mount".to_string()
                };
                line(&path);
                ok(format!("{path}\n"))
            }
            ("nix", Some("eval")) => {
                let attr = a.last().copied().unwrap_or_default();
                let flake = attr.trim_start_matches("path:").split('#').next().unwrap_or_default();
                let disks = self.disks_in_flake(flake);
                let entries: Vec<String> = disks
                    .iter()
                    .enumerate()
                    .map(|(i, d)| format!("\"disk{i}\":{{\"device\":\"{d}\",\"type\":\"disk\"}}"))
                    .collect();
                ok(format!("{{{}}}\n", entries.join(",")))
            }
            ("nix", Some("path-info")) => {
                let into_target = a.contains(&"--store");
                if into_target && !self.lock().copied {
                    return fail(1, "error: path is not valid");
                }
                ok((0..PATHS).map(|i| format!("/nix/store/{i:032}-path\n")).collect())
            }
            ("nixos-facter", _) => ok(SAMPLE_REPORT.into()),
            ("nixos-generate-config", _) => ok(
                "# Do not modify this file! It was generated by nixos-generate-config.\n{ config, lib, ... }:\n{\n  boot.initrd.availableKernelModules = [ \"nvme\" \"xhci_pci\" \"usbhid\" ];\n  hardware.cpu.amd.updateMicrocode = lib.mkDefault config.hardware.enableRedistributableFirmware;\n}\n"
                    .into(),
            ),
            ("mkpasswd", _) => ok("$y$j9T$dryrun.salt$dry.run.hash.not.a.real.password.hash\n".into()),
            ("nixos-install", _) => {
                if !self.lock().mounted.contains("/mnt") {
                    return fail(1, "/mnt is not a mount point");
                }
                for i in 1..=PATHS {
                    if i % 100 == 0 || i == PATHS {
                        let pkg = PACKAGES.get(i / 100 % PACKAGES.len()).copied().unwrap_or("path");
                        line(&format!("copying path '/nix/store/{i:08x}…-{pkg}' to 'local?root=/mnt'..."));
                        self.sleep(380);
                    } else {
                        line(&format!("copying path '/nix/store/{i:08x}…' to 'local?root=/mnt'..."));
                    }
                }
                self.lock().copied = true;
                ok(String::new())
            }
            ("nixos-enter", _) => {
                self.sleep(1200);
                let mut s = self.lock();
                let esps: Vec<String> = s.mounted.iter().filter(|m| m.starts_with("/mnt/boot")).cloned().collect();
                if esps.is_empty() {
                    return fail(1, "/boot is not mounted");
                }
                for e in esps {
                    s.files.insert(PathBuf::from(format!("{e}/loader/entries/nixos-generation-1.conf")), b"title Sketch\n".to_vec());
                    s.files.insert(PathBuf::from(format!("{e}/EFI/systemd/systemd-boot.efi")), b"MZ".to_vec());
                }
                ok("Created \"/boot/loader/entries/nixos-generation-1.conf\".\n".into())
            }
            _ if prog.ends_with("-disko-format") => {
                self.sleep(1500);
                let n = self.read_script_disks(prog);
                {
                    let mut s = self.lock();
                    s.formatted = true;
                    s.imported = true;
                    s.key_loaded = true;
                }
                self.mount_all(n);
                ok(String::new())
            }
            _ if prog.ends_with("-disko-mount") => {
                let disks = self.read_script_disks("/nix/store/1h3kd9wq8vz7y5m2-disko-format");
                let ready = {
                    let mut s = self.lock();
                    if s.formatted && !s.imported {
                        s.imported = true;
                    }
                    s.imported && s.key_loaded
                };
                if !ready {
                    return fail(1, "cannot mount: encryption key not loaded");
                }
                self.mount_all(disks);
                ok(String::new())
            }
            _ => {
                self.sleep(150);
                ok(String::new())
            }
        }
    }

    fn read_script_disks(&self, script: &str) -> usize {
        self.lock()
            .files
            .get(Path::new(script))
            .map(|t| String::from_utf8_lossy(t).matches("device=").count())
            .unwrap_or(1)
    }

    fn io_fault(path: &Path) -> Error {
        Error::Io {
            path: path.display().to_string(),
            message: "injected failure".into(),
        }
    }
}

impl Backend for Sim {
    fn mode(&self) -> Mode {
        self.mode
    }

    fn run(&self, cmd: &Cmd, line: &mut dyn FnMut(&str)) -> Result<Output> {
        self.lock().cmds.push(cmd.clone());
        match self.record(cmd.to_string(), cmd.effect) {
            Some(Fault::Missing) => Err(Error::Spawn {
                program: cmd.program.clone(),
                message: "No such file or directory (injected)".into(),
            }),
            Some(Fault::Fail) => {
                line("injected failure");
                Ok(Output {
                    code: 1,
                    stdout: String::new(),
                    stderr: "injected failure".into(),
                })
            }
            Some(Fault::Garbage) => Ok(Output::default()),
            None => {
                let out = self.answer(cmd, line);
                // Long-running programs already streamed their lines.
                if !matches!(cmd.program.as_str(), "nixos-install" | "nix") {
                    for l in out.stdout.lines().chain(out.stderr.lines()).take(40) {
                        line(l);
                    }
                }
                Ok(out)
            }
        }
    }

    fn write_file(&self, path: &Path, data: &[u8], _mode: u32, effect: Effect) -> Result<()> {
        match self.record(format!("write {}", path.display()), effect) {
            Some(Fault::Fail | Fault::Missing) => Err(Self::io_fault(path)),
            Some(Fault::Garbage) => {
                self.lock().files.insert(path.to_path_buf(), Vec::new());
                Ok(())
            }
            None => {
                self.lock().files.insert(path.to_path_buf(), data.to_vec());
                Ok(())
            }
        }
    }

    fn read_file(&self, path: &Path) -> Result<Vec<u8>> {
        match self.record(format!("read {}", path.display()), Effect::Read) {
            Some(Fault::Fail | Fault::Missing) => Err(Self::io_fault(path)),
            Some(Fault::Garbage) => Ok(Vec::new()),
            None => self
                .lock()
                .files
                .get(path)
                .cloned()
                .ok_or_else(|| Error::Io {
                    path: path.display().to_string(),
                    message: "No such file or directory".into(),
                }),
        }
    }

    fn read_dir(&self, path: &Path) -> Result<Vec<String>> {
        match self.record(format!("list {}", path.display()), Effect::Read) {
            Some(Fault::Fail | Fault::Missing) => Err(Self::io_fault(path)),
            Some(Fault::Garbage) => Ok(Vec::new()),
            None => {
                let s = self.lock();
                let names: BTreeSet<String> = s
                    .files
                    .keys()
                    .filter_map(|p| p.strip_prefix(path).ok())
                    .filter_map(|rest| rest.components().next())
                    .map(|c| c.as_os_str().to_string_lossy().to_string())
                    .collect();
                if names.is_empty() {
                    return Err(Error::Io {
                        path: path.display().to_string(),
                        message: "No such file or directory".into(),
                    });
                }
                Ok(names.into_iter().collect())
            }
        }
    }

    fn create_dir_all(&self, path: &Path, _mode: u32, effect: Effect) -> Result<()> {
        match self.record(format!("mkdir {}", path.display()), effect) {
            Some(Fault::Fail | Fault::Missing) => Err(Self::io_fault(path)),
            _ => Ok(()),
        }
    }

    fn remove_file(&self, path: &Path, effect: Effect) -> Result<()> {
        match self.record(format!("rm {}", path.display()), effect) {
            Some(Fault::Fail | Fault::Missing) => Err(Self::io_fault(path)),
            _ => {
                self.lock().files.remove(path);
                Ok(())
            }
        }
    }

    fn build(&self, model: &HostModel, line: &mut dyn FnMut(&str)) -> Result<Built> {
        let empty = || Built {
            toplevel: String::new(),
            format: String::new(),
            mount: String::new(),
            plan: String::new(),
            host: model.host.clone(),
            host_nix: String::new(),
            hardware_name: String::new(),
            hardware: String::new(),
        };
        match self.record(format!("build {}", model.host), Effect::Live) {
            Some(Fault::Fail | Fault::Missing) => {
                return Err(Error::Command {
                    program: "nix".into(),
                    code: 1,
                    output: "injected failure".into(),
                });
            }
            Some(Fault::Garbage) => return Ok(empty()),
            None => {}
        }
        model.validate()?;
        // The builder's own hardware report, or a generic hardware.nix.
        let facter = self.record("nixos-facter".into(), Effect::Read).is_none();
        let (hardware_name, hardware) = if facter {
            ("facter.json".to_string(), SAMPLE_REPORT.to_string())
        } else {
            line("nixos-facter gave no report; using a generic hardware.nix");
            (
                "hardware.nix".to_string(),
                "{ ... }: { boot.initrd.availableKernelModules = [ \"nvme\" ]; }\n".to_string(),
            )
        };
        self.sleep(4500);
        let disks = &model.storage.disks;
        let toplevel = format!(
            "/nix/store/0v6sj9cp2wkb4x1q-nixos-system-{}-26.11",
            model.host
        );
        let format = "/nix/store/1h3kd9wq8vz7y5m2-disko-format".to_string();
        let mount = "/nix/store/2k4ld8xp7qz6n3c1-disko-mount".to_string();
        let mut script = String::from("#!/bin/sh\nset -efux\n");
        for (i, d) in disks.iter().enumerate() {
            script.push_str(&format!(
                "device={d}\nsgdisk --new=1:0:+1G --change-name=1:disk-disk{i}-ESP-disk{i} \"$device\"\n"
            ));
        }
        script.push_str("zpool create -f rpool ...\n");
        self.lock()
            .files
            .insert(PathBuf::from(&format), script.into_bytes());
        let plan: Vec<String> = disks
            .iter()
            .enumerate()
            .map(|(i, d)| format!("\"disk{i}\":{{\"device\":\"{d}\",\"type\":\"disk\"}}"))
            .collect();
        for p in [&toplevel, &format, &mount] {
            line(p);
        }
        Ok(Built {
            toplevel,
            format,
            mount,
            plan: format!("{{{}}}", plan.join(",")),
            host: model.host.clone(),
            host_nix: crate::hostnix::render(model, facter),
            hardware_name,
            hardware,
        })
    }

    fn write_config(&self, built: &Built) -> Result<()> {
        match self.record(
            format!("write the config of {}", built.host),
            Effect::Target,
        ) {
            Some(Fault::Fail | Fault::Missing) => {
                Err(Self::io_fault(Path::new("/mnt/persist/etc/nixos")))
            }
            fault => {
                let dir = format!("/mnt{}/hosts/{}", crate::hostgen::CONFIG_DIR, built.host);
                let mut s = self.lock();
                let garbage = fault == Some(Fault::Garbage);
                let body = |t: &str| {
                    if garbage {
                        Vec::new()
                    } else {
                        t.as_bytes().to_vec()
                    }
                };
                s.files.insert(
                    PathBuf::from(format!("/mnt{}/flake.nix", crate::hostgen::CONFIG_DIR)),
                    body(&crate::hostgen::flake_nix()),
                );
                s.files.insert(
                    PathBuf::from(format!("{dir}/default.nix")),
                    body(&built.host_nix),
                );
                s.files.insert(
                    PathBuf::from(format!("{dir}/{}", built.hardware_name)),
                    body(&built.hardware),
                );
                let other = if built.hardware_name == "facter.json" {
                    "hardware.nix"
                } else {
                    "facter.json"
                };
                s.files.remove(Path::new(&format!("{dir}/{other}")));
                Ok(())
            }
        }
    }

    fn arm(&self, disks: &[(String, u64)]) -> Result<()> {
        let names: Vec<&str> = disks.iter().map(|(d, _)| d.as_str()).collect();
        match self.record(format!("arm {}", names.join(" ")), Effect::Target) {
            Some(Fault::Fail | Fault::Missing) => Err(Error::DiskInUse("injected failure".into())),
            _ => Ok(()),
        }
    }

    fn disarm(&self) -> Result<()> {
        match self.record("disarm".into(), Effect::Live) {
            Some(Fault::Fail | Fault::Missing) => Err(Error::Check("injected failure".into())),
            _ => Ok(()),
        }
    }

    fn spawn(&self, cmd: &Cmd) -> Result<()> {
        match self.record(format!("spawn {cmd}"), cmd.effect) {
            Some(Fault::Fail | Fault::Missing) => Err(Error::Spawn {
                program: cmd.program.clone(),
                message: "injected failure".into(),
            }),
            _ => Ok(()),
        }
    }

    fn test_wifi(&self, test: &WifiTest) -> Result<String> {
        self.record(format!("test wifi on {}", test.device), Effect::Live);
        self.sleep(900);
        Ok("Connected · 192.168.1.52 · internet reachable. (dry run: simulated)".into())
    }

    fn test_wireguard(&self, cfg: &WgConfig, _profile: &Secret) -> Result<String> {
        self.record("test wireguard".into(), Effect::Live);
        self.sleep(1000);
        let ep = cfg
            .peers
            .first()
            .map(|p| p.endpoint.as_str())
            .unwrap_or_default();
        let reach = if cfg.full_tunnel() {
            "internet reachable through the tunnel"
        } else {
            "the networks it carries are reachable"
        };
        Ok(format!(
            "Tunnel up through {ep} · {reach}. (dry run: simulated)"
        ))
    }

    fn sign_in(&self, target: Target, proton: Option<(&str, &Secret, &str)>) -> Result<SignIn> {
        self.record(format!("sign in to {}", target.name()), Effect::Live);
        self.sleep(900);
        let (kind, remote) = target
            .rclone()
            .ok_or_else(|| Error::Invalid("This backup target has no sign-in.".into()))?;
        let account =
            proton.map_or_else(|| "you@example.com".to_string(), |(u, _, _)| u.to_string());
        Ok(SignIn {
            account,
            token: Secret::new(format!(
                "[{remote}]\ntype = {kind}\n# dry run: no real token\n"
            )),
        })
    }
}
