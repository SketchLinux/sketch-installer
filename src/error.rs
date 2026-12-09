//! Every failure the installer can meet, with what happened and what to do.

/// The last lines of a command's output that go into an error message.
const TAIL_LINES: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// A program ran and reported a failure.
    #[error("{program} stopped with exit code {code}")]
    Command {
        program: String,
        code: i32,
        output: String,
    },
    /// A program was stopped by a signal before it finished.
    #[error("{program} was stopped before it finished")]
    Killed { program: String, output: String },
    /// A program could not be started at all.
    #[error("could not start {program}: {message}")]
    Spawn { program: String, message: String },
    /// Reading or writing a file failed.
    #[error("{path}: {message}")]
    Io { path: String, message: String },
    /// A chosen disk is gone, or its size or name changed.
    #[error("{0}")]
    DisksChanged(String),
    /// A chosen disk is mounted, holds swap, belongs to an open pool, or is
    /// the installer's own stick.
    #[error("{0}")]
    DiskInUse(String),
    /// A step ran, but the check after it found a different result.
    #[error("{0}")]
    Check(String),
    /// The choices on the sheets do not hold (this is checked again before
    /// anything is written).
    #[error("{0}")]
    Invalid(String),
    /// The installer could not read this machine.
    #[error("{0}")]
    Probe(String),
    /// The installer itself failed; the log has the details.
    #[error("the installer stopped on an internal error: {0}")]
    Bug(String),
}

impl Error {
    pub fn io(path: impl AsRef<std::path::Path>, e: &std::io::Error) -> Self {
        Self::Io {
            path: path.as_ref().display().to_string(),
            message: e.to_string(),
        }
    }

    /// What the operator can do about it.
    pub fn advice(&self) -> &'static str {
        match self {
            Self::Command { .. } | Self::Killed { .. } => {
                "Read the last lines of the log below. If the cause is clear (for example a disk that \
                 was removed), correct it and retry this step."
            }
            Self::Spawn { .. } => {
                "A program the installer needs is missing from this stick. Use a stick made from a \
                 complete Sketch image."
            }
            Self::Io { .. } => {
                "Check that the disk is still connected and has space, then retry this step."
            }
            Self::DisksChanged(_) => {
                "Go back to sheet 2 and choose the disks again: the installer only erases disks that \
                 are exactly the ones you checked."
            }
            Self::DiskInUse(_) => {
                "Unmount the disk, switch off its swap or export its pool in the terminal, or choose \
                 another disk on sheet 2."
            }
            Self::Check(_) => {
                "The step did not give the expected result. Retry this step; if it fails again, \
                 start over."
            }
            Self::Invalid(_) => "Go back to the marked sheet and correct the value.",
            Self::Probe(_) => {
                "Retry. If the machine cannot be read, open the terminal and check that the disks \
                 and the network devices are found."
            }
            Self::Bug(_) => {
                "Save the log (it is copied to the stick) and start over. Please report the problem \
                 with the log."
            }
        }
    }

    /// The last lines of program output, if the error has any.
    pub fn output_tail(&self) -> Option<String> {
        match self {
            Self::Command { output, .. } | Self::Killed { output, .. } => {
                let lines: Vec<&str> = output.lines().collect();
                let start = lines.len().saturating_sub(TAIL_LINES);
                Some(lines.get(start..).unwrap_or_default().join("\n"))
            }
            _ => None,
        }
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
