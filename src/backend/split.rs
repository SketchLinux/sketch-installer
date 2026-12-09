//! The real backend of the installer's screens, which run as an ordinary
//! user: programs that need no privilege run here; everything that needs
//! root (the disks, the pool, the new system under /mnt, the hardware
//! report, network test profiles) goes to `sketch-installer-helper` as a
//! typed operation. A command that is neither is refused.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use super::real::Real;
use super::{Backend, Built, Cmd, Effect, Mode, Output, WifiTest};
use crate::error::{Error, Result};
use crate::helper::{self, ArmDisk, KEY_FILE, Op, ROOT, Request, Response, USER_PROGRAMS};
use crate::hostnix::HostModel;
use crate::model::backup::{SignIn, Target};
use crate::model::network::WgConfig;
use crate::secret::Secret;

pub struct Split {
    /// Runs the programs that need no privilege.
    pub local: Real,
    /// How the helper is started, for example `sudo -n sketch-installer-helper`.
    pub helper: Vec<String>,
    /// The token of the armed disks, once they are armed.
    token: Mutex<Option<String>>,
    /// What the helper built: only these scripts and this system are run.
    built: Mutex<Option<Built>>,
}

impl Split {
    pub fn new(local: Real, helper: Vec<String>) -> Self {
        Self {
            local,
            helper,
            token: Mutex::new(None),
            built: Mutex::new(None),
        }
    }

    fn built(&self) -> MutexGuard<'_, Option<Built>> {
        self.built.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn token(&self) -> MutexGuard<'_, Option<String>> {
        self.token.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn send(
        &self,
        op: Op,
        secret: Option<&Secret>,
        line: &mut dyn FnMut(&str),
    ) -> Result<Response> {
        let req = Request {
            op,
            token: self.token().clone(),
            secret: secret.map(|s| s.expose().to_string()),
        };
        helper::call(&self.helper, &req, line)
    }

    fn done(&self, op: Op) -> Result<()> {
        match self.send(op, None, &mut |_| {})? {
            Response::Done => Ok(()),
            other => Err(helper::unexpected(other)),
        }
    }
}

/// Files of the new system and the passphrase file belong to root.
fn privileged(path: &Path) -> bool {
    path.starts_with(ROOT) || path == Path::new(KEY_FILE)
}

fn s(path: &Path) -> String {
    path.display().to_string()
}

impl Backend for Split {
    fn mode(&self) -> Mode {
        Mode::Real
    }

    fn run(&self, cmd: &Cmd, line: &mut dyn FnMut(&str)) -> Result<Output> {
        let op = Op::from_cmd(cmd, self.built().as_ref());
        match op {
            Some(op) => helper::into_output(self.send(op, cmd.stdin.as_ref(), line)?),
            None if USER_PROGRAMS.contains(&cmd.program.as_str()) => self.local.run(cmd, line),
            None => Err(Error::Invalid(format!(
                "{cmd} is not an operation the installer may run as root; refused"
            ))),
        }
    }

    fn write_file(&self, path: &Path, data: &[u8], mode: u32, effect: Effect) -> Result<()> {
        if privileged(path) {
            self.done(Op::WriteFile {
                path: s(path),
                data: data.to_vec(),
                mode,
            })
        } else {
            self.local.write_file(path, data, mode, effect)
        }
    }

    fn read_file(&self, path: &Path) -> Result<Vec<u8>> {
        if !privileged(path) {
            return self.local.read_file(path);
        }
        match self.send(Op::ReadFile { path: s(path) }, None, &mut |_| {})? {
            Response::Data { data } => Ok(data),
            other => Err(helper::unexpected(other)),
        }
    }

    fn read_dir(&self, path: &Path) -> Result<Vec<String>> {
        if !privileged(path) {
            return self.local.read_dir(path);
        }
        match self.send(Op::ReadDir { path: s(path) }, None, &mut |_| {})? {
            Response::Names { names } => Ok(names),
            other => Err(helper::unexpected(other)),
        }
    }

    fn create_dir_all(&self, path: &Path, mode: u32, effect: Effect) -> Result<()> {
        if privileged(path) {
            self.done(Op::Mkdir {
                path: s(path),
                mode,
            })
        } else {
            self.local.create_dir_all(path, mode, effect)
        }
    }

    fn remove_file(&self, path: &Path, effect: Effect) -> Result<()> {
        if privileged(path) {
            self.done(Op::Remove { path: s(path) })
        } else {
            self.local.remove_file(path, effect)
        }
    }

    fn spawn(&self, cmd: &Cmd) -> Result<()> {
        self.local.spawn(cmd)
    }

    fn test_wifi(&self, test: &WifiTest) -> Result<String> {
        let op = Op::TestProfile {
            profile: test.profile.expose().to_string(),
            device: Some(test.device.clone()),
        };
        match self.send(op, None, &mut |_| {})? {
            Response::Text { text } => Ok(text),
            other => Err(helper::unexpected(other)),
        }
    }

    fn test_wireguard(&self, _cfg: &WgConfig, profile: &Secret) -> Result<String> {
        match self.send(
            Op::TestProfile {
                profile: profile.expose().to_string(),
                device: None,
            },
            None,
            &mut |_| {},
        )? {
            Response::Text { text } => Ok(text),
            other => Err(helper::unexpected(other)),
        }
    }

    fn sign_in(&self, target: Target, proton: Option<(&str, &Secret, &str)>) -> Result<SignIn> {
        self.local.sign_in(target, proton)
    }

    fn build(&self, model: &HostModel, line: &mut dyn FnMut(&str)) -> Result<Built> {
        match self.send(
            Op::Build {
                model: Box::new(model.clone()),
            },
            None,
            line,
        )? {
            Response::Built { built } => {
                *self.built() = Some(built.clone());
                Ok(built)
            }
            other => Err(helper::unexpected(other)),
        }
    }

    fn write_config(&self, _built: &Built) -> Result<()> {
        // The helper writes the files of its own build, not ours.
        self.done(Op::WriteConfig {})
    }

    fn arm(&self, disks: &[(String, u64)]) -> Result<()> {
        if self.token().is_some() {
            return Ok(());
        }
        let disks = disks
            .iter()
            .map(|(by_id, size)| ArmDisk {
                by_id: by_id.clone(),
                size: *size,
            })
            .collect();
        match self.send(Op::Arm { disks }, None, &mut |_| {})? {
            Response::Armed { token } => {
                *self.token() = Some(token);
                Ok(())
            }
            other => Err(helper::unexpected(other)),
        }
    }

    fn disarm(&self) -> Result<()> {
        let r = self.done(Op::Disarm {});
        *self.token() = None;
        r
    }
}
