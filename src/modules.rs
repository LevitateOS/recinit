//! Kernel modules, resolved through the kernel's own `depmod` metadata.
//!
//! Module names are looked up in `modules.dep` (which gives each module's
//! file and dependencies) and `modules.builtin`; dependencies come first, and
//! a name the kernel has neither as a module nor built in is an error.

use anyhow::{bail, Context, Result};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;


/// Kernel modules for live ISO boot (busybox initramfs).
///
/// These modules enable booting from CD/USB and mounting the EROFS rootfs.
/// Order does not matter: recinit loads dependencies first.
///
/// EROFS is built into the kernel (CONFIG_EROFS_FS=y), so it is not listed.
pub const LIVE_MODULES: &[&str] = &[
    // Virtio core (QEMU)
    "virtio",
    "virtio_ring",
    "virtio_pci",
    // SCSI core (dependency for sr_mod, sd_mod, virtio_scsi)
    "scsi_mod",
    // CDROM/SCSI for ISO mount
    "cdrom",
    "sr_mod",
    "sd_mod",
    "virtio_scsi",
    "isofs",
    // SATA/AHCI (traditional drives)
    "libata",
    "libahci",
    "ahci",
    // Virtio block (QEMU virtual disks)
    "virtio_blk",
    // Loop device and overlay (for EROFS + overlay boot)
    "loop",
    "overlay",
];

/// Kernel modules for installed system boot (busybox initramfs).
///
/// Storage drivers and the filesystems recpart creates (ext4, vfat), so the
/// root and the ESP mount on any hardware (NVMe, SATA, USB, virtio). Order
/// does not matter: recinit loads dependencies first. dm-crypt needs no
/// module: it is built into the kernel, and the unlock uses the rootfs's
/// `cryptsetup`, copied into the initramfs with its libraries. No LVM/xfs/
/// btrfs modules: nothing in the initramfs or the installer uses them.
pub const INSTALL_STORAGE_MODULES: &[&str] = &[
    // Virtio core (QEMU support)
    "virtio",
    "virtio_ring",
    "virtio_pci",
    "virtio_scsi",
    "virtio_blk",
    // SCSI core
    "scsi_mod",
    "sd_mod",
    // NVMe (modern SSDs)
    "nvme-core",
    "nvme",
    // SATA/AHCI (traditional drives)
    "libata",
    "libahci",
    "ahci",
    "ata_piix",
    // USB Storage
    "usb-common",
    "usbcore",
    "xhci-hcd",
    "xhci-pci",
    "ehci-hcd",
    "ehci-pci",
    "usb-storage",
    // Filesystems
    "ext4",
    "fat",
    "vfat",
    "nls_cp437",
    "nls_iso8859-1",
    "nls_utf8",
];

/// Special keyboard drivers loaded lazily only when a LUKS passphrase prompt
/// is shown (plain installs never pay these module loads or bus probes).
///
/// The prompt needs a keyboard before the root's own modules are there. i8042,
/// USB HID and hid-generic are built in; the keyboards listed here are the ones
/// hid-generic leaves to their own driver when the kernel has it
/// (drivers/hid/hid-quirks.c, `hid_have_special_driver`), and the keyboards on
/// an I2C bus and of a Hyper-V machine.
pub const LUKS_KEYBOARD_MODULES: &[&str] = &[
    "hid-asus",
    "hid-elan",
    "hid-lenovo",
    "hid-rmi",
    "i2c-hid-acpi",
    "hyperv-keyboard",
];

/// A kernel's module tree, `/lib/modules/<release>`.
pub struct KernelModules {
    dir: PathBuf,
    release: String,
    /// Module name → (file relative to `dir`, dependency files).
    deps: HashMap<String, (String, Vec<String>)>,
    builtin: HashSet<String>,
}

/// The module files to install, dependencies first, and the names the kernel
/// already has built in.
pub struct Resolved {
    pub files: Vec<String>,
    pub builtin: Vec<String>,
}

/// `kernel/fs/ext4/ext4.ko.xz` → `ext4`; `-` and `_` are the same to the kernel.
fn module_name(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    let stem = file.split(".ko").next().unwrap_or(file);
    stem.replace('-', "_")
}

