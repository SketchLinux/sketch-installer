//! The real backend: runs programs, writes files, and talks to
//! NetworkManager over D-Bus. Only used when the installer is started with
//! the explicit flag that allows it to change disks.

use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;

use super::{Backend, Built, Cmd, Effect, Mode, Output, WifiTest};
use crate::error::{Error, Result};
use crate::hostgen;
use crate::hostnix::{self, HostModel};
use crate::model::backup::{SignIn, Target};
use crate::model::network::WgConfig;
use crate::nm;
use crate::secret::Secret;

/// Output kept per command; longer output keeps its end.
const MAX_OUTPUT: usize = 4 << 20;

pub struct Real {
    /// The program that shows a provider's sign-in page, limited to the
    /// hosts it is given with `--allow`.
    pub signin_browser: String,
    /// Where temporary files of the network tests and sign-ins go.
    pub scratch: PathBuf,
    /// The PATH programs are found in. The helper sets its own, fixed when
    /// it was built, and clears the rest of the environment; `None` keeps
    /// the environment of the installer.
    pub path: Option<String>,
}

fn spawn_error(cmd: &Cmd, e: &std::io::Error) -> Error {
    Error::Spawn {
        program: cmd.program.clone(),
        message: e.to_string(),
    }
}

fn push_capped(buf: &mut String, line: &str) {
    buf.push_str(line);
    buf.push('\n');
    if buf.len() > MAX_OUTPUT {
        let mut cut = buf.len() - MAX_OUTPUT;
        while !buf.is_char_boundary(cut) {
            cut += 1;
        }
        buf.replace_range(..cut, "");
    }
}

impl Real {
    fn command(&self, cmd: &Cmd) -> Command {
        let mut c = Command::new(&cmd.program);
        if let Some(path) = &self.path {
            c.env_clear().env("PATH", path).env("HOME", "/root");
        }
        c.args(&cmd.args)
            .env("LC_ALL", "C")
            .stdin(if cmd.stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        c
    }
}

impl Backend for Real {
    fn mode(&self) -> Mode {
        Mode::Real
    }

    fn run(&self, cmd: &Cmd, line: &mut dyn FnMut(&str)) -> Result<Output> {
        let mut child = self
            .command(cmd)
            .spawn()
            .map_err(|e| spawn_error(cmd, &e))?;
        if let (Some(secret), Some(mut stdin)) = (cmd.stdin.clone(), child.stdin.take()) {
            // A separate thread, so a program that writes before it reads cannot block us.
            thread::spawn(move || {
                let _ = stdin.write_all(secret.expose().as_bytes());
            });
        }
        let (tx, rx) = mpsc::channel::<(bool, String)>();
        let mut readers = Vec::new();
        for (is_err, pipe) in [
            (
                false,
                child
                    .stdout
                    .take()
                    .map(|p| Box::new(p) as Box<dyn Read + Send>),
            ),
            (
                true,
                child
                    .stderr
                    .take()
                    .map(|p| Box::new(p) as Box<dyn Read + Send>),
            ),
        ] {
            let Some(pipe) = pipe else { continue };
            let tx = tx.clone();
            readers.push(thread::spawn(move || {
                let mut r = BufReader::new(pipe);
                let mut buf = Vec::new();
                loop {
                    buf.clear();
                    match r.read_until(b'\n', &mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let s = String::from_utf8_lossy(&buf)
                                .trim_end_matches(['\n', '\r'])
                                .to_string();
                            if tx.send((is_err, s)).is_err() {
                                break;
                            }
                        }
                    }
                }
            }));
        }
        drop(tx);
        let mut out = Output::default();
        for (is_err, l) in rx {
            line(&l);
            push_capped(
                if is_err {
                    &mut out.stderr
                } else {
                    &mut out.stdout
                },
                &l,
            );
        }
        for r in readers {
            let _ = r.join();
        }
        let status = child.wait().map_err(|e| spawn_error(cmd, &e))?;
        match status.code() {
            Some(c) => out.code = c,
            None => {
                return Err(Error::Killed {
                    program: cmd.program.clone(),
                    output: out.stderr,
                });
            }
        }
        Ok(out)
    }

