//! Sample only the current process using documented Win32 counters.
use windows::Win32::{
    Foundation::{FILETIME, HANDLE},
    System::{
        ProcessStatus::PROCESS_MEMORY_COUNTERS,
        Threading::{GetCurrentProcess, GetProcessTimes},
    },
};

// Use the documented BOOL-returning native ABI, independent of wrapper versions.
#[link(name = "kernel32")]
extern "system" {
    fn K32GetProcessMemoryInfo(
        process: HANDLE,
        counters: *mut PROCESS_MEMORY_COUNTERS,
        size: u32,
    ) -> i32;
}

#[derive(Clone, Copy)]
pub(crate) struct Sample {
    pub cpu_100ns: u64,
    pub resident: usize,
    pub handles: Option<u32>,
    pub gdi: Option<u32>,
    pub user_objects: Option<u32>,
}
pub(crate) fn sample() -> Option<Sample> {
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    let mut memory = PROCESS_MEMORY_COUNTERS::default();
    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    memory.cb = size;
    // Pseudo-handle is valid for the life of the process and must not be closed.
    unsafe {
        let process = GetCurrentProcess();
        GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user).ok()?;
        if K32GetProcessMemoryInfo(process, &mut memory, size) == 0 {
            return None;
        }
    }
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    // SAFETY: valid current-process pseudo-handle and a writable u32 counter.
    let (handles, gdi, user_objects) = unsafe {
        let process = GetCurrentProcess();
        let mut count = 0;
        let handles = (GetProcessHandleCount(process, &mut count) != 0).then_some(count);
        // Zero is ambiguous (no objects or failure); display as unavailable.
        let gdi = GetGuiResources(process, 0);
        let user = GetGuiResources(process, 1);
        (
            handles,
            (gdi != 0).then_some(gdi),
            (user != 0).then_some(user),
        )
    };
    Some(Sample {
        handles,
        gdi,
        user_objects,
        cpu_100ns: ticks(kernel).saturating_add(ticks(user)),
        resident: memory.WorkingSetSize,
    })
}

static FRAMES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub(crate) fn frame() {
    FRAMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}
pub(crate) fn frames() -> u64 {
    FRAMES.load(std::sync::atomic::Ordering::Relaxed)
}

static EVENTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub(crate) fn event() {
    EVENTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}
pub(crate) fn events() -> u64 {
    EVENTS.load(std::sync::atomic::Ordering::Relaxed)
}

#[link(name = "kernel32")]
extern "system" {
    fn GetProcessHandleCount(process: HANDLE, count: *mut u32) -> i32;
    fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
}
#[link(name = "user32")]
extern "system" {
    fn GetGuiResources(process: HANDLE, flags: u32) -> u32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn SystemParametersInfoW(
        action: u32,
        param: u32,
        data: *mut std::ffi::c_void,
        flags: u32,
    ) -> i32;
}
#[repr(C)]
struct MemoryStatus {
    length: u32,
    load: u32,
    total: u64,
    available: u64,
    total_page: u64,
    available_page: u64,
    total_virtual: u64,
    available_virtual: u64,
    available_extended: u64,
}
#[derive(Clone, Copy, Default)]
pub(crate) struct Environment {
    pub reduced_motion: bool,
    pub remote: bool,
    pub memory_constrained: bool,
}
static REDUCED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(crate) fn system_reduced_motion() -> bool {
    REDUCED.load(std::sync::atomic::Ordering::Relaxed)
}
pub(crate) fn environment() -> Environment {
    let mut animations: i32 = 1;
    let mut memory = MemoryStatus {
        length: std::mem::size_of::<MemoryStatus>() as u32,
        load: 0,
        total: 0,
        available: 0,
        total_page: 0,
        available_page: 0,
        total_virtual: 0,
        available_virtual: 0,
        available_extended: 0,
    };
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes a BOOL; MEMORYSTATUSEX is
    // repr(C), correctly sized, with valid writable storage. SM_REMOTESESSION is read-only.
    unsafe {
        let motion_known =
            SystemParametersInfoW(0x1042, 0, (&mut animations as *mut i32).cast(), 0) != 0;
        let memory_known = GlobalMemoryStatusEx(&mut memory) != 0;
        let reduced_motion = motion_known && animations == 0;
        REDUCED.store(reduced_motion, std::sync::atomic::Ordering::Relaxed);
        Environment {
            reduced_motion,
            remote: GetSystemMetrics(0x1000) != 0,
            memory_constrained: memory_known
                && (memory.total <= 4 * 1024 * 1024 * 1024 || memory.load >= 85),
        }
    }
}

static WAKE_REQUESTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub(crate) fn wake_request() {
    WAKE_REQUESTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}
pub(crate) fn wake_requests() -> u64 {
    WAKE_REQUESTS.load(std::sync::atomic::Ordering::Relaxed)
}
