use std::io;
use std::mem::{self, size_of};
use std::os::windows::io::{AsRawHandle, BorrowedHandle};
use windows_sys::Win32::Foundation::CloseHandle;

/// A CREATE_SUSPENDED child has only its primary thread until resumed.
/// The thread is found by snapshotting only our still-owned child process
/// (not every thread on the machine), and it is resumed only after the
/// process is attached to the kill-on-close Job.
pub(crate) fn resume_primary(child: BorrowedHandle<'_>) -> io::Result<()> {
    use windows_sys::Win32::{
        Foundation::ERROR_NO_MORE_ITEMS,
        System::{
            Diagnostics::ProcessSnapshotting::*,
            Threading::{GetCurrentProcess, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME},
        },
    };
    let process = child.as_raw_handle();
    // SAFETY: `process` is the child's handle, owned by `child` for this whole
    // call. The snapshot and walk marker are freed on every path before the
    // thread is touched; the thread handle is closed on every path; only our
    // own suspended child's primary thread is selected.
    unsafe {
        let mut snapshot: HPSS = std::ptr::null_mut();
        let status = PssCaptureSnapshot(process, PSS_CAPTURE_THREADS, 0, &mut snapshot);
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let mut marker: HPSSWALK = std::ptr::null_mut();
        let mut status = PssWalkMarkerCreate(std::ptr::null(), &mut marker);
        let mut entry: PSS_THREAD_ENTRY = mem::zeroed();
        if status == 0 {
            status = PssWalkSnapshot(
                snapshot,
                PSS_WALK_THREADS,
                marker,
                &mut entry as *mut _ as _,
                size_of::<PSS_THREAD_ENTRY>() as u32,
            );
            PssWalkMarkerFree(marker);
        }
        // The snapshot is allocated in this process, so it is freed through this
        // process's handle. Passing the child's handle fails with
        // ERROR_PARTIAL_COPY (299) and leaves a 4 KiB section handle behind on
        // every spawn. A failed free is not worth refusing to start the child, so
        // only test builds treat it as fatal.
        let freed = PssFreeSnapshot(GetCurrentProcess(), snapshot);
        #[cfg(test)]
        assert_eq!(freed, 0, "PssFreeSnapshot failed; the snapshot leaks");
        #[cfg(not(test))]
        let _ = freed;
        if status == ERROR_NO_MORE_ITEMS {
            return Err(io::Error::other("suspended child primary thread not found"));
        }
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.ThreadId);
        if thread.is_null() {
            return Err(io::Error::last_os_error());
        }
        let previous = ResumeThread(thread);
        let error = io::Error::last_os_error();
        CloseHandle(thread);
        if previous == 1 {
            Ok(())
        } else if previous == u32::MAX {
            Err(error)
        } else {
            Err(io::Error::other("unexpected child suspension state"))
        }
    }
}