    fn write_file(&self, path: &Path, data: &[u8], mode: u32, _effect: Effect) -> Result<()> {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let tmp = path.with_file_name(format!(".{name}.sketch-tmp"));
        let write = || -> std::io::Result<()> {
            // Never write through something left at the temporary name (a
            // link placed by someone else): remove it, then create the file
            // anew, which fails if anything appears there in between.
            match fs::remove_file(&tmp) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            let mut f = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(mode)
                .open(&tmp)?;
            f.set_permissions(fs::Permissions::from_mode(mode))?;
            f.write_all(data)?;
            f.sync_all()?;
            fs::rename(&tmp, path)?;
            if let Some(dir) = path.parent() {
                fs::File::open(dir)?.sync_all()?;
            }
            Ok(())
        };
        write().map_err(|e| {
            let _ = fs::remove_file(&tmp);
            Error::io(path, &e)
        })
    }

    fn read_file(&self, path: &Path) -> Result<Vec<u8>> {
        fs::read(path).map_err(|e| Error::io(path, &e))
    }

    fn read_dir(&self, path: &Path) -> Result<Vec<String>> {
        let rd = fs::read_dir(path).map_err(|e| Error::io(path, &e))?;
        let mut v: Vec<String> = rd
            .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().to_string()))
            .collect();
        v.sort();
        Ok(v)
    }

    fn create_dir_all(&self, path: &Path, mode: u32, _effect: Effect) -> Result<()> {
        fs::create_dir_all(path)
            .and_then(|()| fs::set_permissions(path, fs::Permissions::from_mode(mode)))
            .map_err(|e| Error::io(path, &e))
    }

    fn remove_file(&self, path: &Path, _effect: Effect) -> Result<()> {
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(Error::io(path, &e)),
        }
    }

    fn build(&self, model: &HostModel, line: &mut dyn FnMut(&str)) -> Result<Built> {
        model.validate()?;
        // The hardware: this builder's own report, or a generic hardware.nix.
        let facter = self.run(&Cmd::new(Effect::Read, "nixos-facter", &[]), &mut |_| {})?;
        let report = facter.ok() && crate::model::hardware::parse_facter(&facter.stdout).is_ok();
        let (hardware_name, hardware) = if report {
            ("facter.json".to_string(), facter.stdout)
        } else {
            line(&format!(
                "nixos-facter gave no report (exit {}); using a generic hardware.nix",
                facter.code
            ));
            let cmd = Cmd::new(
                Effect::Read,
                "nixos-generate-config",
                &["--no-filesystems", "--show-hardware-config"],
            );
            let out = self.run(&cmd, line)?;
            if !out.ok() || !out.stdout.contains('{') {
                return Err(Error::Check(
                    "nixos-generate-config printed no hardware configuration.".into(),
                ));
            }
            ("hardware.nix".to_string(), out.stdout)
        };
        let host_nix = hostnix::render(model, report);
        let dir = Path::new(crate::helper::FLAKE_DIR);
        if dir.exists() {
            fs::remove_dir_all(dir).map_err(|e| Error::io(dir, &e))?;
        }
        let host_dir = dir.join("hosts").join(&model.host);
        self.create_dir_all(&host_dir, 0o700, Effect::Live)?;
        self.create_dir_all(dir, 0o700, Effect::Live)?;
        self.write_file(
            &dir.join("flake.nix"),
            hostgen::flake_nix().as_bytes(),
            0o600,
            Effect::Live,
        )?;
        self.write_file(
            &host_dir.join("default.nix"),
            host_nix.as_bytes(),
            0o600,
            Effect::Live,
        )?;
        self.write_file(
            &host_dir.join(&hardware_name),
            hardware.as_bytes(),
            0o600,
            Effect::Live,
        )?;
        let attr = |tail: &str| {
            format!(
                "path:{}#nixosConfigurations.{}.config.{tail}",
                dir.display(),
                hostnix::nix_str(&model.host)
            )
        };
        let nix = |verb: &str, tail: &str, line: &mut dyn FnMut(&str)| -> Result<String> {
            let mut cmd = Cmd::new(
                Effect::Live,
                "nix",
                &[verb, "--no-write-lock-file", "--override-input", "sketch"],
            )
            .arg(crate::helper::SKETCH_FLAKE);
            cmd = if verb == "build" {
                cmd.arg("--no-link").arg("--print-out-paths")
            } else {
                // disko's tree holds functions, which have no JSON; the
                // check of the plan reads only the device of each disk.
                cmd.arg("--json")
                    .arg("--apply")
                    .arg("builtins.mapAttrs (_: d: { inherit (d) device; })")
            };
            // The stick carries the system for every kernel, but a machine
            // still needs a few parts of its own (its initrd and kernel
            // module set) whose build inputs are not on the stick. With a
            // network nix downloads them; without one it gives up on the
            // cache within seconds and builds from what the stick has.
            cmd = cmd.arg("--option").arg("connect-timeout").arg("5");
            let out = self.run(&cmd.arg(attr(tail)), line)?;
            if !out.ok() {
                return Err(Error::Command {
                    program: "nix".into(),
                    code: out.code,
                    output: out.stderr,
                });
            }
            Ok(out
                .stdout
                .lines()
                .rev()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or_default()
                .to_string())
        };
        let store = |tail: &str, line: &mut dyn FnMut(&str)| -> Result<String> {
            let p = nix("build", tail, line)?;
            if p.starts_with("/nix/store/") {
                Ok(p)
            } else {
                Err(Error::Check(format!(
                    "nix build gave no store path for {tail}."
                )))
            }
        };
        let toplevel = store("system.build.toplevel", line)?;
        let format = store("system.build.formatScript", line)?;
        let mount = store("system.build.mountScript", line)?;
        let plan = nix("eval", "disko.devices.disk", line)?;
        Ok(Built {
            toplevel,
            format,
            mount,
            plan,
            host: model.host.clone(),
            host_nix,
            hardware_name,
            hardware,
        })
    }

    fn write_config(&self, built: &Built) -> Result<()> {
        let root = Path::new(crate::helper::ROOT);
        let config = root.join(hostgen::CONFIG_DIR.trim_start_matches('/'));
        let host_dir = config.join("hosts").join(&built.host);
        crate::helper::contained(root, &host_dir)?;
        self.create_dir_all(&host_dir, 0o755, Effect::Target)?;
        crate::helper::contained(root, &host_dir)?;
        let files = [
            (config.join("flake.nix"), hostgen::flake_nix()),
            (host_dir.join("default.nix"), built.host_nix.clone()),
            (host_dir.join(&built.hardware_name), built.hardware.clone()),
        ];
        for (p, body) in &files {
            crate::helper::contained(root, p)?;
            self.write_file(p, body.as_bytes(), 0o644, Effect::Target)?;
        }
        // A file of an earlier attempt must not shadow the hardware description.
        let other = if built.hardware_name == "facter.json" {
            "hardware.nix"
        } else {
            "facter.json"
        };
        self.remove_file(&host_dir.join(other), Effect::Target)
    }

    fn spawn(&self, cmd: &Cmd) -> Result<()> {
        Command::new(&cmd.program)
            .args(&cmd.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| spawn_error(cmd, &e))
    }

    fn test_wifi(&self, test: &WifiTest) -> Result<String> {
        nm::try_profile(
            &self.scratch_profile("wifi-test"),
            &test.profile,
            Some(&test.device),
        )
    }

    fn test_wireguard(&self, _cfg: &WgConfig, profile: &Secret) -> Result<String> {
        nm::try_profile(&self.scratch_profile("wireguard-test"), profile, None)
    }

    fn sign_in(&self, target: Target, proton: Option<(&str, &Secret, &str)>) -> Result<SignIn> {
        let Some((kind, remote)) = target.rclone() else {
            return Err(Error::Invalid("This backup target has no sign-in.".into()));
        };
        fs::create_dir_all(&self.scratch).map_err(|e| Error::io(&self.scratch, &e))?;
        let conf = self.scratch.join("rclone-signin.conf");
        let result = match (target, proton) {
            (Target::Proton, Some((user, pass, code))) => {
                self.proton_sign_in(&conf, remote, user, pass, code)
            }
            _ => self.web_sign_in(kind, remote, target),
        };
        let _ = fs::remove_file(&conf);
        result
    }
}

