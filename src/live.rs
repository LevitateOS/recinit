//! The live-boot protocol: where the live init finds its payloads and how a
//! test boot hands it data.
//!
//! The live init this crate builds implements the protocol, so the protocol
//! lives here. The ISO assembler (reciso), the installer's rootfs discovery
//! (recstrap), the overlay builder (distro-builder) and the boot tests follow
//! it. The init template spells no path, command-line word or filesystem
//! type: recinit fills them from `init_template_vars` and refuses a template
//! that still has a placeholder left.
//!
//! This module needs none of recinit's builder dependencies: tools that only
//! follow the protocol depend on recinit with `default-features = false`.

macro_rules! iso_boot_dir {
    () => {
        "boot"
    };
}
macro_rules! iso_live_dir {
    () => {
        "live"
    };
}
macro_rules! live_media_dir {
    () => {
        "/run/live-media"
    };
}
macro_rules! rootfs_iso_path {
    () => {
        concat!(iso_live_dir!(), "/filesystem.erofs")
    };
}
macro_rules! initramfs_installed_file {
    () => {
        "initramfs-installed.img"
    };
}
macro_rules! rootfs_mount {
    () => {
        "/rootfs"
    };
}
macro_rules! live_overlay_mount {
    () => {
        "/live-overlay"
    };
}
macro_rules! fail_reboot_option {
    () => {
        "rd.emergency=reboot"
    };
}
#[allow(unused_imports)]
pub(crate) use fail_reboot_option;
macro_rules! boot_injection_dir {
    () => {
        "/run/boot-injection"
    };
}

// ---------------------------------------------------------------------------
// Live media layout (paths relative to the ISO root)
// ---------------------------------------------------------------------------

/// Kernel and live initramfs.
pub const ISO_BOOT_DIR: &str = iso_boot_dir!();
/// Rootfs and live overlay payload images.
pub const ISO_LIVE_DIR: &str = iso_live_dir!();
pub const KERNEL_ISO_PATH: &str = concat!(iso_boot_dir!(), "/vmlinuz");
pub const INITRAMFS_LIVE_ISO_PATH: &str = concat!(iso_boot_dir!(), "/initramfs.img");
/// The installed system's initramfs, which the release puts beside the live
/// one for the variants that boot through one.
pub const INITRAMFS_INSTALLED_FILENAME: &str = initramfs_installed_file!();
pub const INITRAMFS_INSTALLED_ISO_PATH: &str =
    concat!(iso_boot_dir!(), "/", initramfs_installed_file!());
/// The EROFS image holding the whole system.
pub const ROOTFS_ISO_PATH: &str = rootfs_iso_path!();
/// The EROFS image mounted as the upper read-only layer of the live root.
pub const LIVE_OVERLAYFS_ISO_PATH: &str = concat!(iso_live_dir!(), "/overlayfs.erofs");

// ---------------------------------------------------------------------------
// The live system
// ---------------------------------------------------------------------------

/// Where the boot medium stays mounted in the live system.
pub const LIVE_MEDIA_DIR: &str = live_media_dir!();

/// Stable handle to the rootfs payload in the live system: a symlink to the
/// image file on the boot medium.
pub const ROOTFS_HANDLE: &str = "/run/live-rootfs.erofs";

/// Stable handle to the live overlay payload, when there is one.
pub const OVERLAY_HANDLE: &str = "/run/live-overlay.erofs";

/// Where an installer finds the rootfs on the live system, in order.
pub const ROOTFS_SEARCH_PATHS: &[&str] = &[
    ROOTFS_HANDLE,
    concat!(live_media_dir!(), "/", rootfs_iso_path!()),
];

/// Created in the live root so services can tell a live boot.
pub const BOOT_MARKER: &str = "/live-boot-marker";

// ---------------------------------------------------------------------------
// The live init's own mounts (in the initramfs, before switch_root)
// ---------------------------------------------------------------------------

