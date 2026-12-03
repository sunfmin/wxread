//! Finding the running WeChat's process, so `wxread keys` can point Frida at
//! it (docs/adr/0005-keys-from-the-crypto-call.md). This is all wxread itself
//! reaches into WeChat for; the key capture is Frida's, run by [`crate::capture`].

/// The names WeChat for Mac's main process goes by (the International build
/// and the Chinese build).
#[cfg(target_os = "macos")]
const WECHAT_NAMES: [&str; 2] = ["WeChat", "Weixin"];

/// The pid of the running WeChat, if one is running: the first process whose
/// program file is named WeChat or Weixin.
#[cfg(target_os = "macos")]
pub fn find_wechat() -> Option<i32> {
    find_process(&WECHAT_NAMES)
}

/// The pid of the first process whose program file is named one of `names`.
#[cfg(target_os = "macos")]
fn find_process(names: &[&str]) -> Option<i32> {
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    if count <= 0 {
        return None;
    }
    let mut pids = vec![0i32; count as usize + 32];
    let bytes = (pids.len() * std::mem::size_of::<i32>()) as i32;
    let got = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    if got <= 0 {
        return None;
    }
    pids.truncate(got as usize);
    pids.into_iter()
        .find(|&pid| pid > 0 && program_name(pid).is_some_and(|n| names.contains(&n.as_str())))
}

/// The file name of process `pid`'s program, from its full path.
#[cfg(target_os = "macos")]
fn program_name(pid: i32) -> Option<String> {
    let mut buf = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n <= 0 {
        return None;
    }
    let path = std::path::Path::new(std::str::from_utf8(&buf[..n as usize]).ok()?);
    Some(path.file_name()?.to_string_lossy().into_owned())
}

/// Off macOS there is no WeChat for Mac to find
/// (docs/adr/0001-macos-only-and-apache-2.md).
#[cfg(not(target_os = "macos"))]
pub fn find_wechat() -> Option<i32> {
    None
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// The program file name of the process running this test.
    fn own_name() -> String {
        let exe = std::env::current_exe().unwrap();
        exe.file_name().unwrap().to_string_lossy().into_owned()
    }

    #[test]
    fn a_running_program_is_found_by_its_file_name() {
        let name = own_name();
        let pid = find_process(&["no-such-program", &name]).expect("this test's own process");
        assert_eq!(program_name(pid).as_deref(), Some(name.as_str()));
        assert_eq!(program_name(std::process::id() as i32), Some(name));
    }

    /// A process whose program file is named Weixin is found as WeChat.
    #[test]
    fn a_program_named_weixin_is_found_as_wechat() {
        let dir = tempfile::tempdir().unwrap();
        let weixin = dir.path().join("Weixin");
        std::fs::copy("/bin/sleep", &weixin).unwrap();
        // A copy of a system program keeps Apple's signature, which no longer
        // matches its path, and the kernel kills it at once: sign it anew.
        let signed = std::process::Command::new("/usr/bin/codesign")
            .args(["-s", "-", "-f"])
            .arg(&weixin)
            .output()
            .unwrap();
        assert!(signed.status.success(), "{}", String::from_utf8_lossy(&signed.stderr));
        let mut child = std::process::Command::new(&weixin).arg("30").spawn().unwrap();
        let found = (0..50).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            find_wechat()
        });
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(found.is_some(), "the Weixin started here, or a WeChat already running");
    }

    #[test]
    fn no_process_is_found_by_a_name_none_runs_as() {
        assert_eq!(find_process(&["wxread-no-such-program-4b1d"]), None);
    }
}