impl Real {
    /// Volatile profiles in /run are loaded by NetworkManager but never saved.
    fn scratch_profile(&self, name: &str) -> PathBuf {
        PathBuf::from(format!(
            "/run/NetworkManager/system-connections/sketch-installer-{name}.nmconnection"
        ))
    }

    fn rclone(&self, args: &[&str], stdin: Option<&Secret>) -> Result<Output> {
        let mut cmd = Cmd::new(Effect::Live, "rclone", args);
        cmd.stdin = stdin.cloned();
        let out = self.run(&cmd, &mut |_| {})?;
        if out.ok() {
            Ok(out)
        } else {
            Err(Error::Command {
                program: "rclone".into(),
                code: out.code,
                output: out.stderr,
            })
        }
    }

    fn proton_sign_in(
        &self,
        conf: &Path,
        remote: &str,
        user: &str,
        pass: &Secret,
        code: &str,
    ) -> Result<SignIn> {
        let obscured = self
            .rclone(&["obscure", "-"], Some(pass))?
            .stdout
            .trim()
            .to_string();
        let mut body =
            format!("[{remote}]\ntype = protondrive\nusername = {user}\npassword = {obscured}\n");
        if !code.trim().is_empty() {
            body.push_str(&format!("2fa = {}\n", code.trim()));
        }
        self.write_file(conf, body.as_bytes(), 0o600, Effect::Live)?;
        let conf_s = conf.display().to_string();
        // Logging in once stores the session in the configuration, so the
        // one-time code is not needed again.
        self.rclone(&["about", &format!("{remote}:"), "--config", &conf_s], None)?;
        let text = fs::read_to_string(conf).map_err(|e| Error::io(conf, &e))?;
        let text: String = text
            .lines()
            .filter(|l| !l.starts_with("2fa"))
            .map(|l| format!("{l}\n"))
            .collect();
        Ok(SignIn {
            account: user.to_string(),
            token: Secret::new(text),
        })
    }

