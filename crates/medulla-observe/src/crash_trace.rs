//! The crash line of a stripped server (MEDULLA-CONTRACT-R060.6).
//!
//! The shipped server holds no symbol table, so the trace of a panic names no function, and its
//! addresses change with every start. The panic hook therefore prints one more line: the build id
//! of the running executable and the offsets of the stack inside it, innermost first. With both,
//! `scripts/symbolize.sh` resolves the stack from the symbol file of the release.

/// Print the crash line after the message of every panic from now on.
pub fn install() {
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            previous(info);
            if let Some(line) = line() {
                eprintln!("{line}");
            }
        }));
    });
}

/// The crash line of the calling thread, or `None` where the platform gives no offsets.
pub fn line() -> Option<String> {
    let offsets = native::offsets();
    let build_id = native::build_id()?;
    (!offsets.is_empty()).then(|| {
        let offsets: Vec<String> = offsets.iter().map(|at| format!("{at:#x}")).collect();
        format!("crash trace of build-id {build_id}: {}", offsets.join(" "))
    })
}

#[cfg(all(feature = "profiler", target_os = "linux", target_env = "gnu"))]
mod native {
    /// The most frames one line names.
    const MAX_FRAMES: usize = 64;

    pub(super) fn build_id() -> Option<String> {
        medulla_version::BUILD_INFO.build_id.clone()
    }

    /// The load address of the module that holds `address`.
    #[allow(unsafe_code)]
    fn base(address: *const libc::c_void) -> Option<usize> {
        // SAFETY: an all-zero `Dl_info` is valid; `dladdr` fills it when it returns non-zero.
        let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
        // SAFETY: `info` is a live, owned value and `address` is only looked up, never read.
        let found = unsafe { libc::dladdr(address, &mut info) } != 0;
        found.then_some(info.dli_fbase as usize)
    }

    /// The offsets of the stack inside this executable. Each names the call, one byte before the
    /// return address, so that it resolves to the line that made the call.
    #[allow(unsafe_code)]
    pub(super) fn offsets() -> Vec<u64> {
        let mut frames = [std::ptr::null_mut::<libc::c_void>(); MAX_FRAMES];
        // SAFETY: the buffer holds `MAX_FRAMES` pointers, the size passed.
        let taken = unsafe { libc::backtrace(frames.as_mut_ptr(), MAX_FRAMES as libc::c_int) };
        let Some(own) = base(offsets as *const libc::c_void) else {
            return Vec::new();
        };
        frames[..usize::try_from(taken).unwrap_or(0)]
            .iter()
            .filter(|frame| base(**frame) == Some(own))
            .map(|frame| (*frame as usize).saturating_sub(own + 1) as u64)
            .collect()
    }
}

#[cfg(not(all(feature = "profiler", target_os = "linux", target_env = "gnu")))]
mod native {
    pub(super) fn build_id() -> Option<String> {
        None
    }

    pub(super) fn offsets() -> Vec<u64> {
        Vec::new()
    }
}
