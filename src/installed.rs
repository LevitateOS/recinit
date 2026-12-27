//! The installed A/B boot contract, shared by recab and its initramfs.
/// The kernel option of an A/B root's entry: lock the booted root, unlock
/// and mount the other one.
pub const IMMUTABLE_OPTION: &str = "recab.immutable";
/// The slot marker on each A/B root: `<A|B> PARTUUID=<var> PARTUUID=<other root>`.
pub const IMMUTABLE_CONFIG: &str = "usr/lib/recab/immutable";
/// Seconds the installed init lets `e2fsck -p` of the other root take before
/// it boots on without mounting that root.
pub const OTHER_FSCK_SECS: u32 = 60;
pub const IMMUTABLE_INIT_MARKER: &str = "# recab-immutable-v4";
/// The installed init's unlock step for LUKS2 roots: the init carries
/// `open_luks` and `# recinit-luks2-v1` in its `/init`, and `cryptsetup` with
/// its libraries in the archive. recab's `init` and `update` (and recupdate's
/// `apply`) refuse an encrypted root's initramfs without them.
pub const LUKS_INIT_MARKER: &str = "# recinit-luks2-v1";
/// `cryptsetup` in the installed initramfs, relative to the archive root.
pub const LUKS_CRYPTSETUP: &str = "usr/sbin/cryptsetup";

// ---------------------------------------------------------------------------
// The set-user-ID and set-group-ID bits Recipe up to 0.2.0 left out of the
// files it wrote. The installed init has the root's own Recipe give them back,
// once per root, before the root is locked. Paths are relative to the root.
// ---------------------------------------------------------------------------

/// Recipe in an installed root, on every distro.
pub const RECIPE: &str = "usr/bin/recipe";
/// The record of the system software Recipe wrote into the root; a root
/// without it has nothing to look through.
pub const RECIPE_RECEIPT: &str = "usr/lib/recipe/system.json";
/// Recipe's mark of a root that was looked through: the init only looks for it.
pub const RECIPE_MODES_CHECKED: &str = "usr/lib/recipe/modes-checked";
/// Seconds the repair may take before it is stopped and the boot goes on. It
/// reads the receipt and the few files that should have such a bit.
pub const REPAIR_MODES_SECS: u32 = 30;

// ---------------------------------------------------------------------------
// Settings in /etc on an A/B root. /etc is the computer's settings: one
// overlay upper on the shared /var, mounted on the root's /etc by the
// installed init and shared by both roots. The rest of the root stays locked.
// ---------------------------------------------------------------------------

