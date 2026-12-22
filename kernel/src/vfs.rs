use crate::sync::IrqSpinLock;
use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub static VFS: IrqSpinLock<RamFs> = IrqSpinLock::new(RamFs::new());

const MAX_VFS_BYTES: usize = 512 * 1024;
const MAX_VFS_FILES: usize = 256;

pub struct RamFs {
    files: BTreeMap<String, Vec<u8>>,
    total_bytes: usize,
}

impl RamFs {
    pub const fn new() -> Self {
        Self {
            files: BTreeMap::new(),
            total_bytes: 0,
        }
    }

    fn is_valid_path(path: &str) -> bool {
        !path.is_empty() && !path.contains("..") && !path.contains('\0')
    }

    pub fn write_file(&mut self, path: &str, data: &[u8]) {
        if !Self::is_valid_path(path) {
            return;
        }
        let is_new = !self.files.contains_key(path);
        if is_new && self.files.len() >= MAX_VFS_FILES {
            return;
        }
        let old_len = self
            .files
            .get(path)
            .map_or(0, |v| v.len().saturating_add(path.len()));
        let new_entry_len = data.len().saturating_add(path.len());
        let new_total = self
            .total_bytes
            .saturating_sub(old_len)
            .saturating_add(new_entry_len);
        if new_total > MAX_VFS_BYTES {
            return;
        }
        self.total_bytes = new_total;
        self.files.insert(path.to_string(), data.to_vec());
    }

    pub fn read_file(&self, path: &str) -> Option<&[u8]> {
        self.files.get(path).map(|v| v.as_slice())
    }

    pub fn list_files(&self) -> Vec<&str> {
        self.files.keys().map(|k| k.as_str()).collect()
    }

    #[allow(dead_code)]
    pub fn load_sector_as_file(&mut self, path: &str, lba: u32) -> Result<(), &'static str> {
        let mut buf = [0u8; 512];
        crate::ata::read_sector(lba, &mut buf)?;
        self.write_file(path, &buf);
        Ok(())
    }
}
