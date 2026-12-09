//! recinit CLI - Rootless initramfs builder for Linux.
//!
//! Build initramfs images without root privileges or external tools like dracut.

use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

use recinit::{build_install_initramfs, build_tiny_initramfs, InstallConfig, TinyConfig, DEFAULT_GZIP_LEVEL};

#[derive(Parser)]
#[command(name = "recinit")]
#[command(about = "Rootless initramfs builder for Linux")]
#[command(version)]
#[command(after_help = "Build an initramfs for an installed system:\n  recinit build-install --rootfs /mnt --busybox /path/to/busybox-static \\\n    --modules-dir /mnt/usr/lib/modules/<KERNEL-VERSION> --output initramfs-installed.img\n\nUse build-tiny for live ISO boot and build-install for an installed system.\nThe module tree must match the kernel you will boot. No root privileges needed.\nRun 'recinit <command> --help' for the required inputs.")]
struct Cli {
    /// Quiet mode (suppress progress messages)
    #[arg(short, long, global = true)]
    quiet: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Build a tiny initramfs for live ISO boot
    BuildTiny {
        /// The kernel's module tree (e.g., /lib/modules/6.12.0)
        #[arg(long)]
        modules_dir: PathBuf,

        /// Path to static busybox binary
        #[arg(long)]
        busybox: PathBuf,

        /// Output path for initramfs
        #[arg(short, long, default_value = "initramfs.cpio.gz")]
        output: PathBuf,

        /// ISO volume label the init looks for to find the boot media
        /// (the variant's `identity.iso_label`)
        #[arg(long)]
        iso_label: String,

        /// The line the init prints first
        #[arg(long, default_value = "initramfs starting...")]
        boot_banner: String,

        /// Gzip compression level (1-9)
        #[arg(long, default_value_t = DEFAULT_GZIP_LEVEL)]
        gzip_level: u32,

        /// Build a test initramfs: its init copies this tree into the live
        /// root and imports the BOOT_INJECT payload. Leave it out for
        /// release media.
        #[arg(long)]
        test_hooks: Option<PathBuf>,

        /// An uncompressed early-microcode cpio archive, checked for the two
        /// vendor blobs and written in front of the gzip stream so the kernel
        /// loads microcode first. Leave it out for an image without
        /// microcode (the builder passes the archive it assembles).
        #[arg(long)]
        microcode: Option<PathBuf>,
    },

    /// Build the busybox initramfs that boots an installed system (either distro)
    BuildInstall {
        /// The installed system's rootfs (fsck and blkid come from it)
        #[arg(long)]
        rootfs: PathBuf,

        /// Path to static busybox binary
        #[arg(long)]
        busybox: PathBuf,

        /// The kernel's module tree (e.g., <rootfs>/usr/lib/modules/6.12.0)
        #[arg(long)]
        modules_dir: PathBuf,

        /// Output path for initramfs
        #[arg(short, long, default_value = recinit::live::INITRAMFS_INSTALLED_FILENAME)]
        output: PathBuf,

        /// Gzip compression level (1-9)
        #[arg(long, default_value_t = DEFAULT_GZIP_LEVEL)]
        gzip_level: u32,

        /// An uncompressed early-microcode cpio archive, checked for the two
        /// vendor blobs and written in front of the gzip stream so the kernel
        /// loads microcode first. Leave it out for an image without
        /// microcode (the builder passes the archive it assembles).
        #[arg(long)]
        microcode: Option<PathBuf>,
    },
}

/// Read and check `--microcode`, or say on stderr that the image carries no
/// early microcode.
fn load_microcode(path: Option<PathBuf>) -> Result<Option<Vec<u8>>> {
    match path {
        Some(path) => Ok(Some(recinit::microcode::read_archive(&path)?)),
        None => {
            eprintln!("no --microcode: the image carries no early CPU microcode");
            Ok(None)
        }
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let verbose = !cli.quiet;

    match cli.command {
        Commands::BuildTiny {
            modules_dir,
            busybox,
            output,
            iso_label,
            boot_banner,
            gzip_level,
            test_hooks,
            microcode,
        } => build_tiny_initramfs(
            &TinyConfig {
                modules_dir,
                busybox_path: busybox,
                output,
                iso_label,
                boot_banner,
                gzip_level,
                test_hooks,
                microcode: load_microcode(microcode)?,
            },
            verbose,
        ),
        Commands::BuildInstall {
            rootfs,
            busybox,
            modules_dir,
            output,
            gzip_level,
            microcode,
        } => build_install_initramfs(
            &InstallConfig {
                rootfs,
                busybox_path: busybox,
                modules_dir,
                output,
                gzip_level,
                microcode: load_microcode(microcode)?,
            },
            verbose,
        ),
    }
}