/// The kernel option of the "shipped settings" entries: the init mounts the
/// overlay with an empty upper on /run (plus the checked account files of the
/// stored upper) and leaves the stored settings untouched.
pub const SETTINGS_TEMPORARY_OPTION: &str = "recab.settings=temporary";
/// The settings folder, relative to the root (on the shared /var). It holds
/// `upper`, `work`, `set-aside/<boot id>/`, `before-<serial>/`, `saved-<UTC time>/`
/// and `requests`.
pub const SETTINGS_DIR: &str = "var/lib/recab/etc";
/// The overlay upper inside [`SETTINGS_DIR`]: what this computer changed in /etc.
pub const SETTINGS_UPPER: &str = "upper";
/// The overlay work folder inside [`SETTINGS_DIR`].
pub const SETTINGS_WORK: &str = "work";
/// The folder inside [`SETTINGS_DIR`] that receives what the init moves out of
/// the upper, one folder per boot named by the boot id
/// (`/proc/sys/kernel/random/boot_id`).
pub const SETTINGS_SET_ASIDE_DIR: &str = "set-aside";
/// The list in each set-aside folder: one /etc-relative path per line, in the
/// order the paths were moved. A whole upper moved away by a restore request
/// is listed as `upper`.
pub const SETTINGS_MOVED_LIST: &str = ".recab-moved";
/// The requests file inside [`SETTINGS_DIR`], applied and removed by the next
/// boot: lines `reset <etc-relative path>` and `restore <name>`, the name a
/// `before-<serial>` or a `saved-<UTC time>` folder.
pub const SETTINGS_REQUESTS: &str = "requests";
/// The prefix of a saved upper inside [`SETTINGS_DIR`] (`before-<serial>`).
pub const SETTINGS_SAVED_PREFIX: &str = "before-";
/// The prefix of a save point of `recab settings save` inside [`SETTINGS_DIR`]
/// (`saved-<UTC time>`, the time as the digits YYYYMMDDHHMMSS).
pub const SETTINGS_SAVE_POINT_PREFIX: &str = "saved-";
/// The booted root bound without anything mounted in it, read-only. recab
/// reads the root here, never at `/`, where /etc is the overlay.
pub const BOOTED_BIND: &str = "/run/recab/booted";
/// The settings state of this boot: line 1 is [`SETTINGS_SHARED`],
/// [`SETTINGS_TEMPORARY`] or [`SETTINGS_LOCKED`]; line 2, when present, is the
/// reason (locked) or a note (temporary: account files left out).
pub const SETTINGS_FILE: &str = "/run/recab/settings";
/// The overlay on /etc uses the stored upper.
pub const SETTINGS_SHARED: &str = "shared";
/// The overlay on /etc uses an upper on /run; changes are lost at restart.
pub const SETTINGS_TEMPORARY: &str = "temporary";
/// No overlay: /etc is the root's own, read-only.
pub const SETTINGS_LOCKED: &str = "locked";
/// Where a temporary boot keeps its upper and work folders (on the /run tmpfs).
pub const SETTINGS_TEMPORARY_DIR: &str = "/run/recab/etc-temporary";
/// The overlay options besides the three folders. The lower /etc is another
/// filesystem at every switch between the roots and changes offline at every
/// copy and update; the overlay allows that only while these features were
/// never used on the upper, so they are spelled out rather than left to the
/// kernel's defaults.
pub const SETTINGS_OVERLAY_OPTIONS: &str = "index=off,metacopy=off,redirect_dir=off,xino=off";
/// The account files a temporary boot copies from the stored upper, each only
/// when it is a regular file and not empty.
pub const SETTINGS_ACCOUNT_FILES: &[&str] =
    &["passwd", "group", "shadow", "gshadow", "subuid", "subgid"];
/// The account files of [`SETTINGS_ACCOUNT_FILES`] that must also hold a
/// `root:` line to be copied.
pub const SETTINGS_ACCOUNT_FILES_WITH_ROOT: &[&str] = &["passwd", "group", "shadow"];

/// Paths (relative to /etc) that always come from the root and may be
/// someone's edit: when the upper holds one (a file, a link, a folder, a
/// whiteout or an opaque folder), the init moves it to the set-aside folder of
/// this boot. They name the root's partition (fstab), identify the release
/// (os-release) or are recab's policy for a locked root.
pub const SETTINGS_SET_ASIDE: &[&str] = &[
    "fstab",
    "os-release",
    "systemd/system/systemd-remount-fs.service.d/90-recab-immutable.conf",
    "systemd/system/systemd-update-done.service.d/90-recab-immutable.conf",
    "systemd/system/systemd-firstboot.service.d/90-recab-immutable.conf",
    "systemd/system/ldconfig.service.d/90-recab-immutable.conf",
    "systemd/system/systemd-hwdb-update.service.d/90-recab-immutable.conf",
    "NetworkManager/conf.d/90-recab-immutable.conf",
];

/// Paths (relative to /etc) that are generated from the root and can be made
/// again: when the upper holds one, the init removes it. The account files'
/// `<file>+` names are the lock files busybox, shadow-utils and Recipe make
/// while they change accounts; at boot nothing can hold them, so one left in
/// the upper is from a write that stopped. The trust store's generated output
/// is added by [`settings_remove`].
pub const SETTINGS_REMOVE: &[&str] = &[
    "ld.so.cache",
    "mtab",
    ".updated",
    "udev/hwdb.bin",
    "group+",
    "gshadow+",
    "passwd+",
    "shadow+",
];

/// LevitateOS's trust store output (`update-ca-trust`), relative to /etc.
pub const CA_TRUST_EXTRACTED: &str = "pki/ca-trust/extracted";
/// AcornOS's trust store folder, relative to /etc. `update-ca-certificates`
/// writes [`SSL_CERTS_BUNDLE`] and links there; a person's own certificates may
/// be in it too.
pub const SSL_CERTS: &str = "ssl/certs";
/// The bundle `update-ca-certificates` writes in [`SSL_CERTS`].
pub const SSL_CERTS_BUNDLE: &str = "ssl/certs/ca-certificates.crt";

