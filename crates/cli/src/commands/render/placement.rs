use windows_sys::Win32::System::SystemInformation::{
    CpuSetInformation, GetSystemCpuSetInformation, SYSTEM_CPU_SET_INFORMATION,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, GetProcessDefaultCpuSets, GetThreadSelectedCpuSets,
    SetThreadSelectedCpuSets,
};

// Only the one-shot render command's main thread receives a scheduling hint.
// Leave existing CPU sets, multi-group machines and homogeneous CPUs alone.
pub(super) fn prefer_fast_cores() {
    let mut info = [SYSTEM_CPU_SET_INFORMATION::default(); 64];
    let mut size = 0;
    // SAFETY: pseudo-handles refer to this process and thread. The first two
    // queries request counts only; the last has a full, aligned output buffer.
    let thread = unsafe {
        let process = GetCurrentProcess();
        let thread = GetCurrentThread();
        if GetProcessDefaultCpuSets(process, std::ptr::null_mut(), 0, &mut size) == 0
            || size != 0
            || GetThreadSelectedCpuSets(thread, std::ptr::null_mut(), 0, &mut size) == 0
            || size != 0
            || GetSystemCpuSetInformation(
                info.as_mut_ptr(),
                size_of_val(&info) as u32,
                &mut size,
                process,
                0,
            ) == 0
        {
            return;
        }
        thread
    };
    let stride = size_of::<SYSTEM_CPU_SET_INFORMATION>();
    if !(size as usize).is_multiple_of(stride) {
        return;
    }
    let mut ids = [0; 64];
    let mut count = 0;
    let mut fastest = 0;
    let mut slowest = u8::MAX;
    for record in &info[..size as usize / stride] {
        if record.Size as usize != stride || record.Type != CpuSetInformation {
            return;
        }
        // SAFETY: the size and discriminant identify the CpuSet union member.
        let cpu = unsafe { record.Anonymous.CpuSet };
        if cpu.Group != 0 {
            return;
        }
        slowest = slowest.min(cpu.EfficiencyClass);
        if cpu.EfficiencyClass > fastest {
            fastest = cpu.EfficiencyClass;
            count = 0;
        }
        if cpu.EfficiencyClass == fastest {
            ids[count] = cpu.Id;
            count += 1;
        }
    }
    if fastest > slowest {
        // SAFETY: the OS copies exactly the initialized IDs. A rejected
        // preference leaves the normal scheduler policy in effect.
        let applied = unsafe { SetThreadSelectedCpuSets(thread, ids.as_ptr(), count as u32) };
        if std::env::var_os("BLOCKSCOPE_STREAM_TIMING").is_some() {
            eprintln!("render main thread: {count} preferred processors, applied={applied}");
        }
    }
}
