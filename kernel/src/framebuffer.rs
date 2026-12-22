use crate::sync::IrqSpinLock;
use bootloader_api::info::{FrameBuffer, FrameBufferInfo, PixelFormat};
use core::fmt;
use noto_sans_mono_bitmap::{get_raster, FontWeight, RasterHeight};

const LINE_SPACING: usize = 2;
const LETTER_SPACING: usize = 0;
const BORDER_PADDING: usize = 12;
const FONT_HEIGHT: RasterHeight = RasterHeight::Size16;

pub static WRITER: IrqSpinLock<Option<FrameBufferWriter>> = IrqSpinLock::new(None);

pub fn init(framebuffer: &'static mut FrameBuffer) {
    let info = framebuffer.info();
    let buffer = framebuffer.buffer_mut();
    let mut writer = FrameBufferWriter::new(buffer, info);
    writer.clear();
    *WRITER.lock() = Some(writer);
}

pub struct FrameBufferWriter {
    framebuffer: &'static mut [u8],
    info: FrameBufferInfo,
    x_pos: usize,
    y_pos: usize,
}

impl FrameBufferWriter {
    pub fn new(framebuffer: &'static mut [u8], info: FrameBufferInfo) -> Self {
        Self {
            framebuffer,
            info,
            x_pos: BORDER_PADDING,
            y_pos: BORDER_PADDING,
        }
    }

    pub fn clear(&mut self) {
        self.x_pos = BORDER_PADDING;
        self.y_pos = BORDER_PADDING;
        for y in 0..self.info.height {
            for x in 0..self.info.width {
                self.write_pixel(x, y, 0x0a, 0x18, 0x30);
            }
        }
    }

    fn newline(&mut self) {
        let line_height = FONT_HEIGHT.val() + LINE_SPACING;
        self.y_pos += line_height;
        self.x_pos = BORDER_PADDING;
        if self.y_pos + FONT_HEIGHT.val() >= self.info.height {
            let row_bytes = self.info.stride * self.info.bytes_per_pixel;
            let scroll_bytes = line_height * row_bytes;
            let total_bytes = self.info.height * row_bytes;
            if scroll_bytes < total_bytes && total_bytes <= self.framebuffer.len() {
                self.framebuffer.copy_within(scroll_bytes..total_bytes, 0);
                for y in (self.info.height - line_height)..self.info.height {
                    for x in 0..self.info.width {
                        self.write_pixel(x, y, 0x0a, 0x18, 0x30);
                    }
                }
                self.y_pos = self.info.height - line_height;
            } else {
                self.clear();
            }
        }
    }

    pub fn write_char(&mut self, c: char) {
        match c {
            '\n' => self.newline(),
            '\r' => self.x_pos = BORDER_PADDING,
            '\t' => {
                for _ in 0..4 {
                    self.write_char(' ');
                }
            }
            '\x08' => {
                let char_width = get_raster(' ', FontWeight::Regular, FONT_HEIGHT)
                    .map(|r| r.width())
                    .unwrap_or(8);
                if self.x_pos >= BORDER_PADDING + char_width {
                    self.x_pos -= char_width;
                    let line_height = FONT_HEIGHT.val();
                    for y in 0..line_height {
                        for x in 0..char_width {
                            self.write_pixel(self.x_pos + x, self.y_pos + y, 0x0a, 0x18, 0x30);
                        }
                    }
                }
            }
            c => {
                let rendered = get_raster(c, FontWeight::Regular, FONT_HEIGHT)
                    .unwrap_or_else(|| get_raster('?', FontWeight::Regular, FONT_HEIGHT).unwrap());

                if self.x_pos + rendered.width() >= self.info.width {
                    self.newline();
                }

                for (y, row) in rendered.raster().iter().enumerate() {
                    for (x, &intensity) in row.iter().enumerate() {
                        if intensity > 0 {
                            let r = (intensity as u16 * 220 / 255) as u8;
                            let g = (intensity as u16 * 240 / 255) as u8;
                            let b = intensity;
                            self.write_pixel(self.x_pos + x, self.y_pos + y, r, g, b);
                        }
                    }
                }
                self.x_pos += rendered.width() + LETTER_SPACING;
            }
        }
    }

    fn write_pixel(&mut self, x: usize, y: usize, r: u8, g: u8, b: u8) {
        let Some(idx) = y
            .checked_mul(self.info.stride)
            .and_then(|row| row.checked_add(x))
            .and_then(|px| px.checked_mul(self.info.bytes_per_pixel))
        else {
            return;
        };
        if idx
            .checked_add(2)
            .is_none_or(|end| end >= self.framebuffer.len())
        {
            return;
        }
        match self.info.pixel_format {
            PixelFormat::Rgb => {
                self.framebuffer[idx] = r;
                self.framebuffer[idx + 1] = g;
                self.framebuffer[idx + 2] = b;
            }
            PixelFormat::Bgr => {
                self.framebuffer[idx] = b;
                self.framebuffer[idx + 1] = g;
                self.framebuffer[idx + 2] = r;
            }
            _ => {
                self.framebuffer[idx] = b;
                self.framebuffer[idx + 1] = g;
                self.framebuffer[idx + 2] = r;
            }
        }
    }
}

impl fmt::Write for FrameBufferWriter {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for c in s.chars() {
            self.write_char(c);
        }
        Ok(())
    }
}

pub fn dimensions() -> Option<(usize, usize)> {
    WRITER
        .lock()
        .as_ref()
        .map(|w| (w.info.width, w.info.height))
}

pub fn clear_screen() {
    x86_64::instructions::interrupts::without_interrupts(|| {
        if let Some(writer) = WRITER.lock().as_mut() {
            writer.clear();
        }
    });
}

pub fn _print(args: fmt::Arguments) {
    use core::fmt::Write;
    x86_64::instructions::interrupts::without_interrupts(|| {
        if let Some(writer) = WRITER.lock().as_mut() {
            writer.write_fmt(args).unwrap();
        }
    });
}

#[macro_export]
macro_rules! fb_print {
    ($($arg:tt)*) => ($crate::framebuffer::_print(format_args!($($arg)*)));
}

#[macro_export]
macro_rules! fb_println {
    () => ($crate::fb_print!("\n"));
    ($($arg:tt)*) => ($crate::fb_print!("{}\n", format_args!($($arg)*)));
}
