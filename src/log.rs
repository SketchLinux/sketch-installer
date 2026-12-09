//! The install log: every command, its exit code and its output, written to
//! a file as it happens and kept in memory for the screen.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

/// Lines kept in memory for the screen; the file keeps all of them.
const KEEP: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A heading: a step starts or ends.
    Head,
    /// A command line.
    Command,
    /// Output of a command, or a plain note.
    Text,
    /// A failure.
    Fail,
}

#[derive(Debug, Clone)]
pub struct Line {
    pub secs: f32,
    pub kind: Kind,
    pub text: String,
}

struct Inner {
    file: Option<File>,
    /// Why the file could not be written, if it could not.
    file_error: Option<String>,
    lines: Vec<Line>,
    /// Counts every line ever logged, so readers can tell what is new.
    count: usize,
}

#[derive(Clone)]
pub struct Logger {
    path: PathBuf,
    start: Instant,
    inner: Arc<Mutex<Inner>>,
}

impl Logger {
    /// Opens (appends to) the log file. A log that cannot be opened is not
    /// fatal: lines stay in memory and the screen says where the file failed.
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let opened = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| OpenOptions::new().create(true).append(true).open(&path));
        let (file, file_error) = match opened {
            Ok(f) => (Some(f), None),
            Err(e) => (None, Some(e.to_string())),
        };
        Self {
            path,
            start: Instant::now(),
            inner: Arc::new(Mutex::new(Inner {
                file,
                file_error,
                lines: Vec::new(),
                count: 0,
            })),
        }
    }

    /// A log that keeps lines in memory only (for tests).
    pub fn memory() -> Self {
        Self {
            path: PathBuf::new(),
            start: Instant::now(),
            inner: Arc::new(Mutex::new(Inner {
                file: None,
                file_error: None,
                lines: Vec::new(),
                count: 0,
            })),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A panic while the lock was held leaves the lines usable; keep logging.
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn line(&self, kind: Kind, text: impl Into<String>) {
        let text = text.into();
        let secs = self.start.elapsed().as_secs_f32();
        let mut g = self.lock();
        if let Some(f) = g.file.as_mut() {
            let mark = match kind {
                Kind::Head => "== ",
                Kind::Command => "$ ",
                Kind::Fail => "!! ",
                Kind::Text => "",
            };
            let written = writeln!(f, "[{secs:8.1}] {mark}{text}").and_then(|()| f.flush());
            if let Err(e) = written {
                g.file_error = Some(e.to_string());
                g.file = None;
            }
        }
        g.lines.push(Line { secs, kind, text });
        g.count += 1;
        if g.lines.len() > KEEP {
            let extra = g.lines.len() - KEEP;
            g.lines.drain(..extra);
        }
    }

    pub fn head(&self, text: impl Into<String>) {
        self.line(Kind::Head, text);
    }

    pub fn text(&self, text: impl Into<String>) {
        self.line(Kind::Text, text);
    }

    pub fn fail(&self, text: impl Into<String>) {
        self.line(Kind::Fail, text);
    }

    /// The last `n` lines, and how many lines were ever logged.
    pub fn tail(&self, n: usize) -> (Vec<Line>, usize) {
        let g = self.lock();
        let start = g.lines.len().saturating_sub(n);
        (g.lines.get(start..).unwrap_or_default().to_vec(), g.count)
    }

    pub fn file_error(&self) -> Option<String> {
        self.lock().file_error.clone()
    }

    /// The whole log file, or the lines in memory when there is no file.
    pub fn contents(&self) -> Vec<u8> {
        if let Ok(bytes) = std::fs::read(&self.path) {
            return bytes;
        }
        let g = self.lock();
        let mut out = String::new();
        for l in &g.lines {
            out.push_str(&format!("[{:8.1}] {}\n", l.secs, l.text));
        }
        out.into_bytes()
    }
}
