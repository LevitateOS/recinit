//! The busybox initramfs that boots an installed system, for any of our distros:
//! busybox, the storage modules, root's fsck and blkid taken from the rootfs
//! with their libraries (found through each binary's own ELF interpreter, so
//! any libc works), the rootfs's console keymaps for the passphrase prompt,
//! and an init script rendered from
//! `templates/init_installed.template`. It knows nothing of the installed
//! system's init.

use anyhow::{bail, Context, Result};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::busybox::setup_busybox;
use crate::cpio::{build_archive, CompressionKind};
use crate::elf::{copy_preserving, find_library, get_all_dependencies, interpreter, resolve_in};
use crate::modules::{
    install_split_boot_modules, INSTALL_STORAGE_MODULES, LUKS_KEYBOARD_MODULES,
};
use crate::tiny::write_init;

#[derive(Debug, Clone)]
pub struct InstallConfig {
    /// The installed system's rootfs tree (fsck, blkid, cryptsetup and the
    /// console keymaps come from it).
    pub rootfs: PathBuf,

    /// Static busybox binary
    pub busybox_path: PathBuf,

    /// The kernel's module tree, `<rootfs>/usr/lib/modules/<release>`
    pub modules_dir: PathBuf,

    pub output: PathBuf,

    /// Gzip compression level (1-6; a higher one counts as 6)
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

