//! Process-wide Windows Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
//! Assigning every spawned `ffmpeg.exe` child process guarantees the OS terminates all child
//! pipelines immediately if MinCapture exits, restarts, or crashes — preventing zombie FFmpeg
//! processes and locked USB webcams.

use std::process::Child;

#[cfg(target_os = "windows")]
mod win_job {
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;
    use std::sync::OnceLock;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    struct JobHandle(usize);

    fn shared_kill_job() -> Option<HANDLE> {
        static JOB: OnceLock<Option<JobHandle>> = OnceLock::new();
        JOB.get_or_init(|| unsafe {
            let Ok(h) = CreateJobObjectW(None, None) else {
                return None;
            };
            if h.is_invalid() {
                return None;
            }
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
            .is_ok();
            if ok {
                Some(JobHandle(h.0 as usize))
            } else {
                let _ = windows::Win32::Foundation::CloseHandle(h);
                None
            }
        })
        .as_ref()
        .map(|j| HANDLE(j.0 as *mut core::ffi::c_void))
    }

    pub fn assign_child(child: &Child) {
        if let Some(job) = shared_kill_job() {
            let proc_handle = HANDLE(child.as_raw_handle());
            unsafe {
                let _ = AssignProcessToJobObject(job, proc_handle);
            }
        }
    }
}

/// Binds a spawned child process to MinCapture's kill-on-close Win32 Job Object.
pub fn assign_child_to_kill_job(child: &Child) {
    #[cfg(target_os = "windows")]
    win_job::assign_child(child);
    #[cfg(not(target_os = "windows"))]
    let _ = child;
}
