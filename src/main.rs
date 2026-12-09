//! `sketch-installer`: the full-screen installer of Sketch Linux.
//!
//! It is a dry run unless started with `--erase-disks`: the dry run reads
//! the machine (or the sample machine), walks every sheet and the whole
//! install, and only logs the commands it would run.

mod ui;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use clap::{Parser, ValueEnum};
use sketch_draw::pen::{FONT_BYTES, LETTER};

use sketch_installer::backend::Backend;
use sketch_installer::backend::real::Real;
use sketch_installer::backend::sim::{Fault, Sim};
use sketch_installer::backend::split::Split;
use sketch_installer::install::Settings;
use sketch_installer::log::Logger;
use sketch_installer::model::Sheet;
use sketch_installer::model::hardware::Rules;
use sketch_installer::probe::{Live, Sample, SampleCpu, System};

use ui::film::Content;
use ui::{App, CRASH_FILE, Config, Start};

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Machine {
    Zen5,
    Intel,
    RyzenAi,
    Z13,
    Old,
    Spark,
    Snapdragon,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Theme {
    Light,
    Dark,
}

#[derive(Debug, Parser)]
#[command(
    version,
    about = "The full-screen installer of Sketch Linux. A dry run unless started with --erase-disks."
)]
struct Args {
    /// Really install: partition, format and write the chosen disks.
    /// Without this flag nothing is written to any disk.
    #[arg(long)]
    erase_disks: bool,
    /// Show the sample machine of the design review instead of this one
    /// (dry run only).
    #[arg(long, value_enum)]
    sample: Option<Machine>,
    /// The sample machine has no TPM 2.0.
    #[arg(long, requires = "sample")]
    no_tpm: bool,
    /// The sample machine has no Wi-Fi card.
    #[arg(long, requires = "sample")]
    no_wifi: bool,
    /// Open at a given screen: film, fold, scene-1 … scene-7, finale, or a
    /// sheet (operator, disks, kernel, network, backup, review); `install`
    /// starts the dry-run install with the example values.
    #[arg(long, default_value = "film")]
    start: String,
    /// Fill in the example values of the design review.
    #[arg(long)]
    example: bool,
    /// The install log.
    #[arg(long, default_value = "/tmp/sketch-installer/install.log")]
    log: PathBuf,
    /// A writable directory on the stick for the log when the install fails.
    #[arg(long)]
    stick_log_dir: Option<PathBuf>,
    /// The installer stick, when it cannot be found from the mounts.
    #[arg(long)]
    installer_device: Option<String>,
    /// The directory of the distribution's hardware tables (graphics.toml,
    /// accelerators.toml, platforms.toml). Without it the installer's own
    /// test copy is used.
    #[arg(long)]
    hardware_rules: Option<PathBuf>,
    /// How the root helper is started, with its arguments. The screens run
    /// as an ordinary user; disks, the pool and the new system are changed
    /// only by this helper. Default: `sudo -n` with the helper next to this
    /// program, by its full path, which is what the live image's sudo rule
    /// names.
    #[arg(long, num_args = 1..)]
    helper: Option<Vec<String>>,
    /// The terminal to open, with its arguments.
    #[arg(long, num_args = 1.., default_values = ["foot"])]
    terminal: Vec<String>,
    /// The program that shows a provider's sign-in page.
    #[arg(long, default_value = "sketch-signin")]
    signin_browser: String,
    /// Light or dark; by default the desktop's preference.
    #[arg(long, value_enum)]
    theme: Option<Theme>,
    /// Run in a window instead of full screen.
    #[arg(long)]
    windowed: bool,
    /// Run the dry run at full speed instead of at a watchable pace.
    #[arg(long)]
    fast: bool,
    /// Make operation number N of the dry run fail, to see how a failure
    /// is shown (dry run only).
    #[arg(long, value_name = "N", conflicts_with = "erase_disks")]
    inject_fault: Option<usize>,
}

fn start(s: &str) -> Result<Start, String> {
    Ok(match s {
        "film" => Start::Film,
        "fold" => Start::Still(Content::Fold),
        "finale" => Start::Still(Content::Finale { installed: false }),
        "operator" => Start::Sheet(Sheet::Operator),
        "disks" => Start::Sheet(Sheet::Disks),
        "kernel" => Start::Sheet(Sheet::Kernel),
        "network" => Start::Sheet(Sheet::Network),
        "backup" => Start::Sheet(Sheet::Backup),
        "review" => Start::Sheet(Sheet::Review),
        "install" => Start::Install,
        other => match other
            .strip_prefix("scene-")
            .and_then(|n| n.parse::<usize>().ok())
        {
            Some(n @ 1..=7) => Start::Still(Content::Scene(n - 1)),
            _ => return Err(format!("unknown screen {other:?}")),
        },
    })
}

