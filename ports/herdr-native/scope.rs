use super::{native, observation};
use minik_abi as abi;
use std::collections::HashSet;
use std::io;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub struct Identity {
    pub pid: u32,
    pub birth_ms: u64,
}

struct Observed {
    identity: Identity,
    parent: u32,
    scoped: bool,
    runtime: bool,
}

pub fn members(tokens: &[String]) -> io::Result<Vec<Identity>> {
    if tokens.is_empty() {
        return Ok(Vec::new());
    }
    let oldest = tokens
        .iter()
        .map(|token| {
            token
                .split_once('-')
                .and_then(|(stamp, _)| stamp.parse::<u64>().ok())
        })
        .min()
        .flatten()
        .unwrap_or(0);
    let mut info = abi::ProcessSnapshot::default();
    let mut live = Vec::new();
    let mut index = 0;
    while observation::snapshot_index(index, &mut info)? {
        index += 1;
        let pid = u32::try_from(info.pid)
            .map_err(|_| io::Error::other("native scope PID exceeds protocol"))?;
        if pid == std::process::id() {
            continue;
        }
        let eligible = info.birth_ms >= oldest;
        live.push(Observed {
            identity: Identity {
                pid,
                birth_ms: info.birth_ms,
            },
            parent: u32::try_from(info.parent)
                .map_err(|_| io::Error::other("native parent exceeds protocol"))?,
            runtime: eligible && info.environment.get("HC_RUNTIME") == Some("1"),
            scoped: eligible
                && info
                    .environment
                    .get("HC_SCOPE")
                    .is_some_and(|value| tokens.iter().any(|token| token == value)),
        });
    }
    let mut protected: HashSet<u32> = live
        .iter()
        .filter(|process| process.scoped && process.runtime)
        .map(|process| process.identity.pid)
        .collect();
    loop {
        let before = protected.len();
        let children: Vec<u32> = live
            .iter()
            .filter(|process| protected.contains(&process.parent))
            .map(|process| process.identity.pid)
            .collect();
        protected.extend(children);
        if protected.len() == before {
            break;
        }
    }
    let mut selected: HashSet<u32> = live
        .iter()
        .filter(|process| {
            process.scoped && !process.runtime && !protected.contains(&process.identity.pid)
        })
        .map(|process| process.identity.pid)
        .collect();
    loop {
        let before = selected.len();
        let children: Vec<u32> = live
            .iter()
            .filter(|process| {
                !process.runtime
                    && !protected.contains(&process.identity.pid)
                    && selected.contains(&process.parent)
            })
            .map(|process| process.identity.pid)
            .collect();
        selected.extend(children);
        if selected.len() == before {
            return Ok(live
                .into_iter()
                .filter(|process| selected.contains(&process.identity.pid))
                .map(|process| process.identity)
                .collect());
        }
    }
}

pub fn sweep(tokens: &[String]) -> io::Result<()> {
    if tokens.is_empty() {
        return Ok(());
    }
    let mut info = abi::ProcessSnapshot::default();
    for (signal, wait) in [
        (abi::SIGNAL_HUP, 500),
        (abi::SIGNAL_TERM, 500),
        (abi::SIGNAL_KILL, 2000),
    ] {
        let mut targets = members(tokens)?;
        if signal == abi::SIGNAL_HUP && targets.is_empty() {
            std::thread::sleep(Duration::from_millis(50));
            targets = members(tokens)?;
        }
        if targets.is_empty() {
            return Ok(());
        }
        for target in targets {
            match observation::snapshot_pid(target.pid, &mut info) {
                Err(error) if error.raw_os_error() == Some(abi::NO_PROCESS as i32) => continue,
                other => other?,
            }
            if info.birth_ms != target.birth_ms || info.environment.get("HC_RUNTIME") == Some("1") {
                continue;
            }
            if let Err(error) = native::call(abi::PROCESS_SIGNAL, u64::from(target.pid), signal, 0)
                && error.raw_os_error() != Some(abi::NO_PROCESS as i32)
            {
                return Err(error);
            }
        }
        let deadline = Instant::now() + Duration::from_millis(wait);
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(25));
            if members(tokens)?.is_empty() {
                return Ok(());
            }
        }
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "native scoped processes survived cleanup",
    ))
}
