// Copyright (c) 2026 Nikki James Pack
// SPDX-License-Identifier: MIT

use super::*;

struct FakeProcess {
    stopped: bool,
    outcomes: std::collections::VecDeque<std::io::Result<Option<ExitStatus>>>,
}

impl Process for FakeProcess {
    fn poll(&mut self) -> std::io::Result<Option<ExitStatus>> {
        self.outcomes.pop_front().unwrap()
    }
    fn stop(&mut self) {
        self.stopped = true;
    }
}

#[test]
fn monitor_failure_stops_the_process() {
    let mut process = FakeProcess {
        stopped: false,
        outcomes: [Err(std::io::Error::other("simulated monitor failure"))].into(),
    };
    let error = wait(&mut process, Duration::from_secs(1)).unwrap_err();
    assert!(process.stopped);
    assert!(format!("{error:#}").contains("simulated monitor failure"));
}

#[cfg(unix)]
#[test]
fn monitor_handles_pending_success_exit_failure_and_timeout() {
    use std::os::unix::process::ExitStatusExt;
    let mut process = FakeProcess {
        stopped: false,
        outcomes: [Ok(None), Ok(Some(ExitStatus::from_raw(0)))].into(),
    };
    wait(&mut process, Duration::from_secs(1)).unwrap();
    assert!(!process.stopped);
    let mut process = FakeProcess {
        stopped: false,
        outcomes: [Ok(Some(ExitStatus::from_raw(256)))].into(),
    };
    assert!(
        wait(&mut process, Duration::from_secs(1))
            .unwrap_err()
            .to_string()
            .contains("process failed")
    );
    assert!(!process.stopped);
    let mut process = FakeProcess {
        stopped: false,
        outcomes: [Ok(None)].into(),
    };
    assert!(
        wait(&mut process, Duration::ZERO)
            .unwrap_err()
            .to_string()
            .contains("timeout")
    );
    assert!(process.stopped);
}
