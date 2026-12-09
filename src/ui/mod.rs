//! The installer's screens: the opening film, the seven sheets, and the
//! recovery sheet. The screens only show and collect; everything that acts on the
//! machine goes through the backend, on threads, never in the UI loop.

pub mod film;
pub mod frame;
pub mod opening;
pub mod plot;
pub mod sheets;
pub mod style;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::Instant;

use iced::keyboard::{self, Key, key::Named};
use iced::widget::{Space, button, canvas, column, container, stack, text, text_editor};
use iced::{Element, Event, Length, Padding, Size, Subscription, Task};
use sketch_draw::pen::{FIG, LETTER};

use sketch_installer::backend::{Backend, Cmd, Effect, Mode, WifiTest};
use sketch_installer::error::Error;
use sketch_installer::hostgen::{self, Data, Input};
use sketch_installer::install::{self, Decision, Installer, Job, Outcome, Settings, Step};
use sketch_installer::log::Logger;
use sketch_installer::model::backup::{SignIn, Target};
use sketch_installer::model::disks::{Disk, EspSize, Layout, Tpm};
use sketch_installer::model::hardware::{self as hw, Report, Rules};
use sketch_installer::model::kernel::{Kernel, Machine};
use sketch_installer::model::network::{
    EapMethod, Found, HiddenSecurity, Inner, IpMode, KillSwitch, Security, WgSource,
};
use sketch_installer::model::operator::Root;
use sketch_installer::model::{Choices, Sheet};
use sketch_installer::probe::System;
use sketch_installer::secret::Secret;

use film::{Content, Flight, Frame, Pose};
use frame::{BOTTOM, PAD_X, PAD_Y, RAIL, ZONE};
use style::Colors;

/// Where a crash report is left for the next start of the installer.
pub const CRASH_FILE: &str = "/tmp/sketch-installer/crash.txt";

/// Where the installer starts (the review links of the design have one each).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Start {
    Film,
    /// The opening film held at one moment.
    Still(opening::Key),
    Sheet(Sheet),
    /// The dry-run install with the example values, started at once.
    Install,
}

pub struct Config {
    pub backend: Arc<dyn Backend>,
    pub system: Arc<dyn System>,
    pub log: Logger,
    pub settings: Settings,
    pub terminal: Vec<String>,
    pub start: Start,
    pub dark: Option<bool>,
    /// What the previous run of the installer crashed on, if it did.
    pub crash: Option<String>,
    /// Fill in example values (for reviewing the later sheets).
    pub example: bool,
    /// The distribution's hardware tables.
    pub rules: Result<Rules, Error>,
}

pub enum Loaded<T> {
    Loading,
    Ready(T),
    Failed(Error),
}

