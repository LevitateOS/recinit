//! The busybox initramfs that boots an installed system, for either distro:
//! busybox, the storage modules, root's fsck and blkid taken from the rootfs
//! with their libraries (found through each binary's own ELF interpreter, so
//! any libc works), and an init script rendered from
//! `templates/init_installed.template`. It knows nothing of the installed
//! system's init.

use anyhow::{bail, Context, Result};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::busybox::setup_busybox;
use crate::cpio::build_archive;
use crate::elf::{copy_preserving, find_library, get_all_dependencies, interpreter, resolve_in};
use crate::modules::{install_boot_modules, INSTALL_MODULES};
use crate::tiny::write_init;

#[derive(Debug, Clone)]
pub struct InstallConfig {
    /// The installed system's rootfs tree (fsck and blkid come from it).
    pub rootfs: PathBuf,

    /// Static busybox binary
    pub busybox_path: PathBuf,

    /// The kernel's module tree, `<rootfs>/usr/lib/modules/<release>`
    pub modules_dir: PathBuf,

    pub output: PathBuf,

    /// Gzip compression level (1-9)
    pub gzip_level: u32,

    /// The early-microcode archive, written uncompressed in front of the gzip
    /// stream so the kernel loads it first. None for an image without
    /// microcode (the builder passes the bytes it assembled from the
    /// variant's microcode packages).
    pub microcode: Option<Vec<u8>>,
}

/// The installed init template shipped with recinit.
pub const INSTALLED_TEMPLATE: &str = include_str!("../templates/init_installed.template");

/// Where the archive keeps the kernel modules (merged-usr layout).
const MODULES_DIR: &str = "usr/lib/modules";

/// Directories the archive holds (the live protocol's mount points that the
/// installed init uses, under the merged-usr layout).
pub const INSTALL_DIRS: &[&str] = &[
    "dev",
    "proc",
    "sys",
    "tmp",
    "newroot",
    "usr/bin",
    "usr/sbin",
    "usr/lib",
    "usr/lib64",
];

/// Programs the init runs from the rootfs, installed at `usr/sbin/<name>`
/// with their libraries. `blkid` must be util-linux's: busybox's cannot
/// read `PARTUUID`. `cryptsetup` unlocks LUKS2 containers at boot; the
/// kernel's dm-crypt is built in, so no module is listed for it.
pub const ROOTFS_TOOLS: &[&str] = &["blkid", "e2fsck", "cryptsetup"];

/// Busybox applets the installed init runs (`loadkmap` loads the console
/// keymap for the passphrase prompt).
pub const INSTALL_INIT_APPLETS: &[&str] = &[
    "sh",
    "mount",
    "insmod",
    "cat",
    "echo",
    "head",
    "tr",
    "sleep",
    "sync",
    "reboot",
    "chroot",
    "switch_root",
    "mkdir",
    "cp",
    "mv",
    "rm",
    "chmod",
    "blockdev",
    "readlink",
    "ls",
    "uname",
    "printf",
    "wc",
    "timeout",
    "grep",
    "umount",
    "sed",
    "loadkmap",
    "kill",
];