fn validate_module_rel_path(path: &str) -> Result<()> {
    use std::path::Component;
    if path.is_empty() || path.starts_with('/') {
        bail!("unsafe module path '{path}' in modules.dep");
    }
    for comp in Path::new(path).components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!("unsafe module path '{path}' in modules.dep");
            }
        }
    }
    Ok(())
}

impl KernelModules {
    pub fn open(dir: &Path) -> Result<Self> {
        let release = dir
            .file_name()
            .and_then(|n| n.to_str())
            .with_context(|| format!("cannot tell the kernel release from {}", dir.display()))?
            .to_string();
        let read = |name: &str| {
            fs::read_to_string(dir.join(name)).with_context(|| {
                format!(
                    "{} has no {name}; pass a depmod'ed /lib/modules/<release> directory",
                    dir.display()
                )
            })
        };
        let mut deps = HashMap::new();
        for line in read("modules.dep")?.lines() {
            let Some((file, rest)) = line.split_once(':') else {
                continue;
            };
            let file = file.trim();
            validate_module_rel_path(file)?;
            let mut requires = Vec::new();
            for dep in rest.split_whitespace() {
                validate_module_rel_path(dep)?;
                requires.push(dep.to_string());
            }
            deps.insert(module_name(file), (file.to_string(), requires));
        }
        let builtin = read("modules.builtin")?
            .lines()
            .map(module_name)
            .collect();
        Ok(Self {
            dir: dir.to_path_buf(),
            release,
            deps,
            builtin,
        })
    }

    pub fn release(&self) -> &str {
        &self.release
    }

    pub fn resolve(&self, names: &[String]) -> Result<Resolved> {
        let by_file: HashMap<&str, &Vec<String>> = self
            .deps
            .values()
            .map(|(file, requires)| (file.as_str(), requires))
            .collect();
        let mut files = Vec::new();
        let mut builtin = Vec::new();
        let mut missing = Vec::new();
        let mut seen = HashSet::new();
        fn visit(
            file: &str,
            by_file: &HashMap<&str, &Vec<String>>,
            seen: &mut HashSet<String>,
            files: &mut Vec<String>,
        ) {
            if !seen.insert(file.to_string()) {
                return;
            }
            if let Some(requires) = by_file.get(file) {
                for dep in requires.iter() {
                    visit(dep, by_file, seen, files);
                }
            }
            files.push(file.to_string());
        }
        for name in names {
            let key = name.replace('-', "_");
            if let Some((file, _)) = self.deps.get(&key) {
                visit(file, &by_file, &mut seen, &mut files);
            } else if self.builtin.contains(&key) {
                builtin.push(name.clone());
            } else {
                missing.push(name.clone());
            }
        }
        if !missing.is_empty() {
            bail!(
                "kernel {} has neither a module nor a built-in for: {}",
                self.release,
                missing.join(", ")
            );
        }
        Ok(Resolved { files, builtin })
    }

    /// Copy the resolved module files and the depmod metadata into
    /// `<root>/<modules_dir>/<release>` (`lib/modules` on the live image,
    /// `usr/lib/modules` on the merged-usr install image). With `decompress`,
    /// compressed modules are stored as plain `.ko` so a bare `insmod` can
    /// load them.
    pub fn install(
        &self,
        resolved: &Resolved,
        root: &Path,
        modules_dir: &str,
        decompress: bool,
    ) -> Result<Vec<String>> {
        let dst_dir = root.join(modules_dir).join(&self.release);
        fs::create_dir_all(&dst_dir)?;
        let mut installed = Vec::new();
        for file in &resolved.files {
            let src = self.dir.join(file);
            let target = if decompress { plain_name(file) } else { file.clone() };
            let dst = dst_dir.join(&target);
            fs::create_dir_all(dst.parent().unwrap())?;
            if decompress && target != *file {
                decompress_to(&src, &dst)?;
            } else {
                fs::copy(&src, &dst).with_context(|| format!("copying {}", src.display()))?;
            }
            installed.push(target);
        }
        // Neither init_tiny nor init_installed runs modprobe; both insmod
        // explicit paths from BOOT_MODULE_PATHS, so modules.* metadata
        // (~2.1-2.2 MiB uncompressed) is never read in the initramfs.
        Ok(installed)
    }
}

