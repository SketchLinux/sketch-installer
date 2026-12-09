use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use super::*;
use crate::backend::sim::{Fault, Sim};
use crate::hostgen::Input;
use crate::model::Choices;
use crate::model::disks::Tpm;
use crate::probe::{Sample, SampleCpu};

fn choices() -> Choices {
    let mut c = Choices::default();
    c.operator.set_full_name("Ada Lovelace".into());
    c.operator.host_name = "analytical".into();
    c.operator.password = Secret::new("correct horse battery staple");
    c.operator.password2 = c.operator.password.clone();
    c.storage
        .toggle("/dev/disk/by-id/nvme-Samsung_SSD_990_PRO_2TB_S7KHNJ0W512381");
    c.storage
        .toggle("/dev/disk/by-id/nvme-WD_BLACK_SN850X_2000GB_23461Y800712");
    c.storage.passphrase = Secret::new("vellum plotter ink 1946");
    c.storage.passphrase2 = c.storage.passphrase.clone();
    c
}

fn job(system: &Sample, c: &Choices) -> Job {
    let disks = system.disks().unwrap();
    let machine = system.machine().unwrap();
    let found = system.network(false).unwrap();
    let input = Input {
        choices: c,
        disks: &disks,
        machine: &machine,
        found: &found,
        host_id: "1a2b3c4d",
        facter: true,
        nonfree: false,
    };
    Job::new(&input, &system.tpm()).unwrap()
}

fn settings() -> Settings {
    Settings {
        stick_log_dir: Some(PathBuf::from("/run/sketch-stick")),
        ..Settings::default()
    }
}

/// What one run did: events, each with the number of backend operations
/// done when it was emitted.
struct Run {
    outcome: Outcome,
    events: Vec<(Event, usize)>,
}

fn run(sim: &Sim, system: &Sample, job: &Job, decision: Decision, cancel_at: Option<Step>) -> Run {
    let log = Logger::memory();
    let settings = settings();
    let mut inst = Installer::new(sim, &log, system, job, &settings);
    let cancel = AtomicBool::new(false);
    let events = Mutex::new(Vec::new());
    let mut emit = |e: Event| {
        if let (Event::Started(s), Some(c)) = (&e, cancel_at)
            && *s == c
        {
            cancel.store(true, Ordering::SeqCst);
        }
        events.lock().unwrap().push((e, sim.op_count()));
    };
    let mut retried = false;
    let mut decide = |_: Step, _: &Error| {
        // Retry once, then start over, so a run always ends.
        if decision == Decision::Retry && !retried {
            retried = true;
            Decision::Retry
        } else {
            Decision::StartOver
        }
    };
    let outcome = drive(&mut inst, &cancel, &mut emit, &mut decide);
    Run {
        outcome,
        events: events.into_inner().unwrap(),
    }
}

fn is_cleanup(op: &str) -> bool {
    op.starts_with("umount")
        || op.starts_with("zpool export")
        || op == "rm /tmp/zfs.key"
        || op == "disarm"
}

#[test]
fn a_clean_run_installs_and_closes_the_pool() {
    let system = Sample::new(SampleCpu::Zen5, true, true);
    let c = choices();
    let job = job(&system, &c);
    let sim = Sim::fake();
    let r = run(&sim, &system, &job, Decision::StartOver, None);
    assert_eq!(r.outcome, Outcome::Installed);
    assert!(!sim.pool_imported());
    let hash = String::from_utf8(sim.file("/mnt/persist/secrets/ada.hash").unwrap()).unwrap();
    assert!(hash.starts_with("$y$"));
    let host = String::from_utf8(
        sim.file("/mnt/persist/etc/nixos/hosts/analytical/default.nix")
            .unwrap(),
    )
    .unwrap();
    assert!(host.contains("sketch.lib.zfs.mirror"));
    assert!(
        sim.file("/mnt/persist/var/log/sketch-install.log")
            .is_some()
    );
    assert!(
        sim.file(KEY_FILE).is_none(),
        "the passphrase file is removed at the end"
    );
    assert!(
        sim.file("/mnt/boot-fallback/loader/entries/nixos-generation-1.conf")
            .is_some()
    );

    // Nothing touches the chosen disks before the point of no return.
    let ops = sim.ops();
    let ponr = r
        .events
        .iter()
        .find(|(e, _)| matches!(e, Event::PastNoReturn))
        .map(|(_, n)| *n)
        .unwrap();
    assert!(ops[..ponr].iter().all(|o| o.effect != Effect::Target));
    assert!(ops[ponr..].iter().any(|o| o.effect == Effect::Target));
}