/// The trust store output of the root at `rootfs`, relative to /etc:
/// [`CA_TRUST_EXTRACTED`] when `etc/pki/ca-trust/extracted` is a folder there
/// (LevitateOS), else [`SSL_CERTS`] when `etc/ssl/certs` exists (AcornOS),
/// else none. A copy of the generated files in the upper would hide the bundle
/// of every later release, so each boot starts from the one the root ships.
pub fn trust_store_output(rootfs: &std::path::Path) -> Option<&'static str> {
    let etc = rootfs.join("etc");
    if std::fs::symlink_metadata(etc.join(CA_TRUST_EXTRACTED)).is_ok_and(|m| m.is_dir()) {
        Some(CA_TRUST_EXTRACTED)
    } else if std::fs::symlink_metadata(etc.join(SSL_CERTS)).is_ok() {
        Some(SSL_CERTS)
    } else {
        None
    }
}

/// LevitateOS's folder of trust store hash links, relative to /etc.
pub const CA_HASH_LINKS: &str = "pki/tls/certs";

/// The folder in which the init removes the trust store's links one by one:
/// [`CA_HASH_LINKS`] for a root whose trust store output is
/// [`CA_TRUST_EXTRACTED`] (LevitateOS), [`SSL_CERTS`] for one whose output is
/// there (AcornOS), else none. Removed are the entries directly in it that are
/// links or whiteouts named `<8 lowercase hex digits>.<digits>`, in
/// [`SSL_CERTS`] also `ca-cert-*.pem` and `ca-local-*.pem`. Every other entry
/// stays. [`SSL_CERTS`] itself goes when it is a link or a whiteout. An
/// [`SSL_CERTS`] folder made again after the root's was removed carries the
/// overlay's mark that hides the root's own: recinit-boot clears it, the
/// script init cannot.
pub fn hash_links(rootfs: &std::path::Path) -> Option<&'static str> {
    trust_store_output(rootfs).map(|output| {
        if output == CA_TRUST_EXTRACTED {
            CA_HASH_LINKS
        } else {
            SSL_CERTS
        }
    })
}

/// Everything the init removes whole from the upper for the root at `rootfs`:
/// [`SETTINGS_REMOVE`] and the trust store's generated output,
/// [`CA_TRUST_EXTRACTED`] or [`SSL_CERTS_BUNDLE`].
pub fn settings_remove(rootfs: &std::path::Path) -> Vec<&'static str> {
    let mut paths = SETTINGS_REMOVE.to_vec();
    paths.extend(trust_store_output(rootfs).map(|output| {
        if output == SSL_CERTS {
            SSL_CERTS_BUNDLE
        } else {
            output
        }
    }));
    paths
}

#[cfg(feature = "inspect")]
#[derive(Debug)]
pub struct InstalledArchive {
    pub kernel_release: String,
    pub files: std::collections::BTreeMap<String, String>,
    pub machines: std::collections::BTreeSet<u16>,
    /// The CPU vendors an uncompressed early-microcode archive in front of
    /// the compressed stream carries; empty for an image without microcode.
    pub microcode: std::collections::BTreeSet<String>,
    /// The installed `/init`'s text (at most 1 MiB, checked while parsing).
    pub init_text: String,
}

/// Decode a gzip (`1f 8b`) or zstd (`28 b5 2f fd`) stream after an optional
/// uncompressed early-microcode prefix.
#[cfg(feature = "inspect")]
pub(crate) fn open_compressed<'a, R: std::io::BufRead + 'a>(
    mut source: R,
) -> std::io::Result<Box<dyn std::io::Read + 'a>> {
    let head = source.fill_buf()?;
    if head.len() >= 4 && head[..4] == [0x28, 0xb5, 0x2f, 0xfd] {
        let dec = zstd::stream::read::Decoder::with_buffer(source)?;
        Ok(Box::new(dec))
    } else if head.len() >= 2 && head[..2] == [0x1f, 0x8b] {
        Ok(Box::new(flate2::bufread::GzDecoder::new(source)))
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "unsupported initramfs compression (expected gzip or zstd)",
        ))
    }
}

