use alloc::collections::BTreeMap;
use core::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceKind {
    Vfs,
    Pipe,
    IoPort,
    Thread,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permissions(u8);

impl Permissions {
    pub const READ: Self = Self(1 << 0);
    pub const WRITE: Self = Self(1 << 1);
    pub const EXEC: Self = Self(1 << 2);
    pub const ADMIN: Self = Self(1 << 3);

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct CapId {
    id: u64,
    generation: u32,
}

impl CapId {
    fn new(generation: u32) -> Self {
        static NEXT_CAP: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT_CAP.fetch_add(1, Ordering::Relaxed),
            generation,
        }
    }

    pub(crate) const fn from_raw(raw: u64) -> Self {
        Self {
            id: raw,
            generation: 0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CapEntry {
    pub kind: ResourceKind,
    pub perms: Permissions,
    pub generation: u32,
}

/// Per-task capability table for enforcing least-privilege access control.
pub struct CapTable {
    entries: BTreeMap<u64, CapEntry>,
    next_gen: u32,
}

impl CapTable {
    pub const fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            next_gen: 1,
        }
    }

    /// Grants a new capability for `kind` with `perms` and returns its [`CapId`].
    pub(crate) fn grant(&mut self, kind: ResourceKind, perms: Permissions) -> CapId {
        let gen = self.next_gen;
        self.next_gen = self.next_gen.wrapping_add(1).max(1);
        let cap = CapId::new(gen);
        self.entries.insert(
            cap.id,
            CapEntry {
                kind,
                perms,
                generation: gen,
            },
        );
        cap
    }

    /// Verifies that `id` exists, matches `kind` and `generation`, and has all `required` permissions.
    pub fn check(&self, id: CapId, kind: ResourceKind, required: Permissions) -> bool {
        self.entries.get(&id.id).is_some_and(|e| {
            e.generation == id.generation && e.kind == kind && e.perms.contains(required)
        })
    }

    /// Revokes the capability `id`.
    pub fn revoke(&mut self, id: CapId) -> bool {
        self.entries
            .get(&id.id)
            .is_some_and(|e| e.generation == id.generation)
            && self.entries.remove(&id.id).is_some()
    }
}