pub fn build_install_initramfs(config: &InstallConfig, verbose: bool) -> Result<()> {
    if verbose {
        println!("=== Building Install Initramfs ===\n");
    }
    if !config.rootfs.is_dir() {
        bail!("rootfs directory not found at {}", config.rootfs.display());
    }

    build_archive(&config.output, config.gzip_level, |root| {
        for dir in INSTALL_DIRS {
            fs::create_dir_all(root.join(dir))?;
        }
        for link in ["bin", "sbin", "lib"] {
            std::os::unix::fs::symlink(format!("usr/{link}"), root.join(link))?;
        }
        // Where an x86_64 glibc loader and libraries live.
        std::os::unix::fs::symlink("usr/lib64", root.join("lib64"))?;

        for tool in ROOTFS_TOOLS {
            install_tool(&config.rootfs, tool, root)?;
        }
        install_keymaps(&config.rootfs, root, verbose)?;
        // Last, so busybox only fills in what the rootfs tools do not provide.
        let applets = setup_busybox(&config.busybox_path, root)?;
        let missing: Vec<&str> = INSTALL_INIT_APPLETS
            .iter()
            .copied()
            .filter(|a| !applets.iter().any(|have| have == a))
            .collect();
        if !missing.is_empty() {
            bail!(
                "{} lacks applets the installed init runs: {}",
                config.busybox_path.display(),
                missing.join(", ")
            );
        }

        let mut vars = install_boot_modules(
            &config.modules_dir,
            INSTALL_MODULES,
            root,
            MODULES_DIR,
            verbose,
        )?;
        vars.extend([
            ("MODULES_DIR".to_string(), format!("/{MODULES_DIR}")),
            (
                "BOOT_BANNER".to_string(),
                "installed system initramfs starting...".to_string(),
            ),
            (
                "IMMUTABLE_OPTION".to_string(),
                crate::installed::IMMUTABLE_OPTION.to_string(),
            ),
            (
                "IMMUTABLE_CONFIG".to_string(),
                crate::installed::IMMUTABLE_CONFIG.to_string(),
            ),
            (
                "OTHER_FSCK_SECS".to_string(),
                crate::installed::OTHER_FSCK_SECS.to_string(),
            ),
            ("RECIPE".to_string(), crate::installed::RECIPE.to_string()),
            (
                "RECIPE_RECEIPT".to_string(),
                crate::installed::RECIPE_RECEIPT.to_string(),
            ),
            (
                "RECIPE_MODES_CHECKED".to_string(),
                crate::installed::RECIPE_MODES_CHECKED.to_string(),
            ),
            (
                "REPAIR_MODES_SECS".to_string(),
                crate::installed::REPAIR_MODES_SECS.to_string(),
            ),
            (
                "IMMUTABLE_INIT_MARKER".to_string(),
                crate::installed::IMMUTABLE_INIT_MARKER.to_string(),
            ),
            (
                "LUKS_INIT_MARKER".to_string(),
                crate::installed::LUKS_INIT_MARKER.to_string(),
            ),
        ]);
        vars.extend(settings_template_vars(&config.rootfs));
        write_init(INSTALLED_TEMPLATE, vars, root)?;
        check_installed_init(&root.join("init"))
    },
        config.microcode.as_deref().unwrap_or_default(),
    )?;

    if verbose {
        let size = fs::metadata(&config.output)?.len();
        println!("\n=== Install Initramfs Complete ===");
        println!("  Output: {}", config.output.display());
        println!("  Size: {} KB", size / 1024);
    }

    Ok(())
}

