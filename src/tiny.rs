//! The busybox-based live initramfs: busybox, the boot modules, and an init
//! script rendered from a template (see `templates/init_tiny.template` for
//! what it does at boot).
//!
//! There are two kinds. A release initramfs's `/init` has no test code at
//! all. A test initramfs (`TinyConfig::test_hooks`) also holds a test tree
//! and renders `templates/test_hooks.fragment` into its `/init`: the tree is
//! copied into the live root and the boot injection payload is imported.
//! recinit checks every `/init` it renders for the kind it is.

use anyhow::{bail, Context, Result};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::busybox::setup_busybox;
use crate::cpio::{build_archive, CompressionKind};
use crate::modules::{install_boot_modules, LIVE_MODULES};

#[derive(Debug, Clone)]
pub struct TinyConfig {
    /// Path to kernel modules directory (e.g., /usr/lib/modules/6.12.0)
    pub modules_dir: PathBuf,

    /// Static busybox binary
    pub busybox_path: PathBuf,

    pub output: PathBuf,

    /// The boot medium's volume label, which the init finds it by (a
    /// `root=LABEL=` on the command line overrides it)
    pub iso_label: String,

    /// The line the init prints first.
    pub boot_banner: String,

    /// Gzip compression level (1-9)
    pub gzip_level: u32,

    /// The early-microcode archive, written uncompressed in front of the gzip
    /// stream so the kernel loads it first. None for an image without
    /// microcode (the builder passes the bytes it assembled from the
    /// variant's microcode packages).
    pub microcode: Option<Vec<u8>>,

    /// The test hooks: None for a release medium. Some(tree) for a test
    /// medium; the init copies `tree` into the live root and imports the
    /// BOOT_INJECT payload.
    pub test_hooks: Option<PathBuf>,
}

/// The live initramfs's directories (the live protocol's). A test initramfs
/// also has [`crate::live::TEST_HOOKS_INIT_DIRS`].
pub const INITRAMFS_DIRS: &[&str] = crate::live::INIT_DIRS;

/// Busybox applets the init template runs; a busybox without one would
/// build an initramfs that cannot boot.
pub const LIVE_INIT_APPLETS: &[&str] = &[
    "sh", "mount", "umount", "insmod", "findfs", "blkid", "mkdir", "touch", "ln", "cat", "chmod",
    "echo", "sed", "tr", "sleep", "chroot", "switch_root",
];

/// Busybox applets only the test hooks run, checked for a test initramfs.
pub const TEST_HOOKS_APPLETS: &[&str] = &["cp", "find"];

pub fn build_tiny_initramfs(config: &TinyConfig, verbose: bool) -> Result<()> {
    if verbose {
        println!("=== Building Tiny Initramfs ===\n");
    }

    if let Some(tree) = &config.test_hooks {
        if !tree.is_dir() {
            bail!("the test tree {} is not a directory", tree.display());
        }
    }
    build_archive(&config.output, CompressionKind::Zstd(3), |root| {
        create_directory_structure(root, config.test_hooks.is_some(), verbose)?;
        if verbose {
            println!("Setting up busybox...");
        }
        let applets = setup_busybox(&config.busybox_path, root)?;
        let test_applets: &[&str] = if config.test_hooks.is_some() { TEST_HOOKS_APPLETS } else { &[] };
        let missing: Vec<&str> = LIVE_INIT_APPLETS
            .iter()
            .chain(test_applets)
            .copied()
            .filter(|a| !applets.iter().any(|have| have == a))
            .collect();
        if !missing.is_empty() {
            bail!(
                "{} lacks applets the live init runs: {}",
                config.busybox_path.display(),
                missing.join(", ")
            );
        }
        if let Some(tree) = &config.test_hooks {
            if verbose {
                println!("Adding the test tree {}...", tree.display());
            }
            copy_tree(tree, &root.join(crate::live::TEST_HOOKS_DIR.trim_start_matches('/')))?;
        }
        let module_vars = install_boot_modules(&config.modules_dir, LIVE_MODULES, root, "lib/modules", verbose)?;
        create_init_script(config, &module_vars, root, verbose)
    },
        config.microcode.as_deref().unwrap_or_default(),
    )?;

    if verbose {
        let size = fs::metadata(&config.output)?.len();
        println!("\n=== Tiny Initramfs Complete ===");
        println!("  Output: {}", config.output.display());
        println!("  Size: {} KB", size / 1024);
    }

    Ok(())
}

fn create_directory_structure(root: &Path, test_hooks: bool, verbose: bool) -> Result<()> {
    if verbose {
        println!("Creating directory structure...");
    }

    let test_dirs: &[&str] = if test_hooks { crate::live::TEST_HOOKS_INIT_DIRS } else { &[] };
    for dir in INITRAMFS_DIRS.iter().chain(test_dirs) {
        fs::create_dir_all(root.join(dir))?;
    }

    Ok(())
}