fn main() -> std::process::ExitCode {
    let args = Args::parse();
    let helper = args.helper.clone().unwrap_or_else(default_helper);
    let start = match start(&args.start) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("sketch-installer: {e}");
            return std::process::ExitCode::from(2);
        }
    };
    if args.erase_disks && matches!(start, Start::Install) {
        eprintln!(
            "sketch-installer: --start install only runs the dry run; a real install starts from the review sheet."
        );
        return std::process::ExitCode::from(2);
    }
    if args.erase_disks && args.sample.is_some() {
        eprintln!(
            "sketch-installer: --erase-disks cannot be used with --sample: the sample machine is not this machine."
        );
        return std::process::ExitCode::from(2);
    }

    let log = Logger::open(&args.log);
    // The previous run's crash, if there was one, opens the recovery sheet.
    let crash = std::fs::read_to_string(CRASH_FILE).ok();
    let _ = std::fs::remove_file(CRASH_FILE);
    install_panic_hook(log.clone());

    let system: Arc<dyn System> = match args.sample {
        Some(m) => {
            let cpu = match m {
                Machine::Zen5 => SampleCpu::Zen5,
                Machine::Intel => SampleCpu::Intel,
                Machine::RyzenAi => SampleCpu::RyzenAi,
                Machine::Z13 => SampleCpu::Z13,
                Machine::Old => SampleCpu::Old,
                Machine::Spark => SampleCpu::Spark,
                Machine::Snapdragon => SampleCpu::Snapdragon,
            };
            Arc::new(Sample::new(cpu, !args.no_tpm, !args.no_wifi))
        }
        None => Arc::new(Live {
            log: log.clone(),
            installer_device: args.installer_device.clone(),
            helper: helper.clone(),
        }),
    };
    let backend: Arc<dyn Backend> = if args.erase_disks {
        Arc::new(Split::new(
            Real {
                signin_browser: args.signin_browser.clone(),
                scratch: PathBuf::from("/tmp/sketch-installer"),
                path: None,
            },
            helper.clone(),
        ))
    } else {
        let sim = Sim::dry_run(!args.fast);
        Arc::new(match args.inject_fault {
            Some(n) => sim.with_fault(n, Fault::Fail),
            None => sim,
        })
    };
    let config = Config {
        backend,
        system,
        log,
        settings: Settings {
            root: PathBuf::from("/mnt"),
            stick_log_dir: args.stick_log_dir.clone(),
        },
        terminal: args.terminal.clone(),
        start,
        dark: args.theme.map(|t| matches!(t, Theme::Dark)),
        crash,
        example: args.example,
        rules: match &args.hardware_rules {
            Some(dir) => Rules::load(dir),
            None => Rules::builtin(),
        },
    };

    let boot = Mutex::new(Some(config));
    let mut app = iced::application(
        move || match boot.lock().ok().and_then(|mut g| g.take()) {
            Some(cfg) => App::new(cfg),
            // iced boots once; a second boot has no configuration left.
            None => std::process::exit(1),
        },
        App::update,
        App::view,
    )
    .title(App::title)
    .subscription(App::subscription)
    .theme(App::theme)
    .antialiasing(true)
    .default_font(LETTER)
    .window(iced::window::Settings {
        fullscreen: !args.windowed,
        size: iced::Size::new(1440.0, 900.0),
        ..Default::default()
    })
    .exit_on_close_request(args.windowed);
    for f in FONT_BYTES {
        app = app.font(f);
    }
    match app.run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("sketch-installer: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// `sudo -n <this program's directory>/sketch-installer-helper`: the helper
/// of the same package, by the full path the live image allows.
fn default_helper() -> Vec<String> {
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

/// Saves what went wrong to the log and leaves a crash report, so that the
/// installer, when started again, opens the recovery sheet.
fn install_panic_hook(log: Logger) {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let what = ui::panic_text(info.payload());
        let at = info
            .location()
            .map(|l| format!(" at {}:{}", l.file(), l.line()))
            .unwrap_or_default();
        log.fail(format!("internal error{at}: {what}"));
        let _ = std::fs::create_dir_all("/tmp/sketch-installer");
        let _ = std::fs::write(CRASH_FILE, format!("{what}{at}"));
        default(info);
    }));
}
