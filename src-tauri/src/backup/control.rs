//! Pause, cancel and progress reporting for backup and verify.

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;

const EMIT_EVERY: Duration = Duration::from_millis(100);
const PAUSE_POLL: Duration = Duration::from_millis(100);

/// Message that marks an I/O error caused by the user cancelling.
pub const CANCELLED: &str = "cancelled by the user";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Preparing,
    Writing,
    Verifying,
}

/// Progress message sent to the UI.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupProgress {
    pub phase: Phase,
    pub files_done: u64,
    pub files_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub current: String,
}

pub struct Control<'a> {
    cancel: &'a AtomicBool,
    pause: &'a AtomicBool,
}

impl<'a> Control<'a> {
    pub fn new(cancel: &'a AtomicBool, pause: &'a AtomicBool) -> Self {
        Self { cancel, pause }
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Waits while paused. Returns an error once the user cancels.
    pub fn wait(&self) -> io::Result<()> {
        loop {
            if self.cancelled() {
                return Err(io::Error::other(CANCELLED));
            }
            if !self.pause.load(Ordering::Relaxed) {
                return Ok(());
            }
            std::thread::sleep(PAUSE_POLL);
        }
    }
}

pub type Emit<'a> = &'a mut dyn FnMut(&BackupProgress);

/// Counts work done and sends throttled progress messages.
pub struct Tracker<'a> {
    emit: Emit<'a>,
    pub state: BackupProgress,
    last: Instant,
}

impl<'a> Tracker<'a> {
    pub fn new(emit: Emit<'a>, phase: Phase, files_total: u64, bytes_total: u64) -> Self {
        Self {
            emit,
            state: BackupProgress {
                phase,
                files_done: 0,
                files_total,
                bytes_done: 0,
                bytes_total,
                current: String::new(),
            },
            last: Instant::now(),
        }
    }

    pub fn start(&mut self, phase: Phase, files_total: u64, bytes_total: u64) {
        self.state = BackupProgress {
            phase,
            files_done: 0,
            files_total,
            bytes_done: 0,
            bytes_total,
            current: String::new(),
        };
        self.send();
    }

    pub fn at(&mut self, path: &Path) {
        if self.last.elapsed() >= EMIT_EVERY {
            self.state.current = path.display().to_string();
            self.send();
        }
    }

    pub fn current(&mut self, text: &str) {
        self.state.current = text.to_string();
        if self.last.elapsed() >= EMIT_EVERY {
            self.send();
        }
    }

    pub fn bytes(&mut self, n: u64) {
        self.state.bytes_done += n;
        if self.last.elapsed() >= EMIT_EVERY {
            self.send();
        }
    }

    pub fn set_bytes(&mut self, n: u64) {
        self.state.bytes_done = n;
        if self.last.elapsed() >= EMIT_EVERY {
            self.send();
        }
    }

    pub fn file_done(&mut self) {
        self.state.files_done += 1;
    }

    pub fn send(&mut self) {
        (self.emit)(&self.state);
        self.last = Instant::now();
    }
}
