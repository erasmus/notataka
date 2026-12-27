//! Signals to the programs Notataka runs for a ramble (`pw-record`, `voxtype`).
//! Both stop on SIGINT: it is what makes `pw-record` finish its WAV.

use std::io;

/// For `pre_exec`: if Notataka dies, the kernel sends the child SIGINT, so it is
/// not orphaned. Used with `process_group(0)`, which keeps a Ctrl+C meant for
/// Notataka away from the child while Notataka is alive.
pub(crate) fn stop_with_parent() -> io::Result<()> {
    // An ignored SIGINT survives exec, so a notataka started under nohup or as a
    // background job would hand the child a stop signal it never sees.
    // SAFETY: restoring a signal's default action has no preconditions and is
    // async-signal-safe, as `pre_exec` requires.
    unsafe {
        libc::signal(libc::SIGINT, libc::SIG_DFL);
    }
    #[cfg(target_os = "linux")]
    {
        // SAFETY: PR_SET_PDEATHSIG takes a signal number and touches no memory.
        let rc = unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGINT as libc::c_ulong) };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// SIGINT to the process group `pid` leads, or to `pid` alone when it leads
/// none. One that has already ended is no error.
pub(crate) fn interrupt(pid: u32) -> io::Result<()> {
    let pid = pid as libc::pid_t;
    // SAFETY: `kill` only takes numbers.
    if unsafe { libc::kill(-pid, libc::SIGINT) } == 0 {
        return Ok(());
    }
    let err = io::Error::last_os_error();
    if err.raw_os_error() != Some(libc::ESRCH) {
        return Err(err);
    }
    // SAFETY: as above.
    if unsafe { libc::kill(pid, libc::SIGINT) } == 0 {
        return Ok(());
    }
    let err = io::Error::last_os_error();
    match err.raw_os_error() {
        Some(libc::ESRCH) => Ok(()),
        _ => Err(err),
    }
}

/// The signal set by `stop_with_parent` on this thread.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn parent_death_signal() -> io::Result<Option<i32>> {
    let mut sig: libc::c_int = 0;
    // SAFETY: PR_GET_PDEATHSIG writes one int, which `sig` is.
    let rc = unsafe { libc::prctl(libc::PR_GET_PDEATHSIG, &mut sig as *mut libc::c_int) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((sig != 0).then_some(sig))
}