/// The installed init's values for the settings overlay on /etc
/// (`crate::installed`). The list of generated paths and the hash-link
/// folder depend on the root's trust store, read from `rootfs`. Paths are
/// joined by spaces for the init's `for` loops; none holds a space or a glob
/// character.
fn settings_template_vars(rootfs: &Path) -> Vec<(String, String)> {
    use crate::installed as i;
    [
        (
            "SETTINGS_TEMPORARY_OPTION",
            i::SETTINGS_TEMPORARY_OPTION.to_string(),
        ),
        ("SETTINGS_DIR", i::SETTINGS_DIR.to_string()),
        ("SETTINGS_UPPER", i::SETTINGS_UPPER.to_string()),
        ("SETTINGS_WORK", i::SETTINGS_WORK.to_string()),
        (
            "SETTINGS_SET_ASIDE_DIR",
            i::SETTINGS_SET_ASIDE_DIR.to_string(),
        ),
        ("SETTINGS_MOVED_LIST", i::SETTINGS_MOVED_LIST.to_string()),
        ("SETTINGS_REQUESTS", i::SETTINGS_REQUESTS.to_string()),
        (
            "SETTINGS_SAVED_PREFIX",
            i::SETTINGS_SAVED_PREFIX.to_string(),
        ),
        ("BOOTED_BIND", i::BOOTED_BIND.to_string()),
        ("SETTINGS_FILE", i::SETTINGS_FILE.to_string()),
        ("SETTINGS_SHARED", i::SETTINGS_SHARED.to_string()),
        ("SETTINGS_TEMPORARY", i::SETTINGS_TEMPORARY.to_string()),
        ("SETTINGS_LOCKED", i::SETTINGS_LOCKED.to_string()),
        (
            "SETTINGS_TEMPORARY_DIR",
            i::SETTINGS_TEMPORARY_DIR.to_string(),
        ),
        (
            "SETTINGS_OVERLAY_OPTIONS",
            i::SETTINGS_OVERLAY_OPTIONS.to_string(),
        ),
        (
            "SETTINGS_ACCOUNT_FILES",
            i::SETTINGS_ACCOUNT_FILES.join(" "),
        ),
        (
            "SETTINGS_ACCOUNT_FILES_WITH_ROOT",
            i::SETTINGS_ACCOUNT_FILES_WITH_ROOT.join(" "),
        ),
        ("SETTINGS_SET_ASIDE", i::SETTINGS_SET_ASIDE.join(" ")),
        ("SETTINGS_REMOVE", i::settings_remove(rootfs).join(" ")),
        (
            "SETTINGS_HASH_LINKS",
            i::hash_links(rootfs).unwrap_or_default().to_string(),
        ),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect()
}

/// Copy `name` from the rootfs to `usr/sbin/<name>` with its ELF interpreter
/// and every library it needs, each at the path it has in the rootfs.
fn install_tool(rootfs: &Path, name: &str, root: &Path) -> Result<()> {    let rel = ["usr/sbin", "usr/bin", "sbin", "bin"]
        .iter()
        .map(|dir| Path::new(dir).join(name))
        .find(|rel| rootfs.join(rel).is_symlink() || rootfs.join(rel).exists())
        .with_context(|| {
            format!(
                "rootfs {} has no {name}, which the installed initramfs needs",
                rootfs.display()
            )
        })?;
    let file = resolve_in(rootfs, &rel)?;
    if file.file_name().and_then(|n| n.to_str()) == Some("busybox") {
        bail!("rootfs {name} is a busybox applet; the installed initramfs needs the real {name} (util-linux / e2fsprogs)");
    }
    let src = rootfs.join(&file);
    let dst = root.join("usr/sbin").join(name);
    fs::copy(&src, &dst).with_context(|| format!("copying {}", src.display()))?;
    fs::set_permissions(&dst, fs::Permissions::from_mode(0o755))?;

    if let Some(loader) = interpreter(&src)? {
        copy_preserving(rootfs, Path::new(loader.trim_start_matches('/')), root)?;
    }
    for lib in get_all_dependencies(rootfs, &src, &[])? {
        let found = find_library(rootfs, &lib, &[]).with_context(|| {
            format!(
                "{name} needs {lib}, which rootfs {} does not have",
                rootfs.display()
            )
        })?;
        copy_preserving(rootfs, found.strip_prefix(rootfs)?, root)?;
    }
    Ok(())
}

/// Bundle the console keymaps for the passphrase prompt: every
/// `usr/share/recinit/kmaps/<name>.bmap` the rootfs carries (binary keymaps,
/// as `loadkeys -b` writes them; the OS recipes drop them there). Without any
/// the init warns and uses the US layout.
fn install_keymaps(rootfs: &Path, root: &Path, verbose: bool) -> Result<()> {
    let source = rootfs.join("usr/share/recinit/kmaps");
    let entries = match fs::read_dir(&source) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => {
            bail!("reading {}: {err}", source.display());
        }
    };
    let dir = root.join("usr/share/recinit/kmaps");
    let mut count = 0;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".bmap") {
            continue;
        }
        fs::create_dir_all(&dir)?;
        fs::copy(entry.path(), dir.join(&name))
            .with_context(|| format!("copying {}", entry.path().display()))?;
        count += 1;
    }
    if verbose && count > 0 {
        println!("  {count} console keymaps bundled for the passphrase prompt");
    }
    Ok(())
}

/// Check a rendered installed `/init`: it carries the unlock step, and the
/// shell parses it.
fn check_installed_init(init: &Path) -> Result<()> {
    let text = fs::read_to_string(init).with_context(|| format!("reading {}", init.display()))?;
    if !text.lines().any(|l| l == crate::installed::LUKS_INIT_MARKER) {
        bail!(
            "the rendered installed /init lacks the unlock step ({}); templates/init_installed.template must keep it",
            crate::installed::LUKS_INIT_MARKER
        );
    }
    let output = std::process::Command::new("sh")
        .arg("-n")
        .arg(init)
        .output()
        .context("running `sh -n` on the rendered /init")?;
    if !output.status.success() {
        bail!(
            "the rendered /init does not parse (`sh -n`): {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}