    // Keep boot.tar.zst's installed initramfs gzip-compressed for N->N+1 compat;
    // cap level at 6 for fast builds with virtually identical size.
    build_archive(&config.output, CompressionKind::Gzip(config.gzip_level.min(6)), |root| {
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
        // Static musl fast boot binary (replaces busybox shell /init when present).
        if find_program(&config.rootfs, "recinit-boot").is_ok() {
            install_tool(&config.rootfs, "recinit-boot", root)?;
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

        let mut vars = install_split_boot_modules(
            &config.modules_dir,
            INSTALL_STORAGE_MODULES,
            LUKS_KEYBOARD_MODULES,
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
        (
            "SETTINGS_SAVE_POINT_PREFIX",
            i::SETTINGS_SAVE_POINT_PREFIX.to_string(),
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
        ("SSL_CERTS", i::SSL_CERTS.to_string()),
        (
            "SETTINGS_HASH_LINKS",
            i::hash_links(rootfs).unwrap_or_default().to_string(),
        ),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect()
}

/// The file of the rootfs program `name`, relative to the rootfs, its links
/// followed inside the rootfs.
fn find_program(rootfs: &Path, name: &str) -> Result<PathBuf> {
    let rel = ["usr/sbin", "usr/bin", "sbin", "bin"]
        .iter()
        .map(|dir| Path::new(dir).join(name))
        .find(|rel| rootfs.join(rel).is_symlink() || rootfs.join(rel).exists())
        .with_context(|| {
            format!(
                "rootfs {} has no {name}, which the installed initramfs needs",
                rootfs.display()
            )
        })?;
    resolve_in(rootfs, &rel)
}

/// Copy `name` from the rootfs to `usr/sbin/<name>` with its ELF interpreter
/// and every library it needs, each at the path it has in the rootfs.
fn install_tool(rootfs: &Path, name: &str, root: &Path) -> Result<()> {
    let file = find_program(rootfs, name)?;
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

/// Where a rootfs keeps kbd's console keymaps: LevitateOS and EmberOS, then
/// AcornOS.
const KEYMAP_DIRS: &[&str] = &[
    "usr/lib/kbd/keymaps",
    "usr/share/kbd/keymaps",
    "usr/share/keymaps",
];

/// Where the archive keeps the binary keymaps, `<name>.bmap`.
const KMAPS_DIR: &str = "usr/share/recinit/kmaps";

/// Put the console keymaps for the passphrase prompt into the archive: every
/// keymap of the rootfs's kbd, made binary with the rootfs's own
/// `loadkeys -u -b` (which only prints; it touches no console). busybox
/// `loadkmap` loads them. The installer offers exactly these names, so a
/// keymap chosen there is always here. A name kbd has twice is the one
/// `loadkeys <name>` picks: `xkb/` comes before the rest.
///
/// A keymap that does not compile is left out with a line (the init names the
/// layout it falls back to); no `us` keymap at all is an error, because the
/// prompt offers the US layout on every other try.
fn install_keymaps(rootfs: &Path, root: &Path, verbose: bool) -> Result<()> {
    let mut found: BTreeMap<String, PathBuf> = BTreeMap::new();
    for dir in KEYMAP_DIRS {
        let base = rootfs.join(dir);
        if base.is_dir() {
            collect_keymaps(&base.join("xkb"), &mut found)?;
            collect_keymaps(&base, &mut found)?;
        }
    }
    if found.is_empty() {
        bail!(
            "rootfs {} has no console keymaps ({}); the passphrase prompt needs kbd's",
            rootfs.display(),
            KEYMAP_DIRS.join(", ")
        );
    }

    let loadkeys = RootfsProgram::find(rootfs, "loadkeys")?;
    let dir = root.join(KMAPS_DIR);
    fs::create_dir_all(&dir)?;
    // Hundreds of short runs, so one thread per processor.
    let keymaps: Vec<(&String, &PathBuf)> = found.iter().collect();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let share = keymaps.len().div_ceil(threads);
    let left_out = std::thread::scope(|scope| -> Result<Vec<String>> {
        let workers: Vec<_> = keymaps
            .chunks(share)
            .map(|chunk| scope.spawn(|| compile_keymaps(&loadkeys, chunk, &dir)))
            .collect();
        let mut left_out = Vec::new();
        for worker in workers {
            left_out.extend(worker.join().expect("a keymap worker panicked")?);
        }
        Ok(left_out)
    })?;
    for line in &left_out {
        println!("  {line}");
    }
    let count = keymaps.len() - left_out.len();
    if !dir.join("us.bmap").is_file() {
        bail!(
            "no US console keymap came out of rootfs {}; the passphrase prompt needs it",
            rootfs.display()
        );
    }
    if verbose {
        println!("  {count} console keymaps bundled for the passphrase prompt");
    }
    Ok(())
}

/// Write each keymap of `keymaps` (name, source file) as `dir/<name>.bmap`;
/// returns a line for each one loadkeys cannot compile.
fn compile_keymaps(
    loadkeys: &RootfsProgram,
    keymaps: &[(&String, &PathBuf)],
    dir: &Path,
) -> Result<Vec<String>> {
    let mut left_out = Vec::new();
    for (name, file) in keymaps {
        let output = loadkeys
            .command()
            .args(["-q", "-u", "-b", "--"])
            .arg(file)
            .stdin(std::process::Stdio::null())
            .output()
            .with_context(|| format!("running the rootfs's loadkeys on {}", file.display()))?;
        if output.status.success() && output.stdout.starts_with(b"bkeymap") {
            fs::write(dir.join(format!("{name}.bmap")), &output.stdout)
                .with_context(|| format!("writing the console keymap {name}"))?;
        } else {
            left_out.push(format!(
                "console keymap {name} left out: loadkeys cannot compile {}: {}",
                file.display(),
                String::from_utf8_lossy(&output.stderr).trim().replace('\n', "; ")
            ));
        }
    }
    Ok(left_out)
}

/// The keymap files below `dir` by name; a name already found stays.
/// `include` directories hold fragments, not keymaps.
fn collect_keymaps(dir: &Path, found: &mut BTreeMap<String, PathBuf>) -> Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    let mut entries = fs::read_dir(dir)
        .and_then(|entries| entries.collect::<std::io::Result<Vec<_>>>())
        .with_context(|| format!("reading {}", dir.display()))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type()?.is_dir() {
            if name != "include" {
                collect_keymaps(&entry.path(), found)?;
            }
        } else if let Some(stem) = name
            .strip_suffix(".map.gz")
            .or_else(|| name.strip_suffix(".map"))
        {
            found.entry(stem.to_string()).or_insert_with(|| entry.path());
        }
    }
    Ok(())
}

/// A program of the rootfs run on the build host, with the rootfs's own ELF
/// interpreter and libraries (glibc or musl).
struct RootfsProgram {
    program: PathBuf,
    /// The interpreter and the library directories; `None` for a static program.
    loader: Option<(PathBuf, String)>,
}

impl RootfsProgram {
    fn find(rootfs: &Path, name: &str) -> Result<Self> {
        let program = rootfs.join(find_program(rootfs, name)?);
        let Some(interpreter) = interpreter(&program)? else {
            return Ok(Self {
                program,
                loader: None,
            });
        };
        let mut dirs: Vec<String> = Vec::new();
        for lib in get_all_dependencies(rootfs, &program, &[])? {
            let found = find_library(rootfs, &lib, &[]).with_context(|| {
                format!(
                    "{name} needs {lib}, which rootfs {} does not have",
                    rootfs.display()
                )
            })?;
            let dir = found.parent().unwrap_or(rootfs).display().to_string();
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
        let interpreter = resolve_in(rootfs, Path::new(interpreter.trim_start_matches('/')))?;
        Ok(Self {
            program,
            loader: Some((rootfs.join(interpreter), dirs.join(":"))),
        })
    }

    fn command(&self) -> std::process::Command {
        match &self.loader {
            None => std::process::Command::new(&self.program),
            Some((loader, dirs)) => {
                let mut command = std::process::Command::new(loader);
                command.arg("--library-path").arg(dirs).arg(&self.program);
                command
            }
        }
    }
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
        .args(["-n", "--"])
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