/// Parse the whole installed initramfs. It may start with one uncompressed
/// early-microcode archive (see `microcode`), which is skipped after checking
/// it holds nothing but the vendor blobs; the gzip or zstd newc archive follows.
/// Duplicate entries, unsafe paths, malformed
/// trailers and truncated streams must not hide a different executable /init.
#[cfg(feature = "inspect")]
pub fn inspect_installed(path: &std::path::Path) -> std::io::Result<InstalledArchive> {
    use std::collections::{BTreeMap, BTreeSet};
    use std::io::{self, BufReader, Read, Seek};
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid installed initramfs or unsupported A/B boot protocol (needs v4)",
        )
    };
    let mut file = std::fs::File::open(path)?;
    let mut magic = [0u8; 6];
    file.read_exact(&mut magic).map_err(|_| invalid())?;
    let microcode = if &magic == b"070701" {
        file.rewind().map_err(|_| invalid())?;
        crate::microcode::parse_prefix(&mut file).map_err(|_| invalid())?
    } else {
        file.rewind().map_err(|_| invalid())?;
        BTreeSet::new()
    };
    let mut buf_reader = BufReader::new(file);
    let mut archive = open_compressed(&mut buf_reader).map_err(|_| invalid())?;
    let mut names = BTreeSet::new();
    let mut files = BTreeMap::new();
    let mut machines = BTreeSet::new();
    let mut release = None;
    let mut init_text = String::new();
    let mut total = 0u64;
    let mut executable_init = false;
    loop {
        let mut header = [0u8; 110];
        archive.read_exact(&mut header)?;
        if &header[..6] != b"070701" {
            return Err(invalid());
        }
        let hex = |a, b| -> io::Result<u64> {
            u64::from_str_radix(
                std::str::from_utf8(&header[a..b]).map_err(|_| invalid())?,
                16,
            )
            .map_err(|_| invalid())
        };
        let mode = hex(14, 22)?;
        let size = hex(54, 62)?;
        let count = hex(94, 102)?;
        if !(1..=4096).contains(&count) || names.len() > 100_000 {
            return Err(invalid());
        }
        total = total.checked_add(size).ok_or_else(invalid)?;
        if total > 512 * 1024 * 1024 {
            return Err(invalid());
        }
        let mut name = vec![0; count as usize];
        archive.read_exact(&mut name)?;
        if name.pop() != Some(0) {
            return Err(invalid());
        }
        let mut padding = [0u8; 3];
        archive.read_exact(&mut padding[..((4 - (110 + count) % 4) % 4) as usize])?;
        if name == b"TRAILER!!!" {
            if size != 0 || !executable_init {
                return Err(invalid());
            }
            let mut tail = [0u8; 4096];
            loop {
                let n = archive.read(&mut tail)?;
                if n == 0 {
                    break;
                }
                if tail[..n].iter().any(|b| *b != 0) {
                    return Err(invalid());
                }
            }
            drop(archive);
            if buf_reader.read(&mut [0u8; 1])? != 0 {
                return Err(invalid());
            }
            return Ok(InstalledArchive {
                kernel_release: release.ok_or_else(invalid)?,
                files,
                machines,
                microcode,
                init_text,
            });
        }
        let name = std::str::from_utf8(&name)
            .map_err(|_| invalid())?
            .trim_start_matches("./")
            .to_string();
        if name.is_empty() || name == "." {
            if mode & 0o170000 != 0o040000 || size != 0 || !names.insert(String::new()) {
                return Err(invalid());
            }
            continue;
        }
        if !std::path::Path::new(&name)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
            || !names.insert(name.clone())
        {
            return Err(invalid());
        }
        if !matches!(mode & 0o170000, 0o100000 | 0o040000 | 0o120000)
            || (mode & 0o170000 != 0o040000 && hex(38, 46)? != 1)
        {
            return Err(invalid());
        }
        let mut left = size;
        let mut prefix = Vec::new();
        let mut init = Vec::new();
        let mut buffer = [0u8; 64 * 1024];
        while left > 0 {
            let n = (left as usize).min(buffer.len());
            archive.read_exact(&mut buffer[..n])?;
            if prefix.len() < 64 {
                prefix.extend_from_slice(&buffer[..n.min(64 - prefix.len())]);
            }
            if name == "init" {
                if size > 1024 * 1024 {
                    return Err(invalid());
                }
                init.extend_from_slice(&buffer[..n]);
            }
            left -= n as u64;
        }
        if prefix.starts_with(b"\x7fELF") {
            if prefix.len() < 64 || prefix[4] != 2 || prefix[5] != 1 {
                return Err(invalid());
            }
            machines.insert(u16::from_le_bytes([prefix[18], prefix[19]]));
        }
        if mode & 0o170000 == 0o100000 {
            // Callers only test membership (contains_key), never per-file digests.
            files.insert(name.clone(), String::new());
        }
        if name == "init" {
            if mode & 0o170000 != 0o100000 || mode & 0o111 == 0 {
                return Err(invalid());
            }
            let text = std::str::from_utf8(&init).map_err(|_| invalid())?;
            if !text.lines().any(|l| l == IMMUTABLE_INIT_MARKER) {
                return Err(invalid());
            }
            let versions = text
                .lines()
                .filter_map(|l| l.strip_prefix("# recab-kernel-release="))
                .collect::<Vec<_>>();
            if versions.len() != 1
                || !versions[0]
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".+_-".contains(&b))
                || versions[0].is_empty()
            {
                return Err(invalid());
            }
            release = Some(versions[0].to_string());
            init_text = text.to_string();
            executable_init = true;
        }
        archive.read_exact(&mut padding[..((4 - size % 4) % 4) as usize])?;
    }
}
#[cfg(feature = "inspect")]
pub fn check_immutable_initramfs(path: &std::path::Path) -> std::io::Result<()> {
    inspect_installed(path).map(|_| ())
}

