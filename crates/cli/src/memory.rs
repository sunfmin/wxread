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

/// On Windows the key capture attaches to the running Weixin.exe that has
/// loaded Weixin.dll — the one process the SQLCipher codec runs in, not its
/// GPU/network helpers (docs/adr/0022-keys-from-the-crypto-call-on-windows.md).
#[cfg(target_os = "windows")]
pub fn find_wechat() -> Option<i32> {
    windows::find_wechat()
}

/// Toolhelp32 process and module enumeration, to find the Weixin.exe that has
/// Weixin.dll loaded. Raw FFI into kernel32, like the macOS side's libc.
#[cfg(target_os = "windows")]
#[allow(dead_code)] // FFI structs carry fields for layout that are never read
mod windows {
    use std::os::raw::c_void;

    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const TH32CS_SNAPMODULE: u32 = 0x0000_0008;
    const TH32CS_SNAPMODULE32: u32 = 0x0000_0010;

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[repr(C)]
    struct ModuleEntry32W {
        dw_size: u32,
        th32_module_id: u32,
        th32_process_id: u32,
        glbl_cnt_usage: u32,
        proc_cnt_usage: u32,
        mod_base_addr: *mut u8,
        mod_base_size: u32,
        h_module: *mut c_void,
        sz_module: [u16; 256],
        sz_exe_path: [u16; 260],
    }

    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut c_void;
        fn Process32FirstW(h: *mut c_void, e: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(h: *mut c_void, e: *mut ProcessEntry32W) -> i32;
        fn Module32FirstW(h: *mut c_void, e: *mut ModuleEntry32W) -> i32;
        fn Module32NextW(h: *mut c_void, e: *mut ModuleEntry32W) -> i32;
        fn CloseHandle(h: *mut c_void) -> i32;
    }

    /// A snapshot handle CreateToolhelp32Snapshot could not return.
    fn invalid(h: *mut c_void) -> bool {
        h.is_null() || h as isize == -1
    }

    /// Whether a fixed UTF-16 name field (null-terminated) equals `want`,
    /// ignoring ASCII case.
    fn name_is(field: &[u16], want: &str) -> bool {
        let n = field.iter().position(|&c| c == 0).unwrap_or(field.len());
        String::from_utf16_lossy(&field[..n]).eq_ignore_ascii_case(want)
    }

    /// Whether process `pid` has module `module` mapped.
    fn loads_module(pid: u32, module: &str) -> bool {
        let h = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) };
        if invalid(h) {
            return false;
        }
        let mut e: ModuleEntry32W = unsafe { std::mem::zeroed() };
        e.dw_size = std::mem::size_of::<ModuleEntry32W>() as u32;
        let mut found = false;
        let mut ok = unsafe { Module32FirstW(h, &mut e) };
        while ok != 0 {
            if name_is(&e.sz_module, module) {
                found = true;
                break;
            }
            ok = unsafe { Module32NextW(h, &mut e) };
        }
        unsafe { CloseHandle(h) };
        found
    }

    pub fn find_wechat() -> Option<i32> {
        let h = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if invalid(h) {
            return None;
        }
        let mut e: ProcessEntry32W = unsafe { std::mem::zeroed() };
        e.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
        let mut pid = None;
        let mut ok = unsafe { Process32FirstW(h, &mut e) };
        while ok != 0 {
            if name_is(&e.sz_exe_file, "Weixin.exe")
                && loads_module(e.th32_process_id, "Weixin.dll")
            {
                pid = Some(e.th32_process_id as i32);
                break;
            }
            ok = unsafe { Process32NextW(h, &mut e) };
        }
        unsafe { CloseHandle(h) };
        pid
    }
}

/// On any other OS there is no WeChat to find.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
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