impl<T> Loaded<T> {
    pub fn get(&self) -> Option<&T> {
        match self {
            Loaded::Ready(t) => Some(t),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Probe {
    Disks(Result<Vec<Disk>, Error>),
    Machine(Result<Machine, Error>),
    Tpm(Tpm),
    Network(Result<Found, Error>),
    WgFiles(Vec<(String, String)>),
    Hardware(Result<Report, Error>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counter {
    LocalHourly,
    LocalDaily,
    LocalWeekly,
    RemoteDaily,
    RemoteWeekly,
    RemoteMonthly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldId {
    Host,
    User,
    Path,
    Endpoint,
    Bucket,
    KeyId,
    Secret,
    ProtonUser,
    ProtonPass,
    Proton2fa,
}

#[derive(Debug, Clone)]
pub enum Message {
    Frame(Instant),
    Dark(bool),
    Resized(Size),
    Key(keyboard::Event),
    SkipFilm,
    ReplayFilm,
    Go(Sheet),
    Next,
    Probed(Probe),
    Rescan,
    // Sheet 1
    Keyboard(usize),
    Zone(usize),
    Locale(usize),
    FullName(String),
    UserName(String),
    HostName(String),
    Password(String),
    Password2(String),
    Root(Root),
    // Sheet 2
    ToggleDisk(String),
    Layout(Layout),
    Esp(EspSize),
    Passphrase(String),
    Passphrase2(String),
    UsbUnlock(bool),
    // Sheet 3
    Kernel(Kernel),
    Nonfree(bool),
    // Sheet 4
    PickWifi(String),
    Psk(String),
    ShowPsk(bool),
    TestWifi,
    WifiTested(Result<String, Error>),
    EapMethod(EapMethod),
    EapInner(Inner),
    EapIdentity(String),
    EapPassword(String),
    EapDomain(String),
    EapAnonymous(String),
    Hidden(bool),
    HiddenSsid(String),
    HiddenSecurity(HiddenSecurity),
    HiddenPsk(String),
    IpMode(IpMode),
    IpAddress(String),
    IpGateway(String),
    IpDns(String),
    WgSource(WgSource),
    WgFile(String),
    WgEdit(text_editor::Action),
    WgAuto(bool),
    Kill(KillSwitch),
    TestWg,
    WgTested(Result<String, Error>),
    // Sheet 5
    Count(Counter, i32),
    Target(Target),
    Field(FieldId, String),
    BackupDisk(String),
    SignIn,
    SignedIn(Result<SignIn, Error>),
    SignOut,
    KeySaved(bool),
    // Sheet 6
    Confirm(String),
    Install,
    // Sheet 7
    Cancel,
    Decide(Decision),
    ToggleLog,
    Restart,
    // Ways out
    Terminal,
    PowerMenu(bool),
    PowerOff,
    Reboot,
    Recover,
}

/// What the install thread reports.
pub enum Progress {
    Event(install::Event),
    End(Outcome),
}

#[derive(Debug, Clone, PartialEq)]
pub enum StepState {
    Waiting,
    Running,
    Done,
    Failed,
}

pub struct Running {
    pub job: Job,
    pub start: Instant,
    rx: Receiver<Progress>,
    decide: Sender<Decision>,
    cancel: Arc<AtomicBool>,
    pub steps: Vec<StepState>,
    pub current: Option<Step>,
    pub frac: f32,
    pub past_no_return: bool,
    pub failure: Option<(Step, Error, Option<PathBuf>)>,
    pub outcome: Option<Outcome>,
    pub show_log: bool,
    pub cancelling: bool,
    // The film of the install: one era per group of steps.
    pub scene: usize,
    pub scene_t0: f32,
    pub flight: Flight,
    pub finale: Option<(f32, Pose)>,
}

impl Running {
    pub fn ms(&self, now: Instant) -> f32 {
        now.saturating_duration_since(self.start).as_secs_f32() * 1000.0
    }

    pub fn film(&self, now: Instant) -> Frame {
        let t = self.ms(now);
        if let Some((t0, from)) = self.finale {
            return film::finale_frame(t - t0, from, true);
        }
        Frame {
            layers: vec![film::Layer {
                content: Content::Scene(self.scene),
                plot: plot::Plot {
                    t: t - self.scene_t0,
                    total: 1800.0,
                    alpha: 1.0,
                    dy: 0.0,
                },
                trail: Some((self.flight, self.flight.progress(t))),
            }],
            plane: Some(self.flight.pose(t)),
        }
    }

    /// Share of the whole install that is done, 0 to 1.
    pub fn done_share(&self) -> f32 {
        let total: f32 = Step::ALL.iter().map(|s| s.weight()).sum();
        let mut done = 0.0;
        for (s, st) in Step::ALL.iter().zip(&self.steps) {
            match st {
                StepState::Done => done += s.weight(),
                StepState::Running => done += s.weight() * self.frac,
                _ => {}
            }
        }
        (done / total).clamp(0.0, 1.0)
    }
}

#[derive(Debug, Clone, Default)]
pub enum Test {
    #[default]
    Idle,
    Running,
    Done(Result<String, Error>),
}

pub struct App {
    pub cfg: Config,
    pub c: Colors,
    pub screen: Screen,
    /// The opening film, while it plays.
    pub film: Option<Film>,
    pub now: Instant,
    pub film_start: Instant,
    pub choices: Choices,
    pub disks: Loaded<Vec<Disk>>,
    pub machine: Loaded<Machine>,
    pub tpm: Tpm,
    pub found: Loaded<Found>,
    pub wg_files: Vec<(String, String)>,
    pub hardware: Loaded<Report>,
    pub rules: Option<Rules>,
    pub rules_error: Option<Error>,
    pub host_id: String,
    pub status_bad: Option<String>,
    pub wifi_test: Test,
    pub wg_test: Test,
    pub wg_editor: text_editor::Content,
    pub signing_in: bool,
    pub sign_in_error: Option<Error>,
    pub confirm: String,
    pub install: Option<Running>,
    pub install_error: Option<Error>,
    pub power_menu: bool,
    pub action_error: Option<Error>,
    pub size: Size,
    /// Start the dry-run install as soon as the machine is read.
    auto_install: bool,
}

/// The opening film, played over the whole window before the first sheet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Film {
    Playing,
    /// Held at one moment, for review.
    Still(opening::Key),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Screen {
    Sheet(Sheet),
    Recovery(String),
}

fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
    wrap: impl Fn(T) -> Message + Send + 'static,
    fail: impl Fn(Error) -> Message + Send + 'static,
) -> Task<Message> {
    Task::perform(
        async move {
            match tokio::task::spawn_blocking(move || catch_unwind(AssertUnwindSafe(f))).await {
                Ok(Ok(v)) => Ok(v),
                Ok(Err(_)) => Err(Error::Bug("a background task stopped unexpectedly".into())),
                Err(e) => Err(Error::Bug(e.to_string())),
            }
        },
        move |r| match r {
            Ok(v) => wrap(v),
            Err(e) => fail(e),
        },
    )
}

impl App {
    pub fn new(cfg: Config) -> (Self, Task<Message>) {
        let screen = match (&cfg.crash, cfg.start) {
            (Some(what), _) => Screen::Recovery(what.clone()),
            (None, Start::Film | Start::Still(_)) => Screen::Sheet(Sheet::Operator),
            (None, Start::Sheet(s)) => Screen::Sheet(s),
            (None, Start::Install) => Screen::Sheet(Sheet::Review),
        };
        let film = match (&cfg.crash, cfg.start) {
            (None, Start::Film) => Some(Film::Playing),
            (None, Start::Still(k)) => Some(Film::Still(k)),
            _ => None,
        };
        let mut choices = Choices::default();
        let auto_install = cfg.start == Start::Install && cfg.backend.mode() != Mode::Real;
        if cfg.example || auto_install {
            example(&mut choices);
        }
        let mode = cfg.backend.mode();
        cfg.log.head(format!(
            "sketch-installer {} started{}",
            env!("CARGO_PKG_VERSION"),
            match mode {
                Mode::Real => ": real install, disks can be erased",
                Mode::DryRun => " as a dry run: no disk is touched, commands are only logged",
                Mode::Fake => " with the fake backend",
            }
        ));
        let app = Self {
            c: Colors::new(cfg.dark.unwrap_or(false)),
            screen,
            film,
            now: Instant::now(),
            film_start: Instant::now(),
            choices,
            disks: Loaded::Loading,
            machine: Loaded::Loading,
            tpm: Tpm::default(),
            found: Loaded::Loading,
            wg_files: Vec::new(),
            hardware: Loaded::Loading,
            rules: cfg.rules.clone().ok(),
            rules_error: cfg.rules.clone().err(),
            host_id: hostgen::host_id(),
            status_bad: None,
            wifi_test: Test::Idle,
            wg_test: Test::Idle,
            wg_editor: text_editor::Content::new(),
            signing_in: false,
            sign_in_error: None,
            confirm: String::new(),
            install: None,
            install_error: None,
            power_menu: false,
            action_error: None,
            size: Size::new(1440.0, 900.0),
            auto_install,
            cfg,
        };
        let task = app.probe_all(false);
        (app, task)
    }

    fn probe_all(&self, rescan: bool) -> Task<Message> {
        let s = || Arc::clone(&self.cfg.system);
        let (a, b, c, d, e, h) = (s(), s(), s(), s(), s(), s());
        Task::batch([
            blocking(
                move || h.hardware(),
                |r| Message::Probed(Probe::Hardware(r)),
                |e| Message::Probed(Probe::Hardware(Err(e))),
            ),
            blocking(
                move || a.disks(),
                |r| Message::Probed(Probe::Disks(r)),
                |e| Message::Probed(Probe::Disks(Err(e))),
            ),
            blocking(
                move || b.machine(),
                |r| Message::Probed(Probe::Machine(r)),
                |e| Message::Probed(Probe::Machine(Err(e))),
            ),
            blocking(
                move || c.tpm(),
                |t| Message::Probed(Probe::Tpm(t)),
                |_| Message::Probed(Probe::Tpm(Tpm::default())),
            ),
            blocking(
                move || d.network(rescan),
                |r| Message::Probed(Probe::Network(r)),
                |e| Message::Probed(Probe::Network(Err(e))),
            ),
            blocking(
                move || e.wireguard_files(),
                |f| Message::Probed(Probe::WgFiles(f)),
                |_| Message::Probed(Probe::WgFiles(Vec::new())),
            ),
        ])
    }

    pub fn title(&self) -> String {
        "Sketch Installer".into()
    }

    pub fn theme(&self) -> iced::Theme {
        if self.c.paper.r < 0.5 {
            iced::Theme::Dark
        } else {
            iced::Theme::Light
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            keyboard::listen().map(Message::Key),
            iced::event::listen_with(|e, _, _| match e {
                Event::Window(
                    iced::window::Event::Resized(s) | iced::window::Event::Opened { size: s, .. },
                ) => Some(Message::Resized(s)),
                _ => None,
            }),
        ];
        if self.cfg.dark.is_none() {
            subs.push(Subscription::run(sketch_draw::appearance::dark_mode).map(Message::Dark));
        }
        let animating = self.film == Some(Film::Playing)
            || self.install.as_ref().is_some_and(|r| {
                r.outcome.is_none() || r.finale.is_some_and(|(t0, _)| r.ms(self.now) - t0 < 6000.0)
            });
        if animating {
            subs.push(iced::window::frames().map(Message::Frame));
        }
        Subscription::batch(subs)
    }

    /// Every update runs inside `catch_unwind`: a bug shows the recovery
    /// sheet instead of a dead screen, and an install thread keeps running.
    pub fn update(&mut self, m: Message) -> Task<Message> {
        match catch_unwind(AssertUnwindSafe(|| self.handle(m))) {
            Ok(t) => t,
            Err(p) => {
                let what = panic_text(&*p);
                self.cfg
                    .log
                    .fail(format!("the screen stopped on an internal error: {what}"));
                // Shown now; the next start need not show it again.
                let _ = std::fs::remove_file(CRASH_FILE);
                self.screen = Screen::Recovery(what);
                Task::none()
            }
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        match catch_unwind(AssertUnwindSafe(|| self.layout())) {
            Ok(e) => e,
            Err(p) => sheets::recovery(self, &panic_text(&*p)),
        }
    }

    pub fn input(&self) -> Option<(Vec<Disk>, Machine, Found)> {
        Some((
            self.disks.get()?.clone(),
            self.machine.get()?.clone(),
            self.found.get()?.clone(),
        ))
    }

    fn handle(&mut self, m: Message) -> Task<Message> {
        let ch = &mut self.choices;
        match m {
            Message::Frame(now) => {
                self.now = now;
                self.drain();
                if self.film == Some(Film::Playing) && self.film_ms() >= opening::TOTAL {
                    self.show_installer();
                }
            }
            Message::Dark(d) => self.c = Colors::new(d),
            Message::Resized(s) => self.size = s,
            Message::Key(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Escape),
                ..
            }) => {
                if self.film.is_some() {
                    self.show_installer();
                }
                self.power_menu = false;
            }
            Message::Key(_) => {}
            Message::SkipFilm => self.show_installer(),
            Message::ReplayFilm => {
                if self.install.is_none() {
                    self.film = Some(Film::Playing);
                    self.film_start = Instant::now();
                    self.now = self.film_start;
                }
            }
            Message::Go(s) => self.go(s),
            Message::Next => {
                if let Screen::Sheet(s) = self.screen {
                    match sheets::blocker(self, s) {
                        Some(why) => self.status_bad = Some(why),
                        None => {
                            if let Some(n) = s.next() {
                                self.go(n);
                            }
                        }
                    }
                }
            }
            Message::Probed(p) => self.probed(p),
            Message::Rescan => {
                self.disks = Loaded::Loading;
                self.found = Loaded::Loading;
                return self.probe_all(true);
            }
            Message::Keyboard(i) => ch.operator.keyboard = i,
            Message::Zone(i) => ch.operator.zone = i,
            Message::Locale(i) => ch.operator.locale = i,
            Message::FullName(s) => ch.operator.set_full_name(s),
            Message::UserName(s) => {
                ch.operator.user_touched = true;
                ch.operator.user_name = s;
            }
            Message::HostName(s) => ch.operator.host_name = s,
            Message::Password(s) => ch.operator.password = Secret::new(s),
            Message::Password2(s) => ch.operator.password2 = Secret::new(s),
            Message::Root(r) => ch.operator.root = r,
            Message::ToggleDisk(id) => {
                let ok = self.disks.get().is_some_and(|d| {
                    d.iter()
                        .any(|x| x.by_id.as_deref() == Some(&id) && x.blocked().is_none())
                });
                if ok {
                    ch.storage.toggle(&id);
                }
            }
            Message::Layout(l) => {
                if l.misfit(ch.storage.picked.len()).is_none() {
                    ch.storage.layout = Some(l);
                }
            }
            Message::Esp(e) => ch.storage.esp = e,
            Message::Passphrase(s) => ch.storage.passphrase = Secret::new(s),
            Message::Passphrase2(s) => ch.storage.passphrase2 = Secret::new(s),
            Message::UsbUnlock(b) => ch.storage.usb_unlock = b && self.tpm.found.is_some(),
            Message::Kernel(k) => ch.kernel = Some(k),
            Message::Nonfree(b) => ch.nonfree = b,
            Message::PickWifi(s) => {
                let n = &mut ch.network;
                n.wifi = if n.wifi.as_deref() == Some(&s) {
                    None
                } else {
                    Some(s)
                };
                n.psk = Secret::default();
                n.wifi_tested = false;
                self.wifi_test = Test::Idle;
            }
            Message::Psk(s) => {
                ch.network.psk = Secret::new(s);
                ch.network.wifi_tested = false;
            }
            Message::ShowPsk(b) => ch.network.show_psk = b,
            Message::TestWifi => return self.test_wifi(),
            Message::WifiTested(r) => {
                self.choices.network.wifi_tested = r.is_ok();
                self.wifi_test = Test::Done(r);
            }
            Message::EapMethod(m) => {
                ch.network.eap.method = m;
                if !m.inner().contains(&ch.network.eap.inner) {
                    ch.network.eap.inner = Inner::MsChapV2;
                }
            }
            Message::EapInner(i) => ch.network.eap.inner = i,
            Message::EapIdentity(s) => ch.network.eap.identity = s,
            Message::EapPassword(s) => ch.network.eap.password = Secret::new(s),
            Message::EapDomain(s) => ch.network.eap.domain = s,
            Message::EapAnonymous(s) => ch.network.eap.anonymous = s,
            Message::Hidden(b) => ch.network.hidden.on = b,
            Message::HiddenSsid(s) => ch.network.hidden.ssid = s,
            Message::HiddenSecurity(s) => ch.network.hidden.security = s,
            Message::HiddenPsk(s) => ch.network.hidden.psk = Secret::new(s),
            Message::IpMode(m) => ch.network.wired.mode = m,
            Message::IpAddress(s) => ch.network.wired.address = s,
            Message::IpGateway(s) => ch.network.wired.gateway = s,
            Message::IpDns(s) => ch.network.wired.dns = s,
            Message::WgSource(s) => {
                let v = &mut ch.network.vpn;
                v.source = s;
                v.tested = false;
                if s != WgSource::Usb {
                    v.file = None;
                }
                self.wg_test = Test::Idle;
            }
            Message::WgFile(path) => {
                if let Some((_, text)) = self.wg_files.iter().find(|(p, _)| *p == path) {
                    ch.network.vpn.text = text.clone();
                    ch.network.vpn.file = Some(path);
                    ch.network.vpn.tested = false;
                    self.wg_editor = text_editor::Content::with_text(text);
                }
            }
            Message::WgEdit(a) => {
                self.wg_editor.perform(a);
                self.choices.network.vpn.text = self.wg_editor.text();
                self.choices.network.vpn.tested = false;
            }
            Message::WgAuto(b) => ch.network.vpn.autoconnect = b,
            Message::Kill(k) => ch.network.vpn.kill = Some(k),
            Message::TestWg => return self.test_wg(),
            Message::WgTested(r) => {
                self.choices.network.vpn.tested = r.is_ok();
                self.wg_test = Test::Done(r);
            }
            Message::Count(which, d) => {
                use sketch_installer::model::backup::{
                    MAX_DAILY, MAX_HOURLY, MAX_MONTHLY, MAX_WEEKLY,
                };
                let b = &mut ch.backup;
                let (v, max) = match which {
                    Counter::LocalHourly => (&mut b.local.hourly, MAX_HOURLY),
                    Counter::LocalDaily => (&mut b.local.daily, MAX_DAILY),
                    Counter::LocalWeekly => (&mut b.local.weekly, MAX_WEEKLY),
                    Counter::RemoteDaily => (&mut b.remote.daily, MAX_DAILY),
                    Counter::RemoteWeekly => (&mut b.remote.weekly, MAX_WEEKLY),
                    Counter::RemoteMonthly => (&mut b.remote.monthly, MAX_MONTHLY),
                };
                *v = v.saturating_add_signed(d).min(max);
            }
            Message::Target(t) => {
                ch.backup.target = t;
                ch.backup.signed_in = None;
                self.sign_in_error = None;
            }
            Message::Field(f, s) => {
                let x = &mut ch.backup.fields;
                match f {
                    FieldId::Host => x.host = s,
                    FieldId::User => x.user = s,
                    FieldId::Path => x.path = s,
                    FieldId::Endpoint => x.endpoint = s,
                    FieldId::Bucket => x.bucket = s,
                    FieldId::KeyId => x.key_id = s,
                    FieldId::Secret => x.secret = Secret::new(s),
                    FieldId::ProtonUser => x.proton_user = s,
                    FieldId::ProtonPass => x.proton_pass = Secret::new(s),
                    FieldId::Proton2fa => x.proton_2fa = s,
                }
                if f == FieldId::ProtonUser || f == FieldId::ProtonPass {
                    ch.backup.signed_in = None;
                }
            }
            Message::BackupDisk(s) => ch.backup.fields.disk = Some(s),
            Message::SignIn => return self.sign_in(),
            Message::SignedIn(r) => {
                self.signing_in = false;
                match r {
                    Ok(s) => {
                        self.choices.backup.signed_in = Some(s);
                        self.sign_in_error = None;
                    }
                    Err(e) => self.sign_in_error = Some(e),
                }
            }
            Message::SignOut => ch.backup.signed_in = None,
            Message::KeySaved(b) => ch.backup.key_saved = b,
            Message::Confirm(s) => self.confirm = s,
            Message::Install => self.start_install(),
            Message::Cancel => {
                if let Some(r) = &mut self.install
                    && !r.past_no_return
                {
                    r.cancel.store(true, Ordering::SeqCst);
                    r.cancelling = true;
                }
            }
            Message::Decide(d) => {
                if let Some(r) = &mut self.install
                    && let Some((step, _, _)) = r.failure.take()
                {
                    if let Some(s) = r.steps.get_mut(step.index()) {
                        *s = StepState::Waiting;
                    }
                    if r.decide.send(d).is_err() {
                        self.cfg.log.fail("the install thread is gone");
                    }
                }
            }
            Message::ToggleLog => {
                if let Some(r) = &mut self.install {
                    r.show_log = !r.show_log;
                }
            }
            Message::Restart | Message::Reboot => self.power("reboot"),
            Message::PowerOff => self.power("poweroff"),
            Message::Terminal => {
                if let Some((prog, args)) = self.cfg.terminal.split_first() {
                    let args: Vec<&str> = args.iter().map(String::as_str).collect();
                    let cmd = Cmd::new(Effect::Live, prog, &args);
                    self.cfg.log.line(
                        sketch_installer::log::Kind::Command,
                        format!("open terminal: {cmd}"),
                    );
                    self.action_error = self.cfg.backend.spawn(&cmd).err();
                }
            }
            Message::PowerMenu(b) => self.power_menu = b,
            Message::Recover => {
                self.screen = Screen::Sheet(Sheet::Operator);
                if self.install.as_ref().is_some_and(|r| r.outcome.is_none()) {
                    self.screen = Screen::Sheet(Sheet::Install);
                }
            }
        }
        Task::none()
    }

    pub fn film_ms(&self) -> f32 {
        self.now
            .saturating_duration_since(self.film_start)
            .as_secs_f32()
            * 1000.0
    }

    fn show_installer(&mut self) {
        self.film = None;
        if self.install.is_some() {
            self.screen = Screen::Sheet(Sheet::Install);
        } else {
            self.screen = Screen::Sheet(Sheet::Operator);
        }
    }

    fn go(&mut self, s: Sheet) {
        self.status_bad = None;
        self.power_menu = false;
        // During and after an install only the install sheet is shown.
        if self.install.is_some() {
            self.screen = Screen::Sheet(Sheet::Install);
            return;
        }
        if s == Sheet::Install {
            return;
        }
        // A later sheet can be opened only when the earlier ones are complete.
        for earlier in Sheet::ALL.iter().take(s.index()) {
            if let Some(why) = sheets::blocker(self, *earlier) {
                self.screen = Screen::Sheet(*earlier);
                self.status_bad = Some(why);
                return;
            }
        }
        self.screen = Screen::Sheet(s);
    }

    fn probed(&mut self, p: Probe) {
        match p {
            Probe::Disks(Ok(d)) => {
                self.choices.storage.retain_available(&d);
                self.disks = Loaded::Ready(d);
            }
            Probe::Disks(Err(e)) => self.disks = Loaded::Failed(e),
            Probe::Machine(Ok(m)) => self.machine = Loaded::Ready(m),
            Probe::Machine(Err(e)) => self.machine = Loaded::Failed(e),
            Probe::Tpm(t) => {
                if t.found.is_none() {
                    self.choices.storage.usb_unlock = false;
                }
                self.tpm = t;
            }
            Probe::Network(Ok(f)) => {
                if (self.cfg.example || self.auto_install) && self.choices.network.wifi.is_none() {
                    self.choices.network.wifi = f.nets.first().map(|n| n.ssid.clone());
                }
                self.found = Loaded::Ready(f);
            }
            Probe::Network(Err(e)) => self.found = Loaded::Failed(e),
            Probe::WgFiles(f) => self.wg_files = f,
            Probe::Hardware(r) => {
                self.hardware = match r {
                    Ok(r) => Loaded::Ready(r),
                    Err(e) => Loaded::Failed(e),
                };
            }
        }
        let hardware_read = !matches!(self.hardware, Loaded::Loading);
        if self.auto_install && hardware_read && self.input().is_some() {
            self.auto_install = false;
            self.confirm = "erase".into();
            self.start_install();
        }
    }

    pub fn hostgen_input<'a>(
        &'a self,
        disks: &'a [Disk],
        machine: &'a Machine,
        found: &'a Found,
    ) -> Input<'a> {
        Input {
            choices: &self.choices,
            disks,
            machine,
            found,
            host_id: &self.host_id,
            // A failed report falls back to a generic hardware.nix.
            facter: !matches!(self.hardware, Loaded::Failed(_)),
            nonfree: self
                .hw_plan()
                .is_some_and(|p| p.nonfree_on(self.choices.nonfree)),
        }
    }

    /// The rules of the hardware tables for the GPUs and NPUs of the report.
    pub fn hw_plan(&self) -> Option<hw::Plan> {
        Some(hw::plan(
            self.hardware.get()?,
            self.rules.as_ref()?,
            self.choices.nonfree,
        ))
    }

    fn test_wifi(&mut self) -> Task<Message> {
        let Some((disks, machine, found)) = self.input() else {
            return Task::none();
        };
        let input = self.hostgen_input(&disks, &machine, &found);
        let chosen = self.choices.network.chosen(&found).cloned();
        let Some(net) = chosen else {
            return Task::none();
        };
        if matches!(net.security, Security::Wpa2 | Security::Wpa3)
            && self.choices.network.psk.chars() < 8
        {
            self.wifi_test = Test::Done(Err(Error::Invalid(
                "Enter the password first (8 characters or more).".into(),
            )));
            return Task::none();
        }
        let profile = input.network_files().into_iter().find(|f| {
            f.path.ends_with(&format!(
                "/{}.nmconnection",
                sketch_installer::model::network::safe_file_name(&net.ssid)
            ))
        });
        let (Some(dev), Some(f)) = (found.wifi_dev().map(|d| d.dev.clone()), profile) else {
            return Task::none();
        };
        let Data::Secret(profile) = f.data else {
            return Task::none();
        };
        self.wifi_test = Test::Running;
        let backend = Arc::clone(&self.cfg.backend);
        blocking(
            move || {
                backend.test_wifi(&WifiTest {
                    device: dev,
                    profile,
                })
            },
            Message::WifiTested,
            |e| Message::WifiTested(Err(e)),
        )
    }

    fn test_wg(&mut self) -> Task<Message> {
        let Some((disks, machine, found)) = self.input() else {
            return Task::none();
        };
        let Some(Ok(cfg)) = self.choices.network.wireguard() else {
            self.wg_test = Test::Done(Err(Error::Invalid("Fix the config first.".into())));
            return Task::none();
        };
        if !self.choices.network.online(&found) {
            self.wg_test = Test::Done(Err(Error::Invalid(
                "No network to test over; it is saved and tried at first boot.".into(),
            )));
            return Task::none();
        }
        let input = self.hostgen_input(&disks, &machine, &found);
        let name = format!("/{}.nmconnection", self.choices.network.vpn.name());
        let Some(Data::Secret(profile)) = input
            .network_files()
            .into_iter()
            .find(|f| f.path.ends_with(&name))
            .map(|f| f.data)
        else {
            return Task::none();
        };
        self.wg_test = Test::Running;
        let backend = Arc::clone(&self.cfg.backend);
        blocking(
            move || backend.test_wireguard(&cfg, &profile),
            Message::WgTested,
            |e| Message::WgTested(Err(e)),
        )
    }

    fn sign_in(&mut self) -> Task<Message> {
        let b = &self.choices.backup;
        let target = b.target;
        let proton = (target == Target::Proton).then(|| {
            (
                b.fields.proton_user.trim().to_string(),
                b.fields.proton_pass.clone(),
                b.fields.proton_2fa.trim().to_string(),
            )
        });
        self.signing_in = true;
        self.sign_in_error = None;
        let backend = Arc::clone(&self.cfg.backend);
        blocking(
            move || {
                backend.sign_in(
                    target,
                    proton.as_ref().map(|(u, p, c)| (u.as_str(), p, c.as_str())),
                )
            },
            Message::SignedIn,
            |e| Message::SignedIn(Err(e)),
        )
    }

    fn power(&mut self, what: &str) {
        let running = self
            .install
            .as_ref()
            .is_some_and(|r| r.past_no_return && r.outcome.is_none() && r.failure.is_none());
        if running {
            self.action_error = Some(Error::Invalid(
                "The install is writing the disks; wait for it to finish.".into(),
            ));
            return;
        }
        let cmd = Cmd::new(Effect::Live, "systemctl", &[what]);
        self.cfg
            .log
            .line(sketch_installer::log::Kind::Command, cmd.to_string());
        match self.cfg.backend.mode() {
            Mode::Real => self.action_error = self.cfg.backend.spawn(&cmd).err(),
            _ => {
                self.action_error = Some(Error::Invalid(format!(
                    "Dry run: the machine would {what} now."
                )))
            }
        }
        self.power_menu = false;
    }

    fn start_install(&mut self) {
        if self.install.is_some() || self.confirm.trim().to_lowercase() != "erase" {
            return;
        }
        let Some((disks, machine, found)) = self.input() else {
            return;
        };
        let input = self.hostgen_input(&disks, &machine, &found);
        let job = match Job::new(&input, &self.tpm) {
            Ok(j) => j,
            Err(e) => {
                self.install_error = Some(e);
                return;
            }
        };
        self.install_error = None;
        let (tx, rx) = channel::<Progress>();
        let (dtx, drx) = channel::<Decision>();
        let cancel = Arc::new(AtomicBool::new(false));
        let backend = Arc::clone(&self.cfg.backend);
        let system = Arc::clone(&self.cfg.system);
        let log = self.cfg.log.clone();
        let settings = self.cfg.settings.clone();
        let thread_job = job.clone();
        let thread_cancel = Arc::clone(&cancel);
        let spawned = std::thread::Builder::new()
            .name("install".into())
            .spawn(move || {
                let mut inst = Installer::new(&*backend, &log, &*system, &thread_job, &settings);
                let mut emit = |e| {
                    let _ = tx.send(Progress::Event(e));
                };
                // Without an answer (the screen is gone), start over: never go on blindly.
                let mut decide = |_: Step, _: &Error| drx.recv().unwrap_or(Decision::StartOver);
                let outcome = install::drive(&mut inst, &thread_cancel, &mut emit, &mut decide);
                let _ = tx.send(Progress::End(outcome));
            });
        if let Err(e) = spawned {
            self.install_error = Some(Error::Bug(format!("the install could not start: {e}")));
            return;
        }
        let g = film::scene(0).guide;
        let now = Instant::now();
        self.install = Some(Running {
            job,
            start: now,
            rx,
            decide: dtx,
            cancel,
            steps: vec![StepState::Waiting; Step::ALL.len()],
            current: None,
            frac: 0.0,
            past_no_return: false,
            failure: None,
            outcome: None,
            show_log: true,
            cancelling: false,
            scene: 0,
            scene_t0: 0.0,
            flight: Flight::new(
                0.0,
                1400.0,
                Pose {
                    x: 500.0,
                    y: 262.0,
                    a: 0.0,
                    s: 1.0,
                },
                (g.0, g.1, 1.0),
                0.22,
                None,
            ),
            finale: None,
        });
        self.now = now;
        self.screen = Screen::Sheet(Sheet::Install);
    }

    /// Takes what the install thread reported since the last frame.
    fn drain(&mut self) {
        let now = self.now;
        let Some(r) = &mut self.install else { return };
        loop {
            match r.rx.try_recv() {
                Ok(Progress::Event(e)) => match e {
                    install::Event::Started(s) => {
                        if let Some(st) = r.steps.get_mut(s.index()) {
                            *st = StepState::Running;
                        }
                        r.current = Some(s);
                        r.frac = 0.0;
                        let scene = s.index() * film::SCENES.len() / Step::ALL.len();
                        if scene != r.scene {
                            let t = r.ms(now);
                            let from = r.flight.pose(t);
                            let g = film::scene(scene).guide;
                            let arc = if scene % 2 == 1 { -0.22 } else { 0.22 };
                            r.flight = Flight::new(t, 1400.0, from, (g.0, g.1, 1.0), arc, None);
                            r.scene = scene;
                            r.scene_t0 = t;
                        }
                    }
                    install::Event::Progress(_, f) => r.frac = f,
                    install::Event::Done(s) => {
                        if let Some(st) = r.steps.get_mut(s.index()) {
                            *st = StepState::Done;
                        }
                    }
                    install::Event::PastNoReturn => r.past_no_return = true,
                    install::Event::Failed {
                        step,
                        error,
                        saved_log,
                    } => {
                        if let Some(st) = r.steps.get_mut(step.index()) {
                            *st = StepState::Failed;
                        }
                        r.failure = Some((step, error, saved_log));
                    }
                },
                Ok(Progress::End(o)) => {
                    if o == Outcome::Installed {
                        let t = r.ms(now);
                        r.finale = Some((t, r.flight.pose(t)));
                        r.outcome = Some(o);
                    } else {
                        // Cancelled or started over: back to the review, disks as the screen says.
                        self.install = None;
                        self.confirm.clear();
                        self.screen = Screen::Sheet(Sheet::Review);
                        self.status_bad = Some(match o {
                            Outcome::Cancelled => {
                                "Cancelled. Nothing was written to the disks.".into()
                            }
                            _ => "Started over. Check the sheets, then install again.".into(),
                        });
                        return;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if r.outcome.is_none() && r.failure.is_none() {
                        r.failure = Some((
                            r.current.unwrap_or(Step::ReadDisks),
                            Error::Bug("the install thread stopped".into()),
                            None,
                        ));
                    }
                    break;
                }
            }
        }
    }

    /// The whole screen: the opening film while it plays, else the sheets.
    fn layout(&self) -> Element<'_, Message> {
        let Some(f) = self.film else {
            return self.sheets();
        };
        let t = match f {
            Film::Playing => self.film_ms(),
            Film::Still(k) => k.ms(),
        };
        let canvas = canvas(opening::Film { t, ink: self.c.pen })
            .width(Length::Fill)
            .height(Length::Fill);
        if t >= opening::HAND {
            // At the end the film is wiped away from over the first sheet.
            return stack![self.sheets(), canvas].into();
        }
        // No sheet frame while the film plays: only the film and a way out.
        let skip = container(style::btn(
            &self.c,
            "Skip film",
            style::Kind::Plain,
            Some(Message::SkipFilm),
        ))
        .align_right(Length::Fill)
        .align_bottom(Length::Fill)
        .padding(Padding::from([18, 22]));
        let paper = self.c.paper;
        container(stack![canvas, skip])
            .style(move |_| container::Style {
                background: Some(paper.into()),
                ..Default::default()
            })
            .into()
    }

    /// The sheet behind, the rail and the current view in front.
    fn sheets(&self) -> Element<'_, Message> {
        let block = sheets::block(self);
        let back = canvas(frame::Sheet { c: self.c, block })
            .width(Length::Fill)
            .height(Length::Fill);
        let main = sheets::main(self);
        let main = if self.power_menu {
            stack![main, sheets::power_menu(self)].into()
        } else {
            main
        };
        let front = container(column![
            iced::widget::row![
                container(sheets::rail(self))
                    .width(RAIL)
                    .height(Length::Fill)
                    .padding(Padding::from([10, 10])),
                container(main)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .padding(Padding {
                        top: 22.0,
                        right: 30.0,
                        bottom: 14.0,
                        left: 40.0
                    }),
            ]
            .height(Length::Fill),
            Space::new().height(BOTTOM),
        ])
        .padding(Padding {
            top: PAD_Y + ZONE,
            bottom: PAD_Y + ZONE,
            left: PAD_X + ZONE,
            right: PAD_X + ZONE,
        });
        let paper = self.c.paper;
        container(stack![back, front])
            .style(move |_| container::Style {
                background: Some(paper.into()),
                ..Default::default()
            })
            .into()
    }
}

pub fn panic_text(p: &(dyn std::any::Any + Send)) -> String {
    p.downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| p.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown error".into())
}

/// Example values, as in the design review, so the later sheets can be
/// looked at without typing.
fn example(c: &mut Choices) {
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
    c.network.psk = Secret::new("atelier-wifi-2026");
}

/// The measures of an icon button. The rail uses the compact one when the
/// screen is too short for a column of full tiles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    icon: f32,
    label: f32,
    gap: f32,
    top: f32,
    bottom: f32,
}

