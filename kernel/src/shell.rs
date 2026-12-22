use alloc::string::String;
use alloc::vec::Vec;
use x86_64::instructions::port::Port;

use crate::{fb_print, fb_println, framebuffer, interrupts, serial_println, vfs};

const PROMPT: &str = "custom-os> ";
const MAX_LINE_LEN: usize = 256;

/// Runs the interactive kernel shell loop.
pub fn run() -> ! {
    fb_println!("Custom OS Shell ready. Type 'help' for commands.");
    fb_print!("{}", PROMPT);

    let mut line = String::new();

    loop {
        if let Some(c) = interrupts::pop_key() {
            match c {
                '\n' | '\r' => {
                    fb_println!();
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        execute(trimmed);
                    }
                    line.clear();
                    fb_print!("{}", PROMPT);
                }
                '\x08' => {
                    if !line.is_empty() {
                        line.pop();
                        fb_print!("\x08");
                    }
                }
                c if !c.is_control() => {
                    if line.len() < MAX_LINE_LEN {
                        line.push(c);
                        fb_print!("{}", c);
                    }
                }
                _ => {}
            }
        } else {
            x86_64::instructions::hlt();
        }
    }
}

fn execute(input: &str) {
    let mut parts = input.splitn(2, ' ');
    let cmd = parts.next().unwrap_or("");
    let args = parts.next().unwrap_or("").trim();

    match cmd {
        "help" => {
            fb_println!("Available commands:");
            fb_println!("  help                Show this help message");
            fb_println!("  clear               Clear the screen");
            fb_println!("  echo <text>         Print text to the console");
            fb_println!("  ls                  List files in VFS");
            fb_println!("  cat <path>          Print contents of a VFS file");
            fb_println!("  write <path> <text> Write text to a VFS file");
            fb_println!("  sysinfo             Show kernel and display info");
            fb_println!("  reboot              Reboot the machine");
        }
        "clear" => {
            framebuffer::clear_screen();
        }
        "echo" => {
            fb_println!("{}", args);
        }
        "ls" => {
            let fs = vfs::VFS.lock();
            let files: Vec<&str> = fs.list_files();
            if files.is_empty() {
                fb_println!("(no files)");
            } else {
                for f in files {
                    fb_println!("  {}", f);
                }
            }
        }
        "cat" => {
            if args.is_empty() {
                fb_println!("Usage: cat <path>");
                return;
            }
            let fs = vfs::VFS.lock();
            match fs.read_file(args) {
                Some(data) => match core::str::from_utf8(data) {
                    Ok(text) => fb_println!("{}", text),
                    Err(_) => fb_println!("<binary data: {} bytes>", data.len()),
                },
                None => fb_println!("cat: {}: No such file", args),
            }
        }
        "write" => {
            let mut wparts = args.splitn(2, ' ');
            let path = wparts.next().unwrap_or("");
            let content = wparts.next().unwrap_or("");
            if path.is_empty() {
                fb_println!("Usage: write <path> <text>");
                return;
            }
            vfs::VFS.lock().write_file(path, content.as_bytes());
            fb_println!("Wrote {} bytes to {}", content.len(), path);
        }
        "sysinfo" | "uname" => {
            fb_println!("Custom OS Kernel v0.1.0 (x86_64)");
            if let Some((w, h)) = framebuffer::dimensions() {
                fb_println!("Framebuffer: {}x{}", w, h);
            }
        }
        "reboot" => {
            fb_println!("Rebooting...");
            serial_println!("Rebooting via PS/2 controller...");
            unsafe {
                let mut port = Port::<u8>::new(0x64);
                port.write(0xFE);
            }
            loop {
                x86_64::instructions::hlt();
            }
        }
        _ => {
            fb_println!("Unknown command: '{}'. Type 'help' for a list.", cmd);
        }
    }
}