/// Where the init mounts the boot medium; moved to [`LIVE_MEDIA_DIR`] at switch_root.
pub const MEDIA_MOUNT: &str = "/mnt";
/// The rootfs payload, the overlay's lowest layer.
pub const ROOTFS_MOUNT: &str = rootfs_mount!();
/// The live overlay payload, the read-only layer above the rootfs.
pub const LIVE_OVERLAY_MOUNT: &str = live_overlay_mount!();
/// The overlay's `lowerdir`: the live overlay over the rootfs (as `mount`
/// shows it in the live system).
pub const LIVE_LOWERDIR: &str = concat!(live_overlay_mount!(), ":", rootfs_mount!());
/// The tmpfs holding the overlay's upper and work directories.
pub const OVERLAY_DIR: &str = "/overlay";
/// Where the live root is assembled before switch_root.
pub const NEWROOT: &str = "/newroot";
/// The program the init hands over to.
pub const SWITCH_ROOT_INIT: &str = "/sbin/init";
/// Seconds the init waits for the boot medium to appear.
pub const MEDIA_DEADLINE_SECS: u32 = 30;

/// Every directory the live initramfs holds, relative to its root: the
/// archive creates them, so the init makes none of its own.
pub const INIT_DIRS: &[&str] = &[
    "bin",
    "dev",
    "proc",
    "sys",
    "tmp",
    "lib/modules",
    "mnt",
    "rootfs",
    "live-overlay",
    "overlay",
    "newroot",
];

// ---------------------------------------------------------------------------
// Kernel command-line words
// ---------------------------------------------------------------------------

/// Open a shell on the live init's console before the rootfs is mounted. A
/// word of recinit's own: the live system's init reads the same command line.
pub const CMDLINE_EMERGENCY: &str = "recinit.shell";
/// An installed initramfs reboots instead of opening an emergency shell (the
/// name dracut uses), when the command line has it.
pub const FAIL_REBOOT_OPTION: &str = fail_reboot_option!();

// ---------------------------------------------------------------------------
// The serial console the boot tests drive
// ---------------------------------------------------------------------------

/// The serial console's kernel `console=` value (the first serial port,
/// which a libvirt domain's `<target port='0'/>` is).
pub const SERIAL_CONSOLE: &str = "ttyS0,115200n8";
/// Printed by the live init when no rootfs payload is found; boot tests match it.
pub const ROOTFS_MISSING_MESSAGE: &str = "Rootfs payload not found";

// ---------------------------------------------------------------------------
// Boot injection: the test channel into a test live boot
// ---------------------------------------------------------------------------
//
// Only a test initramfs has it (`TinyConfig::test_hooks`): its `/init` copies
// the test tree into the live root and imports this payload. A release
// initramfs has no injection code and none of these names.

/// Where a test initramfs holds its test tree, which its init copies into
/// the live root.
pub const TEST_HOOKS_DIR: &str = "/test-hooks";
/// Where a test init mounts a candidate boot-injection medium.
pub const BOOT_INJECTION_MEDIA_MOUNT: &str = "/boot-injection-media";
/// The directories a test initramfs holds besides [`INIT_DIRS`], relative to
/// its root.
pub const TEST_HOOKS_INIT_DIRS: &[&str] = &["boot-injection-media"];
/// Payload file name on the injection medium.
pub const BOOT_INJECTION_FILE: &str = "boot-injection.env";
/// Volume label of that medium; the test init finds it by this label.
pub const BOOT_INJECTION_ISO_LABEL: &str = "BOOT_INJECT";
/// Payload keys the test init reads: one SSH public key, or several separated
/// by `;`, which become root's authorized keys in the live system.
pub const BOOT_INJECTION_SSH_KEY: &str = "SSH_AUTHORIZED_KEY";
pub const BOOT_INJECTION_SSH_KEYS: &str = "SSH_AUTHORIZED_KEYS";
/// Where the injected keys go.
pub const ROOT_SSH_DIR: &str = "/root/.ssh";
/// Where the test init leaves the imported payload (KEY=VALUE lines) and, in
/// `source`, where it came from. Nothing creates it on release media.
pub const BOOT_INJECTION_DIR: &str = boot_injection_dir!();
pub const BOOT_INJECTION_ENV: &str = concat!(boot_injection_dir!(), "/payload.env");

