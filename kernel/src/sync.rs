use core::ops::{Deref, DerefMut};
use spin::{Mutex, MutexGuard};
use x86_64::instructions::interrupts;

const DEADLOCK_SPIN_LIMIT: usize = 10_000_000;

/// An IRQ-safe spinlock that disables interrupts while held and panics
/// if spinning exceeds [`DEADLOCK_SPIN_LIMIT`] iterations.
pub struct IrqSpinLock<T> {
    inner: Mutex<T>,
}

impl<T> IrqSpinLock<T> {
    /// Creates a new `IrqSpinLock` wrapping `value`.
    pub const fn new(value: T) -> Self {
        Self {
            inner: Mutex::new(value),
        }
    }

    /// Disables interrupts, acquires the lock, and returns a guard that
    /// restores the previous interrupt state on drop.
    pub fn lock(&self) -> IrqSpinLockGuard<'_, T> {
        let was_enabled = interrupts::are_enabled();
        if was_enabled {
            interrupts::disable();
        }

        for _ in 0..DEADLOCK_SPIN_LIMIT {
            if let Some(guard) = self.inner.try_lock() {
                return IrqSpinLockGuard {
                    guard: Some(guard),
                    was_enabled,
                };
            }
            core::hint::spin_loop();
        }

        if was_enabled {
            interrupts::enable();
        }
        panic!("Potential deadlock detected while acquiring IrqSpinLock");
    }
}

/// RAII guard for [`IrqSpinLock`] that releases the lock and restores
/// the previous interrupt state when dropped.
pub struct IrqSpinLockGuard<'a, T> {
    guard: Option<MutexGuard<'a, T>>,
    was_enabled: bool,
}

impl<T> Deref for IrqSpinLockGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        self.guard
            .as_ref()
            .expect("IrqSpinLockGuard already dropped")
    }
}

impl<T> DerefMut for IrqSpinLockGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.guard
            .as_mut()
            .expect("IrqSpinLockGuard already dropped")
    }
}

impl<T> Drop for IrqSpinLockGuard<'_, T> {
    fn drop(&mut self) {
        // Drop the inner MutexGuard before re-enabling interrupts.
        drop(self.guard.take());
        if self.was_enabled {
            interrupts::enable();
        }
    }
}