/// Copy the test tree `src` to `dst`: directories, regular files with their
/// modes, and symlinks as links (an enable link points into the live root,
/// not into the initramfs). Anything else is refused.
fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    for entry in walkdir::WalkDir::new(src).follow_links(false).sort_by_file_name() {
        let entry = entry.with_context(|| format!("reading the test tree {}", src.display()))?;
        let rel = entry.path().strip_prefix(src).expect("walkdir stays below its root");
        let target = dst.join(rel);
        let kind = entry.file_type();
        let mode = || -> Result<fs::Permissions> {
            Ok(fs::Permissions::from_mode(entry.metadata()?.permissions().mode() & 0o7777))
        };
        if kind.is_dir() {
            fs::create_dir_all(&target)?;
            fs::set_permissions(&target, mode()?)?;
        } else if kind.is_symlink() {
            std::os::unix::fs::symlink(fs::read_link(entry.path())?, &target)
                .with_context(|| format!("linking {}", target.display()))?;
        } else if kind.is_file() {
            fs::copy(entry.path(), &target).with_context(|| format!("copying {}", entry.path().display()))?;
            fs::set_permissions(&target, mode()?)?;
        } else {
            bail!(
                "the test tree has {}, which is not a file, directory or symlink",
                entry.path().display()
            );
        }
    }
    Ok(())
}

/// The live init template shipped with recinit.
pub const DEFAULT_TEMPLATE: &str = include_str!("../templates/init_tiny.template");

/// The test hooks, rendered into a test medium's `/init` at the template's
/// `{{TEST_HOOKS}}` and nowhere else.
pub const TEST_HOOKS_FRAGMENT: &str = include_str!("../templates/test_hooks.fragment");

/// Render the live init script.
fn create_init_script(
    config: &TinyConfig,
    module_vars: &[(String, String)],
    initramfs_root: &Path,
    verbose: bool,
) -> Result<()> {
    if verbose {
        println!("Creating init script from template...");
    }
    let mut vars = vec![
        ("ISO_LABEL".to_string(), config.iso_label.clone()),
        ("BOOT_BANNER".to_string(), config.boot_banner.clone()),
    ];
    vars.extend(module_vars.iter().cloned());
    let test = config.test_hooks.is_some();
    let template = DEFAULT_TEMPLATE.replace("{{TEST_HOOKS}}", if test { TEST_HOOKS_FRAGMENT } else { "" });
    write_init(&template, vars, initramfs_root)?;
    check_init(&initramfs_root.join("init"), test)
}

/// Check a rendered live `/init` for its kind: the shell parses it, a release
/// one has no injection code (not even the medium's label), and a test one
/// has the test hooks.
fn check_init(init: &Path, test: bool) -> Result<()> {
    let text = fs::read_to_string(init).with_context(|| format!("reading {}", init.display()))?;
    let label = crate::live::BOOT_INJECTION_ISO_LABEL;
    let hooks = crate::live::TEST_HOOKS_DIR;
    if test {
        if !text.contains(label) || !text.contains(hooks) {
            bail!("the rendered test /init lacks the test hooks ({label} reader, {hooks} copy)");
        }
    } else if text.contains("BOOT_INJECT") || text.contains(hooks) {
        bail!(
            "the rendered release /init contains test hook code (BOOT_INJECT or {hooks}); \
             templates/init_tiny.template must keep the hooks in templates/test_hooks.fragment"
        );
    }
    let output = Command::new("sh")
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

/// Fill a template from the live protocol's values plus `extra`, and write it
/// as the executable `/init`. Every placeholder must be filled, so template
/// and filler cannot drift apart.
pub(crate) fn write_init(template: &str, extra: Vec<(String, String)>, initramfs_root: &Path) -> Result<()> {
    let mut vars: Vec<(String, String)> = crate::live::init_template_vars()
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    vars.extend(extra);

    let mut init_content = template.to_string();
    for (key, value) in &vars {
        init_content = init_content.replace(&format!("{{{{{key}}}}}"), value);
    }
    let unfilled: Vec<&str> = init_content
        .match_indices("{{")
        .filter_map(|(i, _)| {
            let rest = &init_content[i + 2..];
            rest.find("}}").map(|end| &rest[..end])
        })
        .collect();
    if !unfilled.is_empty() {
        bail!("init template has unfilled placeholders: {}", unfilled.join(", "));
    }

    let init_dst = initramfs_root.join("init");
    fs::write(&init_dst, &init_content)?;
    fs::set_permissions(&init_dst, fs::Permissions::from_mode(0o755))?;
    Ok(())
}
