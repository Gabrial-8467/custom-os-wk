use crate::sync::IrqSpinLock;
use crate::{fb_println, serial_println};
use core::sync::atomic::{AtomicU64, Ordering};
use pc_keyboard::{layouts, DecodedKey, HandleControl, Keyboard, ScancodeSet1};
use pic8259::ChainedPics;
use x86_64::instructions::port::Port;
use x86_64::structures::gdt::{Descriptor, GlobalDescriptorTable, SegmentSelector};
use x86_64::structures::idt::{InterruptDescriptorTable, InterruptStackFrame, PageFaultErrorCode};
use x86_64::structures::tss::TaskStateSegment;
use x86_64::VirtAddr;

pub const PIC_1_OFFSET: u8 = 32;
pub const PIC_2_OFFSET: u8 = PIC_1_OFFSET + 8;

const DOUBLE_FAULT_IST_INDEX: u16 = 0;

pub static PICS: IrqSpinLock<ChainedPics> =
    IrqSpinLock::new(unsafe { ChainedPics::new(PIC_1_OFFSET, PIC_2_OFFSET) });

static KEYBOARD: IrqSpinLock<Keyboard<layouts::Us104Key, ScancodeSet1>> =
    IrqSpinLock::new(Keyboard::new(
        ScancodeSet1::new(),
        layouts::Us104Key,
        HandleControl::Ignore,
    ));

static TSS: spin::Lazy<TaskStateSegment> = spin::Lazy::new(|| {
    let mut tss = TaskStateSegment::new();
    tss.privilege_stack_table[0] = {
        const STACK_SIZE: usize = 4096 * 5;
        static mut KERNEL_RSP0_STACK: [u8; STACK_SIZE] = [0; STACK_SIZE];
        let stack_start = VirtAddr::from_ptr(&raw const KERNEL_RSP0_STACK);
        stack_start + STACK_SIZE as u64
    };
    tss.interrupt_stack_table[DOUBLE_FAULT_IST_INDEX as usize] = {
        const STACK_SIZE: usize = 4096 * 5;
        static mut STACK: [u8; STACK_SIZE] = [0; STACK_SIZE];
        let stack_start = VirtAddr::from_ptr(&raw const STACK);
        stack_start + STACK_SIZE as u64
    };
    tss
});

static GDT: spin::Lazy<(GlobalDescriptorTable, Selectors)> = spin::Lazy::new(|| {
    let mut gdt = GlobalDescriptorTable::new();
    let code_selector = gdt.append(Descriptor::kernel_code_segment());
    let data_selector = gdt.append(Descriptor::kernel_data_segment());
    let tss_selector = gdt.append(Descriptor::tss_segment(&TSS));
    let user_data_selector = gdt.append(Descriptor::user_data_segment());
    let user_code_selector = gdt.append(Descriptor::user_code_segment());
    (
        gdt,
        Selectors {
            code_selector,
            data_selector,
            tss_selector,
            user_data_selector,
            user_code_selector,
        },
    )
});

struct Selectors {
    code_selector: SegmentSelector,
    data_selector: SegmentSelector,
    tss_selector: SegmentSelector,
    user_data_selector: SegmentSelector,
    user_code_selector: SegmentSelector,
}

static IDT: spin::Lazy<InterruptDescriptorTable> = spin::Lazy::new(|| {
    let mut idt = InterruptDescriptorTable::new();
    idt.breakpoint.set_handler_fn(breakpoint_handler);
    unsafe {
        idt.double_fault
            .set_handler_fn(double_fault_handler)
            .set_stack_index(DOUBLE_FAULT_IST_INDEX);
    }
    idt.page_fault.set_handler_fn(page_fault_handler);
    idt[PIC_1_OFFSET].set_handler_fn(timer_interrupt_handler);
    idt[PIC_1_OFFSET + 1].set_handler_fn(keyboard_interrupt_handler);
    idt[PIC_2_OFFSET + 4].set_handler_fn(mouse_interrupt_handler);
    idt[PIC_2_OFFSET + 6].set_handler_fn(ata_interrupt_handler);
    unsafe {
        idt[0x80]
            .set_handler_addr(VirtAddr::new(syscall_entry_stub as *const () as u64))
            .set_privilege_level(x86_64::PrivilegeLevel::Ring3);
    }
    idt
});

