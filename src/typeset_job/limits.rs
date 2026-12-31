//! Called once by the dedicated typesetter, before reading or decoding its request.
//! These limits apply to the calling process. Never call from the CLI or LSP host.

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
const BYTES: usize = 1536 * 1024 * 1024;

// Darwin reports peak resident memory in bytes. Its address space includes a
// shared cache much larger than the budget for the worker's own memory.
#[cfg(target_os = "macos")]
fn resident_peak() -> Result<usize, String> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    // SAFETY: getrusage writes a complete rusage on success.
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } != 0 {
        return Err(format!(
            "could not read typesetting worker memory: {}",
            crate::diagnostic::io_message(std::io::Error::last_os_error())
        ));
    }
    // SAFETY: the call above succeeded.
    Ok(unsafe { usage.assume_init() }.ru_maxrss as usize)
}

#[cfg(target_os = "macos")]
pub(super) fn constrain() -> Result<(), String> {
    let mut peak = resident_peak()?;
    std::thread::Builder::new()
        .spawn(move || {
            loop {
                if peak > BYTES {
                    eprintln!("typesetting worker exceeded the memory limit");
                    std::process::exit(1);
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
                peak = resident_peak().unwrap_or_else(|error| {
                    eprintln!("{error}");
                    std::process::exit(1);
                });
            }
        })
        .map_err(|e| format!("could not monitor typesetting worker memory: {e}"))?;
    Ok(())
}

#[cfg(target_os = "linux")]
pub(super) fn constrain() -> Result<(), String> {
    use libc::{RLIMIT_AS, getrlimit, rlim_t, rlimit, setrlimit};

    let mut limit = rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: both calls use a live rlimit with the expected ABI, scoped to this worker.
    if unsafe { getrlimit(RLIMIT_AS, &mut limit) } != 0 {
        return Err(format!(
            "could not read the typesetting worker address space limit: {}",
            crate::diagnostic::io_message(std::io::Error::last_os_error())
        ));
    }
    // Never relax a stricter limit inherited from the parent.
    let cap = limit.rlim_cur.min(limit.rlim_max).min(BYTES as rlim_t);
    let limit = rlimit {
        rlim_cur: cap,
        rlim_max: cap,
    };
    if unsafe { setrlimit(RLIMIT_AS, &limit) } != 0 {
        return Err(format!(
            "could not limit the typesetting worker address space: {}",
            crate::diagnostic::io_message(std::io::Error::last_os_error())
        ));
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn constrain() -> Result<(), String> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::ptr::{from_ref, null};
    use windows_sys::Win32::System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
            JOBOBJECT_BASIC_LIMIT_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject,
        },
        Threading::GetCurrentProcess,
    };

    let error = |op: &str| {
        format!(
            "could not limit typesetting worker memory ({op}): {}",
            crate::diagnostic::io_message(std::io::Error::last_os_error())
        )
    };
    // SAFETY: null security attributes and name request a fresh, unnamed job.
    let raw = unsafe { CreateJobObjectW(null(), null()) };
    if raw.is_null() {
        return Err(error("CreateJobObjectW"));
    }
    // SAFETY: the successful call transferred one owned handle, closed on all paths.
    let job = unsafe { OwnedHandle::from_raw_handle(raw) };
    let info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
        BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION {
            LimitFlags: JOB_OBJECT_LIMIT_PROCESS_MEMORY,
            ..Default::default()
        },
        ProcessMemoryLimit: BYTES,
        ..Default::default()
    };
    // SAFETY: class, byte count and live C-layout structure match. The job is
    // private to this worker; an inherited supervisor job is never modified.
    let ok = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            from_ref(&info).cast(),
            std::mem::size_of_val(&info) as u32,
        )
    };
    if ok == 0 {
        return Err(error("SetInformationJobObject"));
    }
    // SAFETY: the borrowed pseudo-handle is valid for the current process.
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), GetCurrentProcess()) } == 0 {
        return Err(error("AssignProcessToJobObject"));
    }
    // Membership keeps this job active until worker exit without retaining the handle.
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub(super) fn constrain() -> Result<(), String> {
    Err("typesetting worker memory limits are unavailable on this platform".into())
}
