//! Raise the process soft limit on open file descriptors at startup.
//!
//! macOS starts GUI applications from launchd with a soft RLIMIT_NOFILE of
//! 256. A multi-account wx serve keeps a few hundred SQLite descriptors, so
//! the default limit ends in EMFILE ("Too many open files"). Call
//! raise_nofile_limit early in main, before descriptors are opened and
//! before child processes such as wx serve are spawned, so they inherit it.

/// Soft limit this process aims for.
pub const DESIRED_NOFILE: u64 = 65_536;

/// Outcome of raise_nofile_limit, for logging or tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NofileLimit {
    /// Soft limit before the call.
    pub before: u64,
    /// Soft limit after the call.
    pub after: u64,
}

/// Raise the soft RLIMIT_NOFILE toward DESIRED_NOFILE.
///
/// Never lowers an existing limit and never fails the caller: when the limit
/// cannot be raised, the process keeps the inherited one. Returns None on
/// platforms without setrlimit or when the limit could not be read.
pub fn raise_nofile_limit() -> Option<NofileLimit> {
    #[cfg(unix)]
    {
        unix::raise()
    }
    #[cfg(not(unix))]
    {
        None
    }
}

#[cfg(unix)]
#[allow(clippy::unnecessary_cast)] // rlim_t is not u64 on every Unix target.
mod unix {
    use super::{NofileLimit, DESIRED_NOFILE};

    /// Fallback soft limits tried in order when the preferred target is rejected.
    const FALLBACKS: [u64; 4] = [32_768, 16_384, 10_240, 4_096];

    fn get() -> Option<libc::rlimit> {
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: limit is a valid, writable rlimit.
        (unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } == 0).then_some(limit)
    }

    fn set_soft(current: &libc::rlimit, soft: libc::rlim_t) -> bool {
        let next = libc::rlimit {
            rlim_cur: soft,
            rlim_max: current.rlim_max,
        };
        // SAFETY: next is a valid rlimit; the kernel validates the values.
        unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &next) == 0 }
    }

    /// Highest soft limit the kernel is expected to accept, or None if unknown.
    #[cfg(target_os = "macos")]
    fn system_cap() -> Option<u64> {
        let mut value: libc::c_int = 0;
        let mut size = std::mem::size_of::<libc::c_int>();
        // SAFETY: the output buffer and its size match a c_int sysctl.
        let rc = unsafe {
            libc::sysctlbyname(
                c"kern.maxfilesperproc".as_ptr(),
                (&mut value as *mut libc::c_int).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        (rc == 0 && value > 0).then_some(value as u64)
    }

    #[cfg(not(target_os = "macos"))]
    fn system_cap() -> Option<u64> {
        None
    }

    fn candidates(current: &libc::rlimit) -> Vec<u64> {
        let hard = if current.rlim_max == libc::RLIM_INFINITY {
            u64::MAX
        } else {
            current.rlim_max as u64
        };
        let mut list = vec![DESIRED_NOFILE];
        // macOS reports an infinite hard limit but still caps each process at
        // kern.maxfilesperproc; older releases reject larger values with EINVAL.
        if let Some(cap) = system_cap() {
            list.push(cap);
        }
        list.extend(FALLBACKS);
        let before = current.rlim_cur as u64;
        // Keep the preference order: DESIRED_NOFILE first, then the system cap,
        // then the smaller fallbacks.
        let mut out: Vec<u64> = Vec::new();
        for value in list.into_iter().map(|value| value.min(hard)) {
            if value > before && !out.contains(&value) {
                out.push(value);
            }
        }
        out
    }

    pub(super) fn raise() -> Option<NofileLimit> {
        let current = get()?;
        let before = current.rlim_cur as u64;
        if before < DESIRED_NOFILE && current.rlim_cur != libc::RLIM_INFINITY {
            for target in candidates(&current) {
                if set_soft(&current, target as libc::rlim_t) {
                    break;
                }
            }
        }
        let after = get().map_or(before, |limit| limit.rlim_cur as u64);
        Some(NofileLimit { before, after })
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::process::Command;

    const CHILD: &str = "AW23_NOFILE_CHILD";

    fn soft() -> libc::rlim_t {
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: limit is a valid, writable rlimit.
        assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) }, 0);
        limit.rlim_cur
    }

    fn set_soft(value: libc::rlim_t) -> bool {
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: limit is a valid, writable rlimit.
        assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) }, 0);
        limit.rlim_cur = value;
        // SAFETY: limit is a valid rlimit.
        unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) == 0 }
    }

    /// Runs body in a fresh copy of this test binary so the lowered limit
    /// does not leak into other tests running in parallel.
    fn in_child(name: &str, body: impl FnOnce()) {
        if std::env::var(CHILD).as_deref() == Ok(name) {
            body();
            return;
        }
        let exe = std::env::current_exe().unwrap();
        let output = Command::new(exe)
            .args(["--exact", &format!("nofile::tests::{name}"), "--nocapture"])
            .env(CHILD, name)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "child {name} failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
    }

    #[test]
    fn raises_soft_limit_from_launchd_default() {
        in_child("raises_soft_limit_from_launchd_default", || {
            if !set_soft(256) {
                eprintln!("skipped: cannot lower soft limit to 256");
                return;
            }
            assert_eq!(soft(), 256);
            let result = raise_nofile_limit().expect("limit readable");
            eprintln!("nofile soft limit {} -> {}", result.before, result.after);
            assert!(result.after >= 10_240, "soft limit only {}", result.after);
            assert_eq!(soft() as u64, result.after);
        });
    }

    #[test]
    fn never_lowers_a_higher_soft_limit() {
        in_child("never_lowers_a_higher_soft_limit", || {
            let _ = raise_nofile_limit();
            let high = soft();
            if high <= 4_096 {
                eprintln!("skipped: soft limit {high} is not above the fallbacks");
                return;
            }
            let result = raise_nofile_limit().expect("limit readable");
            assert_eq!(result.after as libc::rlim_t, high);
            assert_eq!(soft(), high);
        });
    }
}