pub fn init() {
    use x86_64::instructions::segmentation::{Segment, CS, DS, ES, SS};
    use x86_64::instructions::tables::load_tss;

    GDT.0.load();
    unsafe {
        CS::set_reg(GDT.1.code_selector);
        DS::set_reg(GDT.1.data_selector);
        ES::set_reg(GDT.1.data_selector);
        SS::set_reg(GDT.1.data_selector);
        load_tss(GDT.1.tss_selector);
    }

    IDT.load();
    unsafe { PICS.lock().initialize() };
    x86_64::instructions::interrupts::enable();
}

extern "x86-interrupt" fn breakpoint_handler(stack_frame: InterruptStackFrame) {
    fb_println!("EXCEPTION: BREAKPOINT\n{:#?}", stack_frame);
}

extern "x86-interrupt" fn double_fault_handler(
    stack_frame: InterruptStackFrame,
    _error_code: u64,
) -> ! {
    panic!("EXCEPTION: DOUBLE FAULT\n{:#?}", stack_frame);
}

extern "x86-interrupt" fn page_fault_handler(
    stack_frame: InterruptStackFrame,
    error_code: PageFaultErrorCode,
) {
    use x86_64::registers::control::Cr2;
    serial_println!(
        "EXCEPTION: PAGE FAULT at {:?} ({:?})",
        Cr2::read(),
        error_code
    );
    if error_code.contains(PageFaultErrorCode::USER_MODE) {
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
    fb_println!(
        "EXCEPTION: PAGE FAULT at {:?}\n{:#?}",
        Cr2::read(),
        stack_frame
    );
    loop {
        x86_64::instructions::hlt();
    }
}

pub static TICKS: AtomicU64 = AtomicU64::new(0);

/// Transitions the CPU to Ring 3 user-space at `entry_rip` with stack `user_rsp`.
///
/// # Safety
/// `entry_rip` and `user_rsp` must point to valid, user-accessible mapped memory.
#[allow(dead_code)]
pub unsafe fn enter_userspace(entry_rip: u64, user_rsp: u64) -> ! {
    const USER_SPACE_END: u64 = 0x0000_8000_0000_0000;
    assert!(
        entry_rip < USER_SPACE_END && user_rsp < USER_SPACE_END,
        "enter_userspace called with non-user address"
    );
    let user_cs = (GDT.1.user_code_selector.0 | 3) as u64;
    let user_ds = (GDT.1.user_data_selector.0 | 3) as u64;
    core::arch::asm!(
        "push {ds}",
        "push {rsp_val}",
        "push 0x202",
        "push {cs}",
        "push {rip_val}",
        "xor rax, rax",
        "xor rbx, rbx",
        "xor rcx, rcx",
        "xor rdx, rdx",
        "xor rsi, rsi",
        "xor rdi, rdi",
        "xor rbp, rbp",
        "xor r8, r8",
        "xor r9, r9",
        "xor r10, r10",
        "xor r11, r11",
        "xor r12, r12",
        "xor r13, r13",
        "xor r14, r14",
        "xor r15, r15",
        "iretq",
        ds = in(reg) user_ds,
        rsp_val = in(reg) user_rsp,
        cs = in(reg) user_cs,
        rip_val = in(reg) entry_rip,
        options(noreturn)
    );
}

extern "x86-interrupt" fn timer_interrupt_handler(_stack_frame: InterruptStackFrame) {
    TICKS.fetch_add(1, Ordering::Relaxed);
    unsafe {
        PICS.lock().notify_end_of_interrupt(PIC_1_OFFSET);
    }
    x86_64::instructions::interrupts::without_interrupts(|| {
        let next_switch = crate::thread::SCHEDULER.lock().schedule_next();
        if let Some((old_ctx, new_ctx)) = next_switch {
            unsafe {
                crate::thread::switch_context(old_ctx, new_ctx);
            }
        }
    });
}

const KEY_QUEUE_CAP: usize = 256;

struct KeyQueue {
    buf: [char; KEY_QUEUE_CAP],
    head: usize,
    tail: usize,
}

impl KeyQueue {
    const fn new() -> Self {
        Self {
            buf: ['\0'; KEY_QUEUE_CAP],
            head: 0,
            tail: 0,
        }
    }

    fn push(&mut self, c: char) {
        let next = (self.tail + 1) % KEY_QUEUE_CAP;
        if next != self.head {
            self.buf[self.tail] = c;
            self.tail = next;
        }
    }

    fn pop(&mut self) -> Option<char> {
        if self.head == self.tail {
            None
        } else {
            let c = self.buf[self.head];
            self.head = (self.head + 1) % KEY_QUEUE_CAP;
            Some(c)
        }
    }
}

static KEY_QUEUE: spin::Mutex<KeyQueue> = spin::Mutex::new(KeyQueue::new());

/// Pops the next buffered Unicode character from the keyboard IRQ queue.
pub fn pop_key() -> Option<char> {
    x86_64::instructions::interrupts::without_interrupts(|| KEY_QUEUE.lock().pop())
}

extern "x86-interrupt" fn keyboard_interrupt_handler(_stack_frame: InterruptStackFrame) {
    let mut port = Port::new(0x60);
    let scancode: u8 = unsafe { port.read() };

    let mut keyboard = KEYBOARD.lock();
    if let Ok(Some(key_event)) = keyboard.add_byte(scancode) {
        if let Some(key) = keyboard.process_keyevent(key_event) {
            if let DecodedKey::Unicode(character) = key {
                KEY_QUEUE.lock().push(character);
            }
        }
    }

    unsafe {
        PICS.lock().notify_end_of_interrupt(PIC_1_OFFSET + 1);
    }
}

extern "x86-interrupt" fn mouse_interrupt_handler(_stack_frame: InterruptStackFrame) {
    let mut port = Port::<u8>::new(0x60);
    let byte = unsafe { port.read() };

    if let Some((x, y, left_click)) = crate::mouse::handle_byte(byte) {
        if left_click {
            serial_println!("Mouse click at ({}, {})", x, y);
        }
    }

    unsafe {
        PICS.lock().notify_end_of_interrupt(PIC_2_OFFSET + 4);
    }
}

extern "x86-interrupt" fn ata_interrupt_handler(_stack_frame: InterruptStackFrame) {
    unsafe {
        PICS.lock().notify_end_of_interrupt(PIC_2_OFFSET + 6);
    }
}

extern "C" fn syscall_dispatch_trampoline(rax: u64, rdi: u64, rsi: u64, rdx: u64) -> u64 {
    if crate::security::is_smap_enabled() {
        unsafe {
            core::arch::asm!("clac", options(nostack, nomem));
        }
    }
    crate::syscall::dispatch(rax, rdi, rsi, rdx)
}

#[unsafe(naked)]
unsafe extern "C" fn syscall_entry_stub() {
    core::arch::naked_asm!(
        "push rcx",
        "push r11",
        "push r10",
        "push r9",
        "push r8",
        "push rdx",
        "push rsi",
        "push rdi",
        "cld",
        // Align stack to 16 bytes for SysV ABI call
        "sub rsp, 8",
        // Move syscall args into SysV ABI registers: (rdi=rax, rsi=rdi, rdx=rsi, rcx=rdx)
        "mov rcx, rdx",
        "mov rdx, rsi",
        "mov rsi, rdi",
        "mov rdi, rax",
        "call {dispatch}",
        "add rsp, 8",
        "pop rdi",
        "pop rsi",
        "pop rdx",
        "pop r8",
        "pop r9",
        "pop r10",
        "pop r11",
        "pop rcx",
        "iretq",
        dispatch = sym syscall_dispatch_trampoline,
    );
}
