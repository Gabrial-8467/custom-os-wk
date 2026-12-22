use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::vec;
use alloc::vec::Vec;
use core::arch::naked_asm;
use core::sync::atomic::{AtomicU64, Ordering};

use crate::capability::{CapId, CapTable, Permissions, ResourceKind};
use crate::sync::IrqSpinLock;

const DEFAULT_STACK_SIZE: usize = 16 * 1024;
const STACK_CANARY: u64 = 0xDEAD_BEEF_CAFE_BABE;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ThreadId(u64);

impl ThreadId {
    fn new() -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        ThreadId(NEXT_ID.fetch_add(1, Ordering::Relaxed))
    }
}

/// Saved CPU register state for cooperative/preemptive context switching.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct CpuContext {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub rbx: u64,
    pub rbp: u64,
    pub rsp: u64,
    pub rip: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadState {
    Ready,
    Running,
    Exited,
}

pub struct Thread {
    pub id: ThreadId,
    pub name: &'static str,
    pub state: ThreadState,
    pub context: CpuContext,
    pub caps: CapTable,
    _stack: Vec<u8>,
}

impl Thread {
    /// Creates a new kernel thread with its own 16 KiB stack and bottom canary.
    pub fn new(name: &'static str, entry: extern "C" fn() -> !) -> Self {
        let mut stack = vec![0u8; DEFAULT_STACK_SIZE];
        stack[..8].copy_from_slice(&STACK_CANARY.to_le_bytes());
        let stack_top = ((stack.as_ptr() as u64 + DEFAULT_STACK_SIZE as u64) & !0xF) - 8;

        let mut context = CpuContext::default();
        context.rsp = stack_top;
        context.rip = entry as u64;

        Self {
            id: ThreadId::new(),
            name,
            state: ThreadState::Ready,
            context,
            caps: CapTable::new(),
            _stack: stack,
        }
    }
}

pub struct PreemptiveScheduler {
    ready_queue: VecDeque<Box<Thread>>,
    current: Option<Box<Thread>>,
    reap_pending: Option<Box<Thread>>,
}

impl PreemptiveScheduler {
    pub const fn new() -> Self {
        Self {
            ready_queue: VecDeque::new(),
            current: None,
            reap_pending: None,
        }
    }

    pub fn spawn(&mut self, thread: Thread) {
        self.ready_queue.push_back(Box::new(thread));
    }

    /// Checks whether the currently running thread holds `required` permissions
    /// for `kind` via `cap_id`. Returns `true` if no thread is active yet (early boot).
    pub fn check_current_cap(
        &self,
        cap_id: CapId,
        kind: ResourceKind,
        required: Permissions,
    ) -> bool {
        match self.current.as_ref() {
            Some(thread) => thread.caps.check(cap_id, kind, required),
            None => false,
        }
    }

    pub fn exit_current(&mut self) {
        if let Some(ref mut thread) = self.current {
            thread.state = ThreadState::Exited;
        }
    }

    /// Picks the next ready thread and returns raw pointers to `(old_ctx, new_ctx)`
    /// if a context switch should occur.
    pub fn schedule_next(&mut self) -> Option<(*mut CpuContext, *const CpuContext)> {
        self.reap_pending = None;
        let next = self.ready_queue.pop_front()?;

        let mut prev = self.current.take();
        if let Some(ref mut p) = prev {
            let canary = u64::from_le_bytes(p._stack[..8].try_into().unwrap());
            assert_eq!(
                canary, STACK_CANARY,
                "Kernel thread stack overflow detected"
            );
            if p.state == ThreadState::Running {
                p.state = ThreadState::Ready;
            }
        }

        let mut next_box = next;
        next_box.state = ThreadState::Running;
        let new_ctx_ptr: *const CpuContext = &next_box.context;
        self.current = Some(next_box);

        if let Some(p) = prev {
            if p.state != ThreadState::Exited {
                self.ready_queue.push_back(p);
                let old_ctx_ptr: *mut CpuContext =
                    &mut self.ready_queue.back_mut().unwrap().context;
                return Some((old_ctx_ptr, new_ctx_ptr));
            }
            self.reap_pending = Some(p);
        }

        static mut SCRATCH_CTX: CpuContext = CpuContext {
            r15: 0,
            r14: 0,
            r13: 0,
            r12: 0,
            rbx: 0,
            rbp: 0,
            rsp: 0,
            rip: 0,
        };
        Some((&raw mut SCRATCH_CTX, new_ctx_ptr))
    }
}

pub static SCHEDULER: IrqSpinLock<PreemptiveScheduler> =
    IrqSpinLock::new(PreemptiveScheduler::new());

/// Switches CPU execution from `old` context to `new` context.
///
/// # Safety
/// Both `old` and `new` must point to valid, aligned [`CpuContext`] structs
/// with valid stack pointers.
#[unsafe(naked)]
pub unsafe extern "C" fn switch_context(_old: *mut CpuContext, _new: *const CpuContext) {
    naked_asm!(
        // Save callee-saved registers into `old` (rdi)
        "mov [rdi + 0x00], r15",
        "mov [rdi + 0x08], r14",
        "mov [rdi + 0x10], r13",
        "mov [rdi + 0x18], r12",
        "mov [rdi + 0x20], rbx",
        "mov [rdi + 0x28], rbp",
        "mov [rdi + 0x30], rsp",
        "lea rax, [rip + 2f]",
        "mov [rdi + 0x38], rax",
        // Restore callee-saved registers from `new` (rsi)
        "mov r15, [rsi + 0x00]",
        "mov r14, [rsi + 0x08]",
        "mov r13, [rsi + 0x10]",
        "mov r12, [rsi + 0x18]",
        "mov rbx, [rsi + 0x20]",
        "mov rbp, [rsi + 0x28]",
        "mov rsp, [rsi + 0x30]",
        "jmp [rsi + 0x38]",
        "2:",
        "ret",
    );
}