/// Whether `archive` (see [`inspect_installed`]) can unlock an encrypted
/// root: its `/init` carries the unlock step and it ships `cryptsetup`.
#[cfg(feature = "inspect")]
pub fn has_luks_unlock(archive: &InstalledArchive) -> bool {
    archive.files.contains_key(LUKS_CRYPTSETUP) && archive.init_text.lines().any(|l| l == LUKS_INIT_MARKER)
}

/// Refuse an initramfs that cannot unlock an encrypted root, naming what it
/// lacks. Plain disks boot with it anyway; encrypted ones would not.
#[cfg(feature = "inspect")]
pub fn check_luks_unlock_initramfs(path: &std::path::Path) -> std::io::Result<()> {
    let archive = inspect_installed(path)?;
    if has_luks_unlock(&archive) {
        return Ok(());
    }
    let mut missing = Vec::new();
    if !archive.init_text.lines().any(|l| l == LUKS_INIT_MARKER) {
        missing.push(format!("the unlock step ({LUKS_INIT_MARKER} in /init)"));
    }
    if !archive.files.contains_key(LUKS_CRYPTSETUP) {
        missing.push(format!("{LUKS_CRYPTSETUP} and its libraries"));
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        format!("no unlock for an encrypted root: missing {}", missing.join(" and ")),
    ))
}

/// Content/type identity of a module tree; independent of build-host ownership
/// and extraction timestamps. Symlinks are recorded, never followed.
#[cfg(feature = "inspect")]
pub fn modules_digest(root: &std::path::Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    use std::{
        fs,
        io::{self, Read},
        os::unix::ffi::OsStrExt,
        path::Path,
    };
    fn walk(root: &Path, rel: &Path, hash: &mut Sha256) -> io::Result<()> {
        let mut entries = fs::read_dir(root.join(rel))?.collect::<io::Result<Vec<_>>>()?;
        entries.sort_by_key(|e| e.file_name());
        for item in entries {
            let p = rel.join(item.file_name());
            let m = fs::symlink_metadata(item.path())?;
            let bytes = p.as_os_str().as_bytes();
            hash.update((bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
            if m.is_dir() {
                hash.update(b"d");
                walk(root, &p, hash)?;
            } else if m.file_type().is_symlink() {
                let value = fs::read_link(item.path())?;
                hash.update(b"l");
                hash.update((value.as_os_str().len() as u64).to_le_bytes());
                hash.update(value.as_os_str().as_bytes());
            } else if m.is_file() {
                hash.update(b"f");
                let mut content = Sha256::new();
                let mut file = fs::File::open(item.path())?;
                let mut buffer = [0u8; 65536];
                loop {
                    let n = file.read(&mut buffer)?;
                    if n == 0 {
                        break;
                    }
                    content.update(&buffer[..n]);
                }
                hash.update(content.finalize());
            } else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "special file in kernel modules",
                ));
            }
        }
        Ok(())
    }
    let mut hash = Sha256::new();
    walk(root, Path::new(""), &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}