/// Placeholder values for the live init template and the test-hooks fragment
/// (besides the build's own: the ISO label, the banner and the boot modules).
pub fn init_template_vars() -> Vec<(&'static str, String)> {
    vec![
        ("LIVE_MEDIA_DIR", LIVE_MEDIA_DIR.to_string()),
        ("ROOTFS_HANDLE", ROOTFS_HANDLE.to_string()),
        ("OVERLAY_HANDLE", OVERLAY_HANDLE.to_string()),
        ("BOOT_MARKER", BOOT_MARKER.to_string()),
        ("BOOT_INJECTION_FILE", BOOT_INJECTION_FILE.to_string()),
        ("BOOT_INJECTION_ISO_LABEL", BOOT_INJECTION_ISO_LABEL.to_string()),
        ("SSH_KEY_VAR", BOOT_INJECTION_SSH_KEY.to_string()),
        ("SSH_KEYS_VAR", BOOT_INJECTION_SSH_KEYS.to_string()),
        ("ROOT_SSH_DIR", ROOT_SSH_DIR.to_string()),
        ("BOOT_INJECTION_DIR", BOOT_INJECTION_DIR.to_string()),
        ("BOOT_INJECTION_ENV", BOOT_INJECTION_ENV.to_string()),
        ("ROOTFS_MISSING_MESSAGE", ROOTFS_MISSING_MESSAGE.to_string()),
        ("ROOTFS_PATH", format!("/{ROOTFS_ISO_PATH}")),
        ("LIVE_OVERLAY_IMAGE_PATH", format!("/{LIVE_OVERLAYFS_ISO_PATH}")),
        ("MEDIA_MOUNT", MEDIA_MOUNT.to_string()),
        ("ROOTFS_MOUNT", ROOTFS_MOUNT.to_string()),
        ("LIVE_OVERLAY_MOUNT", LIVE_OVERLAY_MOUNT.to_string()),
        ("LIVE_LOWERDIR", LIVE_LOWERDIR.to_string()),
        ("OVERLAY_DIR", OVERLAY_DIR.to_string()),
        ("NEWROOT", NEWROOT.to_string()),
        ("BOOT_INJECTION_MEDIA_MOUNT", BOOT_INJECTION_MEDIA_MOUNT.to_string()),
        ("TEST_HOOKS_DIR", TEST_HOOKS_DIR.to_string()),
        ("SWITCH_ROOT_INIT", SWITCH_ROOT_INIT.to_string()),
        ("MEDIA_DEADLINE_SECS", MEDIA_DEADLINE_SECS.to_string()),
        ("CMDLINE_EMERGENCY", CMDLINE_EMERGENCY.to_string()),
        ("FAIL_REBOOT_OPTION", FAIL_REBOOT_OPTION.to_string()),
    ]
}

/// What in the live initramfs at `path` (a compressed newc archive) is a
/// test hook: the test tree at [`TEST_HOOKS_DIR`], or any file that names the
/// injection medium's label (the reader in `/init`). Empty for a release
/// initramfs. Each finding names the archive member.
#[cfg(feature = "inspect")]
pub fn test_hook_findings(path: &std::path::Path) -> std::io::Result<Vec<String>> {
    let file = std::io::BufReader::new(std::fs::File::open(path)?);
    test_hook_findings_in(&path.display().to_string(), file)
}

