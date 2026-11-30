// Copyright (c) 2026 Nikki James Pack
// SPDX-License-Identifier: MIT

//! Supervising an external program with a time limit.
use anyhow::{Context, Result, bail, ensure};
use std::{
    io,
    process::{Child, ExitStatus},
    thread,
    time::{Duration, Instant},
};

const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// A running process. Abstracted so [`wait`] can be tested without real
/// processes.
pub(crate) trait Process {
    /// Return the exit status if the process has finished, without blocking.
    fn poll(&mut self) -> io::Result<Option<ExitStatus>>;
    /// Kill the process and reap it, ignoring errors.
    fn stop(&mut self);
}

impl Process for Child {
    fn poll(&mut self) -> io::Result<Option<ExitStatus>> {
        self.try_wait()
    }

    fn stop(&mut self) {
        let _ = self.kill();
        let _ = self.wait();
    }
}

/// Wait for `process` to exit successfully.
///
/// The process is stopped if it is still running after `timeout`, or if its
/// status can no longer be read. An unsuccessful exit status is an error.
pub(crate) fn wait(process: &mut impl Process, timeout: Duration) -> Result<()> {
    let start = Instant::now();
    loop {
        match process.poll() {
            Ok(Some(status)) => {
                ensure!(status.success(), "process failed ({status})");
                return Ok(());
            }
            Ok(None) => {}
            Err(error) => {
                process.stop();
                return Err(error).context("cannot monitor process");
            }
        }
        if start.elapsed() >= timeout {
            process.stop();
            bail!("process exceeded timeout of {}s", timeout.as_secs());
        }
        thread::sleep(POLL_INTERVAL);
    }
}

#[cfg(test)]
#[path = "../tests/unit/process.rs"]
mod tests;