impl Tile {
    pub const FULL: Tile = Tile {
        icon: 30.0,
        label: 13.0,
        gap: 4.0,
        top: 10.0,
        bottom: 7.0,
    };
    pub const COMPACT: Tile = Tile {
        icon: 22.0,
        label: 11.0,
        gap: 2.0,
        top: 6.0,
        bottom: 4.0,
    };

    /// The height of the tile: the label's line is 1.3 times its size,
    /// rounded up so that the sum never comes out short.
    pub fn height(&self) -> f32 {
        (self.top + self.icon + self.gap + self.label * 1.3 + self.bottom).ceil() + 1.0
    }
}

/// A tile of the rail: an icon over a label, with the measures of `tile`.
pub fn tile_button<'a>(
    c: &Colors,
    tile: Tile,
    icon: &'static str,
    label: &str,
    on: bool,
    enabled: bool,
    msg: Option<Message>,
) -> Element<'a, Message> {
    let col = *c;
    let color = if on {
        col.hi
    } else if enabled {
        col.ink2
    } else {
        Colors::tint(col.ink2, 0.45)
    };
    let body = column![
        canvas(frame::Icon {
            name: icon,
            color,
            c: col
        })
        .width(tile.icon)
        .height(tile.icon),
        text(label.to_string())
            .size(tile.label)
            .font(LETTER)
            .color(color),
    ]
    .spacing(tile.gap)
    .align_x(iced::Alignment::Center);
    button(container(body).center_x(Length::Fill))
        .width(Length::Fill)
        .padding(Padding {
            top: tile.top,
            bottom: tile.bottom,
            left: 4.0,
            right: 4.0,
        })
        .on_press_maybe(msg)
        .style(move |_, status| iced::widget::button::Style {
            background: matches!(status, iced::widget::button::Status::Hovered)
                .then(|| col.fill.into()),
            text_color: color,
            border: iced::Border {
                color: if on {
                    col.hi
                } else {
                    Colors::tint(col.ink, 0.35)
                },
                width: style::LINE,
                radius: 0.0.into(),
            },
            ..Default::default()
        })
        .into()
}

pub fn mono<'a>(s: impl Into<String>, size: f32, color: iced::Color) -> Element<'a, Message> {
    text(s.into()).size(size).font(FIG).color(color).into()
}
