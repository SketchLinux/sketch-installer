//! `sketch-install-auto`: the real install without the screens, for the VM
//! test of the live image. It reads an answers file, fills the same sheets
//! as the installer, checks them with the same rules (`Job::new`), and runs
//! the same steps through the same root helper. On a failure it starts
//! over (closes what it opened) and ends with exit status 1.
//!
//! Usage: sketch-install-auto ANSWERS.json [LOG]
//!
//! The answers (every field but the four marked optional is required):
//!
//! ```json
//! { "host": "sketchvm", "full_name": "Test Operator",
//!   "user": "tester",                       (optional: from the full name)
//!   "password": "...", "passphrase": "...",
//!   "disks": ["/dev/disk/by-id/nvme-..."],  (pick order)
//!   "kernel": "cachyos-x86-64-v3",          (optional: the recommended one)
//!   "nonfree": false }                      (optional)
//! ```

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

use serde::Deserialize;
use sketch_installer::backend::real::Real;
use sketch_installer::backend::split::Split;
use sketch_installer::hostgen::{self, Input};
use sketch_installer::install::{self, Decision, Event, Installer, Job, Outcome, Settings};
use sketch_installer::log::Logger;
use sketch_installer::model::Choices;
use sketch_installer::model::kernel::Kernel;
use sketch_installer::probe::{Live, System};
use sketch_installer::secret::Secret;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answers {
    host: String,
    full_name: String,
    user: Option<String>,
    password: String,
    passphrase: String,
    disks: Vec<String>,
    kernel: Option<String>,
    #[serde(default)]
    nonfree: bool,
}

const KERNELS: [Kernel; 7] = [
    Kernel::CachyZen4,
    Kernel::CachyV4,
    Kernel::CachyV3,
    Kernel::CachyV2,
    Kernel::Upstream,
    Kernel::NvidiaGb10,
    Kernel::SnapdragonX,
];

fn helper() -> Vec<String> {
    let path = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("sketch-installer-helper")))
        .filter(|p| p.exists())
        .map_or_else(
            || "sketch-installer-helper".to_string(),
            |p| p.display().to_string(),
        );
    vec!["sudo".into(), "-n".into(), path]
}

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("sketch-install-auto: {msg}");
    ExitCode::from(1)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let Some(path) = args.get(1) else {
        return fail("usage: sketch-install-auto ANSWERS.json [LOG]");
    };
    let log_path = args.get(2).map_or_else(
        || PathBuf::from("/tmp/sketch-installer/install.log"),
        PathBuf::from,
    );
    let answers: Answers = match std::fs::read_to_string(path)
        .map_err(|e| e.to_string())
        .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
    {
        Ok(a) => a,
        Err(e) => return fail(format!("{path}: {e}")),
    };

    let log = Logger::open(&log_path);
    let helper = helper();
    let system = Live {
        log: log.clone(),
        helper: helper.clone(),
        installer_device: None,
    };
    let backend = Split::new(
        Real {
            signin_browser: "sketch-signin".into(),
            scratch: PathBuf::from("/tmp/sketch-installer"),
            path: None,
        },
        helper,
    );

    let (disks, machine, found) = match (system.disks(), system.machine(), system.network(false)) {
        (Ok(d), Ok(m), Ok(f)) => (d, m, f),
        (d, m, f) => {
            let e = [d.err(), m.err(), f.err()]
                .into_iter()
                .flatten()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join("; ");
            return fail(format!("reading the machine: {e}"));
        }
    };
    let facter = system.hardware().is_ok();

    let mut c = Choices::default();
    c.operator.set_full_name(answers.full_name.clone());
    if let Some(u) = &answers.user {
        c.operator.user_name = u.clone();
    }
    c.operator.host_name = answers.host.clone();
    c.operator.password = Secret::new(answers.password.clone());
    c.operator.password2 = c.operator.password.clone();
    for d in &answers.disks {
        c.storage.toggle(d);
    }
    c.storage.passphrase = Secret::new(answers.passphrase.clone());
    c.storage.passphrase2 = c.storage.passphrase.clone();
    c.nonfree = answers.nonfree;
    if let Some(k) = &answers.kernel {
        match KERNELS.iter().find(|x| x.nix() == k) {
            Some(x) => c.kernel = Some(*x),
            None => return fail(format!("unknown kernel {k}")),
        }
    }

    let host_id = hostgen::host_id();
    let input = Input {
        choices: &c,
        disks: &disks,
        machine: &machine,
        found: &found,
        host_id: &host_id,
        facter,
        nonfree: answers.nonfree,
    };
    let job = match Job::new(&input, &system.tpm()) {
        Ok(j) => j,
        Err(e) => return fail(format!("the answers do not pass the sheets: {e}")),
    };
    println!(
        "installing {} on {} ({}), kernel {}",
        job.host,
        job.disks
            .iter()
            .filter_map(|d| d.by_id.clone())
            .collect::<Vec<_>>()
            .join(", "),
        job.layout,
        job.kernel
    );

    let settings = Settings::default();
    let mut inst = Installer::new(&backend, &log, &system, &job, &settings);
    let cancel = AtomicBool::new(false);
    let mut emit = |e: Event| match e {
        Event::Started(s) => println!("step {}: {}", s.index() + 1, s.title()),
        Event::Done(s) => println!("step {} done", s.index() + 1),
        _ => {}
    };
    let mut decide = |s: install::Step, e: &sketch_installer::error::Error| {
        eprintln!("step {} failed: {e}", s.index() + 1);
        Decision::StartOver
    };
    match install::drive(&mut inst, &cancel, &mut emit, &mut decide) {
        Outcome::Installed => {
            println!("installed");
            ExitCode::SUCCESS
        }
        other => fail(format!("{other:?}; the log is {}", log_path.display())),
    }
}
