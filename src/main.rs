use std::path::PathBuf;
use std::process::Command;

fn main() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let kernel_manifest = manifest_dir.join("kernel/Cargo.toml");

    let status = Command::new("cargo")
        .args([
            "build",
            "--manifest-path",
            kernel_manifest.to_str().unwrap(),
            "--target",
            "x86_64-unknown-none",
        ])
        .status()
        .expect("Failed to build kernel");
    assert!(status.success(), "Kernel build failed");

    let kernel_bin = manifest_dir.join("target/x86_64-unknown-none/debug/kernel");
    let bios_image = manifest_dir.join("target/custom-os-bios.img");

    bootloader::BiosBoot::new(&kernel_bin)
        .create_disk_image(&bios_image)
        .expect("Failed to create BIOS disk image");

    let mut qemu = Command::new("qemu-system-x86_64");
    qemu.arg("-drive")
        .arg(format!("format=raw,file={}", bios_image.display()));
    qemu.arg("-serial").arg("stdio");

    let status = qemu.status().expect("Failed to start QEMU");
    std::process::exit(status.code().unwrap_or(1));
}