fn plain_name(file: &str) -> String {
    match file.find(".ko") {
        Some(i) => format!("{}.ko", &file[..i]),
        None => file.to_string(),
    }
}

fn decompress_to(src: &Path, dst: &Path) -> Result<()> {
    let ext = src.extension().and_then(|e| e.to_str());
    match ext {
        Some("zst") => {
            let input = std::io::BufReader::new(
                fs::File::open(src).with_context(|| format!("opening {}", src.display()))?,
            );
            let mut output = std::io::BufWriter::new(
                fs::File::create(dst).with_context(|| format!("creating {}", dst.display()))?,
            );
            zstd::stream::copy_decode(input, &mut output)
                .with_context(|| format!("decompressing {}", src.display()))?;
            use std::io::Write;
            output.flush()?;
            return Ok(());
        }
        Some("gz") => {
            let input = std::io::BufReader::new(
                fs::File::open(src).with_context(|| format!("opening {}", src.display()))?,
            );
            let mut decoder = flate2::bufread::GzDecoder::new(input);
            let mut output = std::io::BufWriter::new(
                fs::File::create(dst).with_context(|| format!("creating {}", dst.display()))?,
            );
            std::io::copy(&mut decoder, &mut output)
                .with_context(|| format!("decompressing {}", src.display()))?;
            use std::io::Write;
            output.flush()?;
            return Ok(());
        }
        Some("xz") => {}
        other => bail!("unknown module compression {other:?} for {}", src.display()),
    }
    let output = Command::new("xz")
        .args(["-dc", "--"])
        .arg(src)
        .output()
        .with_context(|| format!("running xz to decompress {}", src.display()))?;
    if !output.status.success() {
        bail!(
            "xz failed on {}: {}",
            src.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    fs::write(dst, output.stdout)?;
    Ok(())
}

/// Install `names` (and their dependencies) decompressed under
/// `<root>/<modules_dir>/<release>`, for busybox `insmod`, and return the
/// init template values that load them in dependency order.
pub fn install_boot_modules(
    kernel_dir: &Path,
    names: &[&str],
    root: &Path,
    modules_dir: &str,
    verbose: bool,
) -> Result<Vec<(String, String)>> {
    let kernel = KernelModules::open(kernel_dir)?;
    let resolved = kernel.resolve(&names.iter().map(|m| m.to_string()).collect::<Vec<_>>())?;
    let paths = kernel.install(&resolved, root, modules_dir, true)?;
    if verbose {
        println!(
            "  {} boot modules installed, {} built into kernel {}",
            paths.len(),
            resolved.builtin.len(),
            kernel.release()
        );
    }
    Ok(vec![
        ("KERNEL_RELEASE".to_string(), kernel.release().to_string()),
        ("BOOT_MODULE_PATHS".to_string(), paths.join(" ")),
    ])
}

/// Install `storage` modules for early boot and `lazy_keyboards` modules for
/// on-demand loading at a LUKS passphrase prompt.
pub fn install_split_boot_modules(
    kernel_dir: &Path,
    storage: &[&str],
    lazy_keyboards: &[&str],
    root: &Path,
    modules_dir: &str,
    verbose: bool,
) -> Result<Vec<(String, String)>> {
    let kernel = KernelModules::open(kernel_dir)?;
    let storage_res = kernel.resolve(&storage.iter().map(|m| m.to_string()).collect::<Vec<_>>())?;
    let storage_paths = kernel.install(&storage_res, root, modules_dir, true)?;
    let kbd_res =
        kernel.resolve(&lazy_keyboards.iter().map(|m| m.to_string()).collect::<Vec<_>>())?;
    let kbd_paths = kernel.install(&kbd_res, root, modules_dir, true)?;
    if verbose {
        println!(
            "  {} boot + {} lazy keyboard modules installed, {} built into kernel {}",
            storage_paths.len(),
            kbd_paths.len(),
            storage_res.builtin.len() + kbd_res.builtin.len(),
            kernel.release()
        );
    }
    Ok(vec![
        ("KERNEL_RELEASE".to_string(), kernel.release().to_string()),
        ("BOOT_MODULE_PATHS".to_string(), storage_paths.join(" ")),
        (
            "LUKS_KEYBOARD_MODULE_PATHS".to_string(),
            kbd_paths.join(" "),
        ),
    ])
}
