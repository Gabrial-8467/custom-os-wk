use crate::sync::IrqSpinLock;
use x86_64::instructions::port::Port;

static ATA_LOCK: IrqSpinLock<()> = IrqSpinLock::new(());

const ATA_PRIMARY_IO: u16 = 0x1F0;
const ATA_PRIMARY_ALT_STATUS: u16 = 0x3F6;
const ATA_STATUS_BSY: u8 = 0x80;
const ATA_STATUS_DRQ: u8 = 0x08;

unsafe fn ata_io_wait() {
    let mut alt_status = Port::<u8>::new(ATA_PRIMARY_ALT_STATUS);
    for _ in 0..4 {
        let _ = alt_status.read();
    }
}

pub fn read_sector(lba: u32, buffer: &mut [u8; 512]) -> Result<(), &'static str> {
    if lba > 0x0FFF_FFFF {
        return Err("LBA28 out of range");
    }
    let _guard = ATA_LOCK.lock();
    unsafe {
        let mut drive_port = Port::<u8>::new(ATA_PRIMARY_IO + 6);
        let mut sector_count_port = Port::<u8>::new(ATA_PRIMARY_IO + 2);
        let mut lba_low_port = Port::<u8>::new(ATA_PRIMARY_IO + 3);
        let mut lba_mid_port = Port::<u8>::new(ATA_PRIMARY_IO + 4);
        let mut lba_high_port = Port::<u8>::new(ATA_PRIMARY_IO + 5);
        let mut command_port = Port::<u8>::new(ATA_PRIMARY_IO + 7);
        let mut data_port = Port::<u16>::new(ATA_PRIMARY_IO);

        drive_port.write(0xE0 | ((lba >> 24) & 0x0F) as u8);
        ata_io_wait();
        sector_count_port.write(1);
        lba_low_port.write((lba & 0xFF) as u8);
        lba_mid_port.write(((lba >> 8) & 0xFF) as u8);
        lba_high_port.write(((lba >> 16) & 0xFF) as u8);
        command_port.write(0x20); // READ SECTORS

        // Wait for BSY to clear and DRQ to set
        for _ in 0..1_000_000 {
            let status = command_port.read();
            if (status & 0x01) != 0 || (status & 0x20) != 0 {
                return Err("ATA drive error");
            }
            if (status & ATA_STATUS_BSY) == 0 && (status & ATA_STATUS_DRQ) != 0 {
                for i in 0..256 {
                    let word = data_port.read();
                    buffer[i * 2] = (word & 0xFF) as u8;
                    buffer[i * 2 + 1] = (word >> 8) as u8;
                }
                return Ok(());
            }
        }
    }

    Err("ATA read timeout")
}

#[allow(dead_code)]
pub fn read_sectors(start_lba: u32, count: u8, buffer: &mut [u8]) -> Result<(), &'static str> {
    let end_lba = start_lba.checked_add(count as u32).ok_or("LBA overflow")?;
    if end_lba > 0x1000_0000 {
        return Err("LBA28 out of range");
    }
    if buffer.len() < (count as usize) * 512 {
        return Err("Buffer too small");
    }
    let mut sector = [0u8; 512];
    for i in 0..count {
        read_sector(start_lba + i as u32, &mut sector)?;
        let offset = (i as usize) * 512;
        buffer[offset..offset + 512].copy_from_slice(&sector);
    }
    Ok(())
}

/// Writes a single 512-byte sector to the primary ATA drive using PIO mode.
#[allow(dead_code)]
pub fn write_sector(lba: u32, buffer: &[u8; 512]) -> Result<(), &'static str> {
    if lba > 0x0FFF_FFFF {
        return Err("LBA28 out of range");
    }
    let _guard = ATA_LOCK.lock();
    unsafe {
        let mut drive_port = Port::<u8>::new(ATA_PRIMARY_IO + 6);
        let mut sector_count_port = Port::<u8>::new(ATA_PRIMARY_IO + 2);
        let mut lba_low_port = Port::<u8>::new(ATA_PRIMARY_IO + 3);
        let mut lba_mid_port = Port::<u8>::new(ATA_PRIMARY_IO + 4);
        let mut lba_high_port = Port::<u8>::new(ATA_PRIMARY_IO + 5);
        let mut command_port = Port::<u8>::new(ATA_PRIMARY_IO + 7);
        let mut data_port = Port::<u16>::new(ATA_PRIMARY_IO);

        drive_port.write(0xE0 | ((lba >> 24) & 0x0F) as u8);
        ata_io_wait();
        sector_count_port.write(1);
        lba_low_port.write((lba & 0xFF) as u8);
        lba_mid_port.write(((lba >> 8) & 0xFF) as u8);
        lba_high_port.write(((lba >> 16) & 0xFF) as u8);
        command_port.write(0x30); // WRITE SECTORS

        for _ in 0..1_000_000 {
            let status = command_port.read();
            if (status & 0x01) != 0 || (status & 0x20) != 0 {
                return Err("ATA drive error");
            }
            if (status & ATA_STATUS_BSY) == 0 && (status & ATA_STATUS_DRQ) != 0 {
                for i in 0..256 {
                    let word = (buffer[i * 2] as u16) | ((buffer[i * 2 + 1] as u16) << 8);
                    data_port.write(word);
                }
                command_port.write(0xE7); // CACHE FLUSH
                for _ in 0..1_000_000 {
                    if (command_port.read() & ATA_STATUS_BSY) == 0 {
                        return Ok(());
                    }
                }
                return Err("ATA cache flush timeout");
            }
        }
    }

    Err("ATA write timeout")
}

#[allow(dead_code)]
pub fn write_sectors(start_lba: u32, count: u8, buffer: &[u8]) -> Result<(), &'static str> {
    let end_lba = start_lba.checked_add(count as u32).ok_or("LBA overflow")?;
    if end_lba > 0x1000_0000 {
        return Err("LBA28 out of range");
    }
    if buffer.len() < (count as usize) * 512 {
        return Err("Buffer too small");
    }
    let mut sector = [0u8; 512];
    for i in 0..count {
        let offset = (i as usize) * 512;
        sector.copy_from_slice(&buffer[offset..offset + 512]);
        write_sector(start_lba + i as u32, &sector)?;
    }
    Ok(())
}
