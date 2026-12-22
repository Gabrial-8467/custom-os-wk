use crate::capability::{CapId, Permissions, ResourceKind};
use crate::fb_print;
use crate::thread::SCHEDULER;

const USER_SPACE_END: u64 = 0x0000_8000_0000_0000;

pub const SYS_WRITE: u64 = 1;
pub const SYS_EXIT: u64 = 60;

struct SmapGuard(bool);

impl SmapGuard {
    fn new() -> Self {
        let enabled = crate::security::is_smap_enabled();
        if enabled {
            unsafe {
                core::arch::asm!("stac", options(nostack, nomem));
            }
        }
        Self(enabled)
    }
}

impl Drop for SmapGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                core::arch::asm!("clac", options(nostack, nomem));
            }
        }
    }
}

fn copy_from_user(ptr: *const u8, len: usize, out: &mut [u8; 4096]) -> Option<usize> {
    if ptr.is_null() || len == 0 || len > 4096 {
        return None;
    }
    let start = ptr as u64;
    let end = start.checked_add(len as u64)?;
    if end > USER_SPACE_END || x86_64::VirtAddr::try_new(start).is_err() {
        return None;
    }
    x86_64::instructions::interrupts::without_interrupts(|| {
        if !crate::memory::is_user_readable(start, len) {
            return None;
        }
        let _smap = SmapGuard::new();
        unsafe {
            core::ptr::copy_nonoverlapping(ptr, out.as_mut_ptr(), len);
        }
        Some(len)
    })
}

pub fn dispatch(syscall_num: u64, arg1: u64, arg2: u64, arg3: u64) -> u64 {
    match syscall_num {
        SYS_WRITE => {
            let cap_id = CapId::from_raw(arg3);
            if !SCHEDULER
                .lock()
                .check_current_cap(cap_id, ResourceKind::Vfs, Permissions::WRITE)
            {
                return u64::MAX;
            }
            let ptr = arg1 as *const u8;
            let len = arg2 as usize;
            let mut kbuf = [0u8; 4096];
            let Some(copied) = copy_from_user(ptr, len, &mut kbuf) else {
                return u64::MAX;
            };
            if let Ok(s) = core::str::from_utf8(&kbuf[..copied]) {
                fb_print!("{}", s);
                copied as u64
            } else {
                u64::MAX
            }
        }
        SYS_EXIT => {
            x86_64::instructions::interrupts::without_interrupts(|| {
                let mut sched = crate::thread::SCHEDULER.lock();
                sched.exit_current();
                if let Some((old_ctx, new_ctx)) = sched.schedule_next() {
                    drop(sched);
                    unsafe {
                        crate::thread::switch_context(old_ctx, new_ctx);
                    }
                }
            });
            loop {
                x86_64::instructions::hlt();
            }
        }
        _ => u64::MAX,
    }
}

pub fn sys_write(msg: &str) {
    unsafe {
        core::arch::asm!(
            "int 0x80",
            in("rax") SYS_WRITE,
            in("rdi") msg.as_ptr(),
            in("rsi") msg.len(),
            in("rdx") 0u64,
            options(nostack)
        );
    }
}