/// [`test_hook_findings`] for an archive read from `source` (a compressed
/// newc archive, such as the `.initrd` section of a live UKI); `what` names it
/// in errors.
#[cfg(feature = "inspect")]
pub fn test_hook_findings_in(what: &str, mut source: impl std::io::BufRead) -> std::io::Result<Vec<String>> {
    use std::io::{self, Read};
    const MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;
    const MAX_ARCHIVE_ENTRIES: usize = 65_536;
    let invalid = |why: &str| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{what} is not a compressed newc archive: {why}"),
        )
    };
    // An initramfs may start with one uncompressed early-microcode newc
    // archive; peek at the first bytes without consuming them, then skip the
    // archive so the compressed stream follows.
    let has_microcode = {
        let head = source.fill_buf()?;
        head.len() >= 6 && &head[..6] == b"070701"
    };
    if has_microcode {
        crate::microcode::parse_prefix(&mut source)
            .map_err(|err| invalid(&format!("{err:#}")))?;
    }
    let mut archive = crate::installed::open_compressed(&mut source)
        .map_err(|err| invalid(&format!("{err:#}")))?;
    let tree = TEST_HOOKS_DIR.trim_start_matches('/');
    let label = BOOT_INJECTION_ISO_LABEL.as_bytes();
    let mut findings = Vec::new();
    let mut tree_found = false;
    let mut entries: usize = 0;
    let mut total_bytes: u64 = 0;
    let mut account = |n: u64| -> io::Result<()> {
        total_bytes = total_bytes
            .checked_add(n)
            .ok_or_else(|| invalid("archive exceeds 512 MiB limit"))?;
        if total_bytes > MAX_ARCHIVE_BYTES {
            return Err(invalid("archive exceeds 512 MiB limit"));
        }
        Ok(())
    };
    loop {
        entries += 1;
        if entries > MAX_ARCHIVE_ENTRIES {
            return Err(invalid("too many entries"));
        }
        let mut header = [0u8; 110];
        archive.read_exact(&mut header)?;
        account(110)?;
        if &header[..6] != b"070701" {
            return Err(invalid("bad header magic"));
        }
        let hex = |a: usize, b: usize| -> io::Result<u64> {
            std::str::from_utf8(&header[a..b])
                .ok()
                .and_then(|text| u64::from_str_radix(text, 16).ok())
                .ok_or_else(|| invalid("bad header field"))
        };
        let size = hex(54, 62)?;
        let name_size = hex(94, 102)?;
        if !(1..=4096).contains(&name_size) {
            return Err(invalid("bad name size"));
        }
        let name_pad = (4 - (110 + name_size) % 4) % 4;
        account(name_size + name_pad)?;
        let mut name = vec![0u8; name_size as usize];
        archive.read_exact(&mut name)?;
        if name.pop() != Some(0) {
            return Err(invalid("member name missing trailing NUL"));
        }
        let mut padding = [0u8; 3];
        archive.read_exact(&mut padding[..name_pad as usize])?;
        if name == b"TRAILER!!!" {
            if size != 0 {
                return Err(invalid("TRAILER!!! has non-zero size"));
            }
            let mut tail = [0u8; 4096];
            loop {
                let n = archive.read(&mut tail)?;
                if n == 0 {
                    break;
                }
                account(n as u64)?;
                if tail[..n].iter().any(|b| *b != 0) {
                    return Err(invalid("trailing bytes after TRAILER!!!"));
                }
            }
            drop(archive);
            if source.read(&mut [0u8; 1])? != 0 {
                return Err(invalid("trailing bytes after compressed stream"));
            }
            return Ok(findings);
        }
        let data_pad = (4 - size % 4) % 4;
        account(size.checked_add(data_pad).ok_or_else(|| invalid("archive exceeds 512 MiB limit"))?)?;
        let name = String::from_utf8_lossy(&name).trim_start_matches("./").to_string();
        let mut data = Vec::new();
        (&mut archive).take(size).read_to_end(&mut data)?;
        if data.len() as u64 != size {
            return Err(invalid("truncated member"));
        }
        archive.read_exact(&mut padding[..data_pad as usize])?;
        if name == tree || name.starts_with(&format!("{tree}/")) {
            if !tree_found {
                findings.push(format!("/{tree}: the test tree (test hooks copied into the live root)"));
                tree_found = true;
            }
        } else if data.windows(label.len()).any(|window| window == label) {
            findings.push(format!(
                "/{name}: names the {BOOT_INJECTION_ISO_LABEL} injection medium (the boot injection reader)"
            ));
        }
    }
}
