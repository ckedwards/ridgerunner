//! Who is at the other end of the helper's socket. The helper hands a site's
//! cookies only to the Ridgerunner app that set it up, so it asks the system
//! which program the connecting process runs, rather than trusting anything
//! the process says about itself. Any program running as the user can reach
//! the socket; only that app's executable is answered.

use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

/// The executable of the process at the other end of `stream`, if the system
/// says.
pub fn executable(stream: &UnixStream) -> Option<PathBuf> {
    exe(pid(stream.as_raw_fd())?)
}

/// Whether `stream`'s process runs `allowed`, comparing the files themselves,
/// so a link to it is it. A program replaced since it started (an update
/// installed over it) no longer is.
pub fn runs(stream: &UnixStream, allowed: &Path) -> bool {
    let (Some(peer), Ok(allowed)) = (executable(stream), allowed.canonicalize()) else {
        return false;
    };
    peer.canonicalize().is_ok_and(|p| p == allowed)
}

#[cfg(target_os = "linux")]
fn pid(fd: std::os::fd::RawFd) -> Option<libc::pid_t> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `cred` and `len` are valid for getsockopt to write, and `len`
    // holds `cred`'s size.
    let r = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut cred).cast(),
            &mut len,
        )
    };
    (r == 0 && cred.pid > 0).then_some(cred.pid)
}

#[cfg(target_os = "linux")]
fn exe(pid: libc::pid_t) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}

#[cfg(target_os = "macos")]
fn pid(fd: std::os::fd::RawFd) -> Option<libc::pid_t> {
    let mut pid: libc::pid_t = 0;
    let mut len = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
    // SAFETY: `pid` and `len` are valid for getsockopt to write, and `len`
    // holds `pid`'s size.
    let r = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&raw mut pid).cast(),
            &mut len,
        )
    };
    (r == 0 && pid > 0).then_some(pid)
}

#[cfg(target_os = "macos")]
fn exe(pid: libc::pid_t) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: `buf` is writable for the length given.
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n <= 0 {
        return None;
    }
    buf.truncate(n as usize);
    Some(PathBuf::from(std::ffi::OsString::from_vec(buf)))
}

// Elsewhere the helper can't tell who's asking, so it answers no one.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn pid(_: std::os::fd::RawFd) -> Option<i32> {
    None
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn exe(_: i32) -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_other_end_is_known_by_its_program() {
        let (a, _b) = UnixStream::pair().unwrap();
        let me = std::env::current_exe().unwrap();
        assert_eq!(
            executable(&a).unwrap().canonicalize().unwrap(),
            me.canonicalize().unwrap()
        );
        assert!(runs(&a, &me));
        assert!(!runs(&a, Path::new("/bin/sh")), "another program");
        assert!(!runs(&a, Path::new("/no/such/program")));
    }
}
