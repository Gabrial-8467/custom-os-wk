#![no_std]
#![no_main]
#![feature(abi_x86_interrupt)]

extern crate alloc;

mod allocator;
mod ata;
mod capability;
mod framebuffer;
mod interrupts;
mod ipc;
mod memory;
mod mouse;
mod security;
mod serial;
mod shell;
mod sync;
mod syscall;
mod task;
mod thread;
mod vfs;

use alloc::vec::Vec;
use bootloader_api::config::{BootloaderConfig, Mapping};
use bootloader_api::{entry_point, BootInfo};
use core::panic::PanicInfo;
use x86_64::VirtAddr;

pub static BOOTLOADER_CONFIG: BootloaderConfig = {
    let mut config = BootloaderConfig::new_default();
    config.mappings.physical_memory = Some(Mapping::Dynamic);
    config
};

entry_point!(kernel_main, config = &BOOTLOADER_CONFIG);

fn kernel_main(boot_info: &'static mut BootInfo) -> ! {
    security::init_security_features();
    serial::init();
    serial_println!("Custom OS booting...");

    if let Some(framebuffer) = boot_info.framebuffer.as_mut() {
        framebuffer::init(framebuffer);
    }

    fb_println!("========================================");
    fb_println!("  Custom OS (x86_64 Rust) - Kernel v0.1");
    fb_println!("========================================");
    fb_println!("[OK] Framebuffer console initialized");

    mouse::init();
    interrupts::init();
    fb_println!("[OK] GDT, IDT, keyboard & PS/2 mouse interrupts enabled");

    let mut sector = [0u8; 512];
    match ata::read_sector(0, &mut sector) {
        Ok(()) => fb_println!(
            "[OK] ATA PIO disk read sector 0 (MBR sig: {:#04x} {:#04x})",
            sector[510],
            sector[511]
        ),
        Err(e) => fb_println!("[WARN] ATA PIO disk read failed: {}", e),
    }

    let phys_mem_offset = VirtAddr::new(
        boot_info
            .physical_memory_offset
            .into_option()
            .expect("physical_memory_offset not provided"),
    );
    let mut mapper = unsafe { memory::init(phys_mem_offset) };
    let mut frame_allocator =
        unsafe { memory::BootInfoFrameAllocator::init(&boot_info.memory_regions) };

    allocator::init_heap(&mut mapper, &mut frame_allocator).expect("heap initialization failed");
    fb_println!("[OK] Physical memory & 100 KiB kernel heap initialized");

    let mut test_vec = Vec::new();
    test_vec.push(1);
    test_vec.push(2);
    test_vec.push(3);
    fb_println!("[OK] Heap allocation test passed: {:?}", test_vec);

    {
        let mut fs = vfs::VFS.lock();
        fs.write_file("/hello.txt", b"Hello from Custom OS VFS!");
        fs.write_file("/version", b"v0.1.0");
        let content = core::str::from_utf8(fs.read_file("/hello.txt").unwrap()).unwrap();
        let files = fs.list_files();
        fb_println!(
            "[OK] VFS mounted (RamFs, {} files): /hello.txt -> \"{}\"",
            files.len(),
            content
        );
    }

    let mut scheduler = task::Scheduler::new();
    scheduler.spawn(task::Task::new("boot-task", async {
        fb_println!("[OK] Task scheduler running (task 1)");
        syscall::sys_write("[OK] Syscall interface (int 0x80) & Ring 3 GDT ready\n");
    }));
    scheduler.spawn(task::Task::new("idle-task", async {
        fb_println!("[OK] Background task active (task 2)");
        fb_println!();
        shell::run();
    }));
    scheduler.run();
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    serial_println!("KERNEL PANIC: {}", info);
    fb_println!("\nKERNEL PANIC: {}", info);
    loop {
        x86_64::instructions::hlt();
    }
}