    fn web_sign_in(&self, kind: &str, remote: &str, target: Target) -> Result<SignIn> {
        let cmd = Cmd::new(
            Effect::Live,
            "rclone",
            &["authorize", kind, "--auth-no-open-browser"],
        );
        let mut child = self
            .command(&cmd)
            .spawn()
            .map_err(|e| spawn_error(&cmd, &e))?;
        let stderr = child.stderr.take();
        let stdout = child.stdout.take();
        // rclone prints the local address to open on stderr, and the token on
        // stdout. Its stderr is read to the end, so that rclone never writes
        // into a closed pipe (which would end it).
        let (url_tx, url_rx) = mpsc::channel();
        if let Some(s) = stderr {
            thread::spawn(move || {
                let mut url_tx = Some(url_tx);
                for line in BufReader::new(s).lines().map_while(std::result::Result::ok) {
                    if let Some(url) = line
                        .split_whitespace()
                        .find(|w| w.starts_with("http://127.0.0.1:"))
                        && let Some(tx) = url_tx.take()
                    {
                        let _ = tx.send(url.to_string());
                    }
                }
            });
        }
        let Ok(url) = url_rx.recv_timeout(std::time::Duration::from_secs(30)) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::Check("rclone did not offer a sign-in page.".into()));
        };
        let mut args = vec!["--title".to_string(), target.name().to_string()];
        for domain in target.web_domains() {
            args.extend(["--allow".to_string(), (*domain).to_string()]);
        }
        args.extend(["--allow".to_string(), "127.0.0.1".to_string(), url]);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let browser_cmd = Cmd::new(Effect::Live, &self.signin_browser, &args);
        let mut browser = match Command::new(&browser_cmd.program)
            .args(&browser_cmd.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(b) => b,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(spawn_error(&browser_cmd, &e));
            }
        };
        // The token comes on rclone's stdout when it ends; read it aside.
        let (tx, rx) = mpsc::channel();
        if let Some(mut s) = stdout {
            thread::spawn(move || {
                let mut text = String::new();
                let _ = s.read_to_string(&mut text);
                let _ = tx.send(text);
            });
        }
        // Whichever ends first ends the other: rclone with the answer closes
        // the browser; the browser closed (Cancel) stops rclone.
        let mut cancelled = false;
        loop {
            if child.try_wait().ok().flatten().is_some() {
                let _ = browser.kill();
                let _ = browser.wait();
                break;
            }
            if let Ok(Some(status)) = browser.try_wait() {
                // A browser that ended without the answer cancels at once;
                // one that saw the answer gives rclone a moment to print the
                // token.
                let waits = if status.success() { 50 } else { 0 };
                for _ in 0..waits {
                    if child.try_wait().ok().flatten().is_some() {
                        break;
                    }
                    thread::sleep(std::time::Duration::from_millis(100));
                }
                if child.try_wait().ok().flatten().is_none() {
                    let _ = child.kill();
                    cancelled = !status.success();
                }
                let _ = child.wait();
                break;
            }
            thread::sleep(std::time::Duration::from_millis(100));
        }
        let text = rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap_or_default();
        if cancelled {
            return Err(Error::Check("The sign-in was cancelled.".into()));
        }
        let token = text
            .split("--->")
            .nth(1)
            .and_then(|t| t.split("<---").next())
            .map(str::trim)
            .filter(|t| t.starts_with('{'))
            .ok_or_else(|| {
                Error::Check("The sign-in did not finish; no token came back.".into())
            })?;
        let mut body = format!("[{remote}]\ntype = {kind}\ntoken = {token}\n");
        if kind == "drive" {
            body.push_str("scope = drive.file\n");
        }
        if kind == "onedrive" {
            body.push_str("drive_type = personal\n");
        }
        Ok(SignIn {
            account: format!("your {} account", target.name()),
            token: Secret::new(body),
        })
    }
}
