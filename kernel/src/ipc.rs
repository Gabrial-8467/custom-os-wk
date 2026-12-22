use alloc::collections::VecDeque;
use core::sync::atomic::{AtomicBool, Ordering};

use crate::sync::IrqSpinLock;

const DEFAULT_PIPE_CAPACITY: usize = 4096;
const MAX_PIPE_CAPACITY: usize = 64 * 1024;

/// A bounded, IRQ-safe byte pipe for inter-task/inter-thread communication.
pub struct Pipe {
    buffer: IrqSpinLock<VecDeque<u8>>,
    capacity: usize,
    closed: AtomicBool,
}

impl Pipe {
    /// Creates a new `Pipe` with [`DEFAULT_PIPE_CAPACITY`].
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_PIPE_CAPACITY)
    }

    /// Creates a new `Pipe` with the given byte capacity.
    pub fn with_capacity(capacity: usize) -> Self {
        let bounded = capacity.min(MAX_PIPE_CAPACITY);
        Self {
            buffer: IrqSpinLock::new(VecDeque::with_capacity(bounded)),
            capacity: bounded,
            closed: AtomicBool::new(false),
        }
    }

    /// Writes up to `data.len()` bytes into the pipe, returning the number of bytes written.
    pub fn write(&self, data: &[u8]) -> Result<usize, &'static str> {
        if self.closed.load(Ordering::Acquire) {
            return Err("Pipe is closed");
        }
        let mut buf = self.buffer.lock();
        let available = self.capacity.saturating_sub(buf.len());
        let to_write = data.len().min(available);
        for &byte in &data[..to_write] {
            buf.push_back(byte);
        }
        Ok(to_write)
    }

    /// Reads up to `out.len()` bytes from the pipe, returning the number of bytes read.
    pub fn read(&self, out: &mut [u8]) -> usize {
        let mut buf = self.buffer.lock();
        let to_read = out.len().min(buf.len());
        for slot in &mut out[..to_read] {
            *slot = buf.pop_front().unwrap();
        }
        to_read
    }

    /// Closes the pipe so no further writes are accepted.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }

    /// Returns `true` if the pipe has been closed.
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }
}
