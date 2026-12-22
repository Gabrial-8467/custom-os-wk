use crate::sync::IrqSpinLock;
use x86_64::instructions::port::Port;

static MOUSE_STATE: IrqSpinLock<MouseState> = IrqSpinLock::new(MouseState {
    cycle: 0,
    bytes: [0; 3],
    x: 640,
    y: 360,
});

struct MouseState {
    cycle: u8,
    bytes: [u8; 3],
    x: i32,
    y: i32,
}

unsafe fn wait_write() {
    let mut status_port = Port::<u8>::new(0x64);
    for _ in 0..100_000 {
        if (status_port.read() & 0x02) == 0 {
            return;
        }
    }
}

unsafe fn wait_read() {
    let mut status_port = Port::<u8>::new(0x64);
    for _ in 0..100_000 {
        if (status_port.read() & 0x01) != 0 {
            return;
        }
    }
}

unsafe fn write_mouse(val: u8) {
    let mut cmd_port = Port::<u8>::new(0x64);
    let mut data_port = Port::<u8>::new(0x60);
    wait_write();
    cmd_port.write(0xD4);
    wait_write();
    data_port.write(val);
}

pub fn init() {
    unsafe {
        let mut cmd_port = Port::<u8>::new(0x64);
        let mut data_port = Port::<u8>::new(0x60);

        // Enable auxiliary (mouse) device
        wait_write();
        cmd_port.write(0xA8);

        // Enable IRQ12 in controller command byte
        wait_write();
        cmd_port.write(0x20);
        wait_read();
        let status = data_port.read() | 0x02;
        wait_write();
        cmd_port.write(0x60);
        wait_write();
        data_port.write(status);

        // Use default settings and enable packet streaming
        write_mouse(0xF6);
        wait_read();
        let _ = data_port.read();

        write_mouse(0xF4);
        wait_read();
        let _ = data_port.read();
    }
}

pub fn handle_byte(byte: u8) -> Option<(i32, i32, bool)> {
    let mut state = MOUSE_STATE.lock();
    match state.cycle {
        0 => {
            if (byte & 0x08) != 0 {
                state.bytes[0] = byte;
                state.cycle = 1;
            }
            None
        }
        1 => {
            state.bytes[1] = byte;
            state.cycle = 2;
            None
        }
        _ => {
            state.bytes[2] = byte;
            state.cycle = 0;

            let dx = state.bytes[1] as i8 as i32;
            let dy = state.bytes[2] as i8 as i32;
            let left_click = (state.bytes[0] & 0x01) != 0;

            let (width, height) = crate::framebuffer::dimensions().unwrap_or((1280, 720));
            let max_x = (width as i32).saturating_sub(1).max(0);
            let max_y = (height as i32).saturating_sub(1).max(0);

            state.x = (state.x + dx).clamp(0, max_x);
            state.y = (state.y - dy).clamp(0, max_y);

            Some((state.x, state.y, left_click))
        }
    }
}