/// Injects every kind of fault into every operation of a clean run, one at
/// a time. Each run must either still install (the fault hit something
/// harmless, like an unmount before anything was mounted) or stop at the
/// failing step with nothing else run but the clean-up; a failure before the
/// point of no return must leave the disks untouched.
#[test]
fn a_failure_anywhere_stops_cleanly() {
    let system = Sample::new(SampleCpu::Zen5, true, true);
    let c = choices();
    let job = job(&system, &c);
    let total = {
        let sim = Sim::fake();
        run(&sim, &system, &job, Decision::StartOver, None);
        sim.op_count()
    };
    assert!(total > 50);
    for fault in [Fault::Fail, Fault::Missing, Fault::Garbage] {
        for at in 0..total {
            let sim = Sim::fake().with_fault(at, fault);
            let r = run(&sim, &system, &job, Decision::StartOver, None);
            let ops = sim.ops();
            let failed = r.events.iter().find_map(|(e, n)| match e {
                Event::Failed { step, .. } => Some((*step, *n)),
                _ => None,
            });
            let Some((step, n)) = failed else {
                assert_eq!(
                    r.outcome,
                    Outcome::Installed,
                    "{fault:?} at {at}: no failure, so it must install"
                );
                continue;
            };
            let ctx = format!(
                "{fault:?} at op {at} ({}), failed in {step:?}",
                ops[at].what
            );
            assert_eq!(r.outcome, Outcome::StartOver, "{ctx}");
            // No step starts after the failure.
            let after: Vec<&Event> = r
                .events
                .iter()
                .skip_while(|(e, _)| !matches!(e, Event::Failed { .. }))
                .skip(1)
                .map(|(e, _)| e)
                .collect();
            assert!(
                after.is_empty(),
                "{ctx}: events after the failure: {after:?}"
            );
            // Only the clean-up runs after the failure.
            for o in &ops[n..] {
                assert!(
                    is_cleanup(&o.what),
                    "{ctx}: ran {} after the failure",
                    o.what
                );
            }
            if !step.writes_disks() {
                assert!(
                    ops.iter().all(|o| o.effect != Effect::Target),
                    "{ctx}: a proof failed, yet the disks were written"
                );
            }
            assert!(
                sim.file(KEY_FILE).is_none() || ops[at].what == "rm /tmp/zfs.key",
                "{ctx}: key file left behind"
            );
        }
    }
}

#[test]
fn a_failed_step_can_be_retried() {
    let system = Sample::new(SampleCpu::Zen5, true, true);
    let c = choices();
    let job = job(&system, &c);
    let clean = Sim::fake();
    run(&clean, &system, &job, Decision::StartOver, None);
    for prefix in [
        "nixos-install",
        "nixos-enter",
        "write /mnt/persist/secrets",
        "sgdisk",
        "zfs load-key",
    ] {
        let at = clean
            .ops()
            .iter()
            .position(|o| o.what.starts_with(prefix))
            .unwrap();
        let sim = Sim::fake().with_fault(at, Fault::Fail);
        let r = run(&sim, &system, &job, Decision::Retry, None);
        assert_eq!(
            r.outcome,
            Outcome::Installed,
            "retry after a failure in {prefix}"
        );
        assert!(!sim.pool_imported());
    }
}

#[test]
fn changed_disks_are_refused_before_anything_is_written() {
    let system = Sample::new(SampleCpu::Zen5, true, true);
    let c = choices();
    let job = job(&system, &c);

    let mut grown = crate::probe::sample_disks();
    grown[1].size += 4096;
    system.set_disks(grown);
    let sim = Sim::fake();
    let r = run(&sim, &system, &job, Decision::StartOver, None);
    assert_eq!(r.outcome, Outcome::StartOver);
    assert!(r.events.iter().any(|(e, _)| matches!(
        e,
        Event::Failed {
            error: Error::DisksChanged(_),
            ..
        }
    )));
    assert!(sim.ops().iter().all(|o| o.effect != Effect::Target));

    let mut mounted = crate::probe::sample_disks();
    mounted[0].in_use.push("Mounted at /data".into());
    system.set_disks(mounted);
    let sim = Sim::fake();
    let r = run(&sim, &system, &job, Decision::StartOver, None);
    assert!(r.events.iter().any(|(e, _)| matches!(
        e,
        Event::Failed {
            step: Step::ReadDisks,
            error: Error::DiskInUse(_),
            ..
        }
    )));
    assert!(sim.ops().iter().all(|o| o.effect != Effect::Target));
}

