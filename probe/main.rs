//! What a socket's writer sees once its reader is shut down, and once each copy of it is closed.
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::time::Duration;

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}
#[cfg(target_os = "macos")]
type Count = u32;
#[cfg(not(target_os = "macos"))]
type Count = u64;
unsafe extern "C" {
    fn poll(fds: *mut PollFd, count: Count, timeout: i32) -> i32;
}

fn polled(fd: &UnixStream) -> String {
    let mut one = PollFd {
        fd: fd.as_raw_fd(),
        events: 4,
        revents: 0,
    };
    let n = unsafe { poll(&mut one, 1, 0) };
    let has = |bit| one.revents & bit != 0;
    format!("n={n} OUT={} ERR={} HUP={}", has(4), has(8), has(16))
}

fn shell(hook: &UnixStream) -> String {
    let out = OwnedFd::from(hook.try_clone().unwrap());
    let ran = Command::new("sh")
        .args(["-c", "trap '' PIPE; echo || exit 7"])
        .stdout(out)
        .stderr(Stdio::null())
        .status();
    format!("{:?}", ran.unwrap().code())
}

fn main() {
    for (name, shut, drop_kept, drop_ours) in [
        ("open", false, false, false),
        ("shut down, both copies open", true, false, false),
        ("shut down, one copy open", true, true, false),
        ("shut down, none open", true, true, true),
        ("not shut down, none open", false, true, true),
    ] {
        let (kept, mut hook) = UnixStream::pair().unwrap();
        let mut ours = kept.try_clone().unwrap();
        ours.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        if shut {
            println!("{name}: shutdown {:?}", kept.shutdown(Shutdown::Both));
            println!("{name}: the reader reads {:?}", ours.read(&mut [0; 8]));
        }
        let kept = (!drop_kept).then_some(kept);
        let ours = (!drop_ours).then_some(ours);
        println!("{name}: poll {}", polled(&hook));
        println!("{name}: sh echo exits {}", shell(&hook));
        println!("{name}: write {:?}", hook.write(b"\n"));
        println!("{name}: poll after {}", polled(&hook));
        drop((kept, ours));
    }
}