#[test]
fn cancel_before_the_point_of_no_return_leaves_the_disks_and_no_key() {
    let system = Sample::new(SampleCpu::Zen5, true, true);
    let c = choices();
    let job = job(&system, &c);
    let sim = Sim::fake();
    let r = run(
        &sim,
        &system,
        &job,
        Decision::StartOver,
        Some(Step::RereadDisks),
    );
    assert_eq!(r.outcome, Outcome::Cancelled);
    assert!(sim.ops().iter().all(|o| o.effect != Effect::Target));
    assert!(sim.file(KEY_FILE).is_none());
    // A cancel after the point of no return is not honoured.
    let sim = Sim::fake();
    let r = run(
        &sim,
        &system,
        &job,
        Decision::StartOver,
        Some(Step::Partition),
    );
    assert_eq!(r.outcome, Outcome::Installed);
}

#[test]
fn without_a_hardware_report_a_generic_hardware_nix_is_written() {
    let system = Sample::new(SampleCpu::Zen5, true, true);
    let c = choices();
    let job = job(&system, &c);
    let clean = Sim::fake();
    run(&clean, &system, &job, Decision::StartOver, None);
    assert!(
        clean
            .file("/mnt/persist/etc/nixos/hosts/analytical/facter.json")
            .is_some()
    );
    let at = clean
        .ops()
        .iter()
        .position(|o| o.what == "nixos-facter")
        .unwrap();
    let sim = Sim::fake().with_fault(at, Fault::Fail);
    let r = run(&sim, &system, &job, Decision::StartOver, None);
    assert_eq!(r.outcome, Outcome::Installed);
    let host = String::from_utf8(
        sim.file("/mnt/persist/etc/nixos/hosts/analytical/default.nix")
            .unwrap(),
    )
    .unwrap();
    assert!(host.contains("imports = [ ./hardware.nix ];") && !host.contains("facter"));
    assert!(
        sim.file("/mnt/persist/etc/nixos/hosts/analytical/hardware.nix")
            .is_some()
    );
    assert!(
        sim.file("/mnt/persist/etc/nixos/hosts/analytical/facter.json")
            .is_none()
    );
}

/// The screens run as an ordinary user: every command of an install either
/// runs as that user or is exactly one of the helper's operations.
#[test]
fn every_privileged_command_is_an_operation_of_the_helper() {
    let system = Sample::new(SampleCpu::Zen5, true, true);
    let c = choices();
    let job = job(&system, &c);
    let sim = Sim::fake();
    run(&sim, &system, &job, Decision::StartOver, None);
    let built = crate::backend::Built {
        toplevel: "/nix/store/0v6sj9cp2wkb4x1q-nixos-system-analytical-26.11".into(),
        format: "/nix/store/1h3kd9wq8vz7y5m2-disko-format".into(),
        mount: "/nix/store/2k4ld8xp7qz6n3c1-disko-mount".into(),
        plan: String::new(),
        host: "analytical".into(),
        host_nix: String::new(),
        hardware_name: String::new(),
        hardware: String::new(),
    };
    for cmd in sim.cmds() {
        let op = crate::helper::Op::from_cmd(&cmd, Some(&built));
        let user = crate::helper::USER_PROGRAMS.contains(&cmd.program.as_str());
        assert!(
            op.is_some() || user,
            "{cmd} is neither a user program nor a helper operation"
        );
        assert!(
            !(user && cmd.effect == Effect::Target && op.is_none()),
            "{cmd} writes the disks as the user"
        );
    }
    assert!(sim.ops().iter().any(|o| o.what.starts_with("arm ")));
    assert!(
        sim.ops()
            .last()
            .is_some_and(|o| o.what == "disarm" || o.what.starts_with("zpool list"))
    );
}

#[test]
fn an_incomplete_sheet_makes_no_job() {
    let system = Sample::new(SampleCpu::Zen5, false, true);
    let mut c = choices();
    c.storage.usb_unlock = true;
    let disks = system.disks().unwrap();
    let machine = system.machine().unwrap();
    let found = system.network(false).unwrap();
    let input = Input {
        choices: &c,
        disks: &disks,
        machine: &machine,
        found: &found,
        host_id: "1a2b3c4d",
        facter: true,
        nonfree: false,
    };
    assert!(matches!(
        Job::new(&input, &Tpm::default()),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn the_disk_script_may_name_only_the_chosen_disks() {
    let s = "device=/dev/disk/by-id/nvme-A\nsgdisk /dev/disk/by-id/nvme-A-part1\nx=\"/dev/disk/by-id/ata-B\"";
    let named = by_id_paths(s);
    assert_eq!(
        named.into_iter().collect::<Vec<_>>(),
        vec!["/dev/disk/by-id/ata-B", "/dev/disk/by-id/nvme-A"]
    );
    assert!(raw_device_names(s).is_empty());
    assert_eq!(
        raw_device_names("wipefs /dev/sda1")
            .into_iter()
            .collect::<Vec<_>>(),
        vec!["/dev/sda1"]
    );
}
