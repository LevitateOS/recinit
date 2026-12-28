//! The early-microcode archive in front of an initramfs: one uncompressed newc
//! archive holding the directories `kernel`, `kernel/x86` and
//! `kernel/x86/microcode` and one file per vendor,
//! `kernel/x86/microcode/GenuineIntel.bin` and
//! `kernel/x86/microcode/AuthenticAMD.bin`, which is what the kernel's early
//! microcode loader reads. recinit writes these bytes before the compressed stream;
//! `installed` skips them when it parses the installed initramfs.

use anyhow::{Context, Result, bail};
use std::collections::BTreeSet;
use std::io::Read;
use std::path::Path;

/// The vendors an installed initramfs carries microcode for.
pub const VENDORS: &[&str] = &["AuthenticAMD", "GenuineIntel"];

fn member(vendor: &str) -> String {
    format!("kernel/x86/microcode/{vendor}.bin")
}

/// Read the one uncompressed newc archive at the start of `reader` (up to and
/// through its `TRAILER!!!` padding) and return the vendors it carries. Any
/// other member is refused, so a second `/init` cannot hide in front of the
/// compressed stream.
pub fn parse_prefix<R: Read>(reader: &mut R) -> Result<BTreeSet<String>> {
    let mut vendors = BTreeSet::new();
    let mut total = 0u64;
    loop {
        let mut header = [0u8; 110];
        reader
            .read_exact(&mut header)
            .context("reading the microcode archive")?;
        if &header[..6] != b"070701" {
            bail!("the microcode archive is not a newc cpio archive");
        }
        let hex = |from: usize, to: usize| -> Result<u64> {
            let text = std::str::from_utf8(&header[from..to])
                .context("the microcode archive has a malformed header")?;
            u64::from_str_radix(text, 16).context("the microcode archive has a malformed header")
        };
        let size = hex(54, 62)?;
        let namesize = hex(94, 102)?;
        if namesize == 0 || namesize > 4096 {
            bail!("the microcode archive has a malformed member name");
        }
        let mut name = vec![0u8; namesize as usize];
        reader
            .read_exact(&mut name)
            .context("reading the microcode archive")?;
        if name.pop() != Some(0) {
            bail!("the microcode archive has a member name without its NUL");
        }
        // Header and name are padded to a 4-byte boundary, and so is member data.
        let pad = ((4 - (110 + namesize as usize) % 4) % 4) as u64;
        let data_pad = ((4 - (size as usize) % 4) % 4) as u64;
        let raw = String::from_utf8(name)
            .context("the microcode archive has a member name the archive cannot hold")?;
        let name = raw.strip_prefix("./").unwrap_or(&raw);
        let skip = |reader: &mut R, n: u64| -> Result<()> {
            let mut left = n;
            let mut buffer = [0u8; 64 * 1024];
            while left > 0 {
                let take = left.min(buffer.len() as u64) as usize;
                reader
                    .read_exact(&mut buffer[..take])
                    .context("reading the microcode archive")?;
                left -= take as u64;
            }
            Ok(())
        };
        if name == "TRAILER!!!" {
            if size != 0 {
                bail!("the microcode archive has a TRAILER!!! with data");
            }
            skip(reader, pad)?;
            break;
        }
        match VENDORS.iter().find(|v| member(v) == name) {
            Some(vendor) => {
                total = total
                    .checked_add(size)
                    .context("the microcode archive is too large")?;
                if total > 64 * 1024 * 1024 {
                    bail!("the microcode archive is larger than 64 MiB");
                }
                skip(reader, size)?;
                skip(reader, data_pad)?;
                skip(reader, pad)?;
                vendors.insert(vendor.to_string());
            }
            None if ["kernel", "kernel/x86", "kernel/x86/microcode"].contains(&name) => {
                if size != 0 {
                    bail!("the microcode archive has data in {name}");
                }
                skip(reader, pad)?;
            }
            None => {
                bail!(
                    "the microcode archive holds {name}, which the kernel's early loader does not read"
                );
            }
        }
    }
    Ok(vendors)
}

/// Read an early-microcode archive file for the initramfs builders: it must
/// hold both vendors. Without the flag the builders make an image without
/// microcode and say so.
pub fn read_archive(path: &Path) -> Result<Vec<u8>> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let mut rest = bytes.as_slice();
    let vendors =
        parse_prefix(&mut rest).with_context(|| format!("checking {}", path.display()))?;
    if !rest.is_empty() {
        bail!("{} has data after its cpio trailer", path.display());
    }
    require_vendors(&vendors, &path.display().to_string())?;
    Ok(bytes)
}

/// Fail unless `vendors` holds every vendor the kernel's early loader reads.
pub fn require_vendors(vendors: &BTreeSet<String>, what: &str) -> Result<()> {
    for vendor in VENDORS {
        if !vendors.contains(*vendor) {
            bail!("{what} has no microcode for {vendor}; an installed initramfs carries both vendors");
        }
    }
    Ok(())
}

/// Concatenate every regular file in `dir` in name order: one vendor's blobs
/// for the early archive. Only blob-shaped names count; any other file is
/// skipped. A compressed blob (a blob-shaped name plus `.xz` or `.zst`) is
/// refused rather than skipped or embedded unread: the kernel's early loader
/// reads raw microcode.
#[cfg(feature = "builder")]
pub fn concat_dir(dir: &Path) -> Result<Vec<u8>> {
    let mut names: Vec<std::ffi::OsString> = std::fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .map(|entry| {
            entry
                .with_context(|| format!("reading {}", dir.display()))
                .map(|entry| entry.file_name())
        })
        .collect::<Result<Vec<_>>>()?;
    // Only blob-shaped names are microcode (family-model-stepping, all
    // hex): a README riding along in a future package must not be
    // concatenated into the blobs the kernel loads.
    let blob_shaped = |text: &str| {
        text.bytes().next().is_some_and(|b| b.is_ascii_hexdigit())
            && text.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
    };
    // A compressed blob has a blob-shaped stem: refuse it before the filter
    // below would skip it unseen.
    for name in &names {
        let Some(text) = name.to_str() else { continue };
        let stem = text.strip_suffix(".xz").or_else(|| text.strip_suffix(".zst"));
        if stem.is_some_and(blob_shaped) {
            bail!("{text} is compressed; the early archive carries raw microcode blobs");
        }
    }
    names.retain(|name| name.to_str().is_some_and(blob_shaped));
    names.sort();
    if names.is_empty() {
        bail!("{} holds no microcode blobs", dir.display());
    }
    let mut blobs = Vec::new();
    for name in &names {
        let path = dir.join(name);
        if !std::fs::symlink_metadata(&path)
            .with_context(|| format!("reading {}", path.display()))?
            .is_file()
        {
            bail!("{} is not a regular microcode blob", path.display());
        }
        blobs.extend_from_slice(
            &std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?,
        );
    }
    Ok(blobs)
}

/// The same, for the files in `dir` whose name starts with `prefix` (the AMD
/// blobs share the tree with a README).
#[cfg(feature = "builder")]
pub fn concat_prefix(dir: &Path, prefix: &str) -> Result<Vec<u8>> {
    let mut names: Vec<std::ffi::OsString> = std::fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .map(|entry| {
            entry
                .with_context(|| format!("reading {}", dir.display()))
                .map(|entry| entry.file_name())
        })
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .filter(|name| name.to_str().is_some_and(|name| name.starts_with(prefix)))
        .collect();
    names.sort();
    if names.is_empty() {
        bail!("{} holds no microcode blobs starting with {prefix}", dir.display());
    }
    let mut blobs = Vec::new();
    for name in &names {
        let path = dir.join(name);
        blobs.extend_from_slice(
            &std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?,
        );
    }
    Ok(blobs)
}

/// Assemble one uncompressed newc archive from `(vendor, blobs)` pairs: the
/// directories the kernel's early loader walks and one blob file per vendor.
/// Vendors are sorted, so the same blobs always give the same bytes.
#[cfg(feature = "builder")]
pub fn early_archive(vendors: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut sorted: Vec<(&str, &[u8])> =
        vendors.iter().map(|(vendor, blobs)| (*vendor, blobs.as_slice())).collect();
    sorted.sort_by_key(|(vendor, _)| *vendor);
    let mut archive = Vec::new();
    {
        let mut writer = crate::cpio::CpioWriter::new(&mut archive);
        for dir in ["kernel", "kernel/x86", "kernel/x86/microcode"] {
            writer.add_bytes(dir, 0o040000 | 0o755, &[]).expect("writing to a Vec cannot fail");
        }
        for (vendor, blobs) in &sorted {
            writer
                .add_bytes(&member(vendor), 0o100000 | 0o644, blobs)
                .expect("writing to a Vec cannot fail");
        }
        writer.finish().expect("writing to a Vec cannot fail");
    }
    archive
}

/// Detect the running machine's x86 CPU vendor (`GenuineIntel` or `AuthenticAMD`)
/// from `/proc/cpuinfo`. Returns `None` on unrecognized or unreadable hosts.
pub fn host_cpu_vendor() -> Option<&'static str> {
    let text = std::fs::read_to_string("/proc/cpuinfo").ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("vendor_id") {
            let value = rest.split_once(':')?.1.trim();
            return VENDORS.iter().copied().find(|&v| v == value);
        }
    }
    None
}

/// Read the system's configured console keymap: systemd's `KEYMAP=...` in
/// `<root>/etc/vconsole.conf`, or OpenRC's `keymap="..."` in
/// `<root>/etc/conf.d/loadkeys`, falling back to `"us"`.
pub fn configured_keymap(root: &Path) -> String {
    fn value(root: &Path, file: &str, key: &str) -> Option<String> {
        let text = std::fs::read_to_string(root.join(file)).ok()?;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some(rest) = line.strip_prefix(key) else {
                continue;
            };
            let Some(val) = rest.trim_start_matches([' ', '\t']).strip_prefix('=') else {
                continue;
            };
            let cleaned = val.trim().trim_matches('"').trim_matches('\'');
            if !cleaned.is_empty() {
                return Some(cleaned.to_string());
            }
        }
        None
    }
    value(root, "etc/vconsole.conf", "KEYMAP")
        .or_else(|| value(root, "etc/conf.d/loadkeys", "keymap"))
        .unwrap_or_else(|| "us".to_string())
}

fn read_exact_or_eof<R: Read>(r: &mut R, buf: &mut [u8]) -> Result<bool> {
    let mut off = 0;
    while off < buf.len() {
        let n = r.read(&mut buf[off..])?;
        if n == 0 {
            if off == 0 {
                return Ok(false);
            }
            bail!("unexpected EOF in cpio stream");
        }
        off += n;
    }
    Ok(true)
}

fn skip_bytes<R: Read>(r: &mut R, mut n: usize) -> Result<()> {
    let mut buf = [0u8; 64 * 1024];
    while n > 0 {
        let take = n.min(buf.len());
        r.read_exact(&mut buf[..take])?;
        n -= take;
    }
    Ok(())
}

const MAX_TAILOR_DECOMPRESSED_BYTES: u64 = 512 * 1024 * 1024;
const MAX_MICROCODE_PREFIX_BYTES: u64 = 64 * 1024 * 1024;

struct CappedReader<R> {
    inner: R,
    remaining: u64,
}

impl<R: Read> Read for CappedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.remaining == 0 {
            let mut probe = [0u8; 1];
            return match self.inner.read(&mut probe)? {
                0 => Ok(0),
                _ => Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "decompressed initramfs exceeds 512 MiB cap",
                )),
            };
        }
        let take = (buf.len() as u64).min(self.remaining) as usize;
        let n = self.inner.read(&mut buf[..take])?;
        self.remaining -= n as u64;
        Ok(n)
    }
}

fn create_temp_sibling_nofollow(dst: &Path) -> Result<(std::path::PathBuf, std::fs::File)> {
    use std::os::unix::fs::OpenOptionsExt;
    const LINUX_O_NOFOLLOW: i32 = 0o400000;
    let name = dst.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
    let mut urandom = std::fs::File::open("/dev/urandom").context("opening /dev/urandom")?;
    for _ in 0..16 {
        let mut bytes = [0u8; 8];
        urandom.read_exact(&mut bytes).context("reading /dev/urandom")?;
        let mut suffix = String::with_capacity(16);
        for b in bytes {
            use std::fmt::Write as _;
            let _ = write!(&mut suffix, "{b:02x}");
        }
        let tmp = dst.with_file_name(format!(".{name}.tmp-{suffix}"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(LINUX_O_NOFOLLOW)
            .mode(0o644)
            .open(&tmp)
        {
            Ok(file) => return Ok((tmp, file)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(anyhow::Error::new(err)
                    .context(format!("creating tailored initramfs temp {}", tmp.display())));
            }
        }
    }
    bail!("failed to allocate unique temp file for {}", dst.display())
}

fn commit_temp_vfat_safe(tmp: &Path, dst: &Path) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    const LINUX_O_NOFOLLOW: i32 = 0o400000;
    const LINUX_O_DIRECTORY: i32 = 0o200000;
    const LINUX_EINVAL: i32 = 22;
    std::fs::rename(tmp, dst)
        .with_context(|| format!("renaming '{}' to '{}'", tmp.display(), dst.display()))?;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(LINUX_O_NOFOLLOW)
        .open(dst)
        .and_then(|f| f.sync_all())
        .with_context(|| format!("syncing '{}'", dst.display()))?;
    if let Some(parent) = dst.parent().filter(|p| !p.as_os_str().is_empty()) {
        if let Err(err) = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(LINUX_O_DIRECTORY)
            .open(parent)
            .and_then(|d| d.sync_all())
        {
            if err.raw_os_error() != Some(LINUX_EINVAL) {
                return Err(anyhow::Error::new(err)
                    .context(format!("syncing '{}'", parent.display())));
            }
        }
    }
    Ok(())
}

/// Tailor an installed `initramfs.img` for this machine by streaming directly
/// to disk (avoiding 4× full-archive RAM copies):
/// 1. Stripping the non-matching CPU vendor's early microcode blob (when
///    `/proc/cpuinfo` identifies `GenuineIntel` or `AuthenticAMD` and the
///    prefix carries that vendor).
/// 2. Filtering `usr/share/recinit/kmaps/*.bmap` in the compressed cpio stream
///    to keep only `us.bmap` and `<keymap>.bmap`.
/// 3. Re-compressing the ESP stream with ZSTD level 3 for fast kernel
///    decompression at boot.
///
/// The unlock step stays on every machine, also one without encryption: the
/// disk may be encrypted later, and its keyboard drivers serve the emergency
/// shell too.
///
/// Accepts either gzip (`1f 8b`) or zstd (`28 b5 2f fd`) trailing streams.
/// Writes the tailored image to `dst` atomically (vfat-safe: no `fchmod` on
/// ESP) and returns `Ok(true)` if written, or `Ok(false)` if `src` had an
/// unexpected layout (caller should copy verbatim).
pub fn tailor_initramfs_for_host(
    src: &Path,
    dst: &Path,
    keymap: Option<&str>,
) -> Result<bool> {
    use std::io::{BufReader, BufWriter, Seek, SeekFrom, Write};
    let mut in_file =
        std::fs::File::open(src).with_context(|| format!("reading {}", src.display()))?;
    let host_vendor = host_cpu_vendor();

    let mut magic = [0u8; 6];
    let has_prefix = in_file.read_exact(&mut magic).is_ok() && &magic == b"070701";
    in_file.seek(SeekFrom::Start(0))?;

    let (tmp_path, raw_out) = create_temp_sibling_nofollow(dst)?;
    let write_res: Result<bool> = (|| {
        let mut out_file = BufWriter::with_capacity(256 * 1024, raw_out);

        // 1. Optional uncompressed early-microcode newc cpio prefix.
        if has_prefix {
            // First scan prefix headers only to verify allowlist layout and check for host vendor.
            let mut found_host = false;
            let mut parse_ok = true;
            let mut saw_trailer = false;
            let mut prefix_len = 0u64;
            let mut prefix_data_total = 0u64;
            loop {
                let mut hdr = [0u8; 110];
                if in_file.read_exact(&mut hdr).is_err() || &hdr[..6] != b"070701" {
                    parse_ok = false;
                    break;
                }
                let hex = |from: usize, to: usize| -> Option<usize> {
                    let s = std::str::from_utf8(&hdr[from..to]).ok()?;
                    usize::from_str_radix(s, 16).ok()
                };
                let (Some(size), Some(namesize)) = (hex(54, 62), hex(94, 102)) else {
                    parse_ok = false;
                    break;
                };
                if namesize == 0 || namesize > 4096 {
                    parse_ok = false;
                    break;
                }
                let name_pad = (4 - (110 + namesize) % 4) % 4;
                let data_pad = (4 - (size % 4)) % 4;
                let mut name_bytes = vec![0u8; namesize];
                if in_file.read_exact(&mut name_bytes).is_err() || name_bytes.last() != Some(&0) {
                    parse_ok = false;
                    break;
                }
                let Ok(name_str) = std::str::from_utf8(&name_bytes[..namesize - 1]) else {
                    parse_ok = false;
                    break;
                };
                let trimmed = name_str.strip_prefix("./").unwrap_or(name_str);
                let Some(skip_total) = (name_pad as u64)
                    .checked_add(size as u64)
                    .and_then(|v| v.checked_add(data_pad as u64))
                else {
                    parse_ok = false;
                    break;
                };
                let Ok(skip_i64) = i64::try_from(skip_total) else {
                    parse_ok = false;
                    break;
                };
                if trimmed == "TRAILER!!!" {
                    if size != 0 {
                        parse_ok = false;
                        break;
                    }
                    if in_file.seek(SeekFrom::Current(skip_i64)).is_err() {
                        parse_ok = false;
                        break;
                    }
                    prefix_len = match prefix_len
                        .checked_add(110 + namesize as u64)
                        .and_then(|v| v.checked_add(skip_total))
                    {
                        Some(v) => v,
                        None => {
                            parse_ok = false;
                            break;
                        }
                    };
                    saw_trailer = true;
                    break;
                }
                // Enforce the same microcode allowlist as parse_prefix.
                if let Some(vendor) = VENDORS.iter().find(|v| member(v) == trimmed) {
                    prefix_data_total = match prefix_data_total.checked_add(size as u64) {
                        Some(v) if v <= MAX_MICROCODE_PREFIX_BYTES => v,
                        _ => {
                            parse_ok = false;
                            break;
                        }
                    };
                    if host_vendor == Some(*vendor) {
                        found_host = true;
                    }
                } else if ["kernel", "kernel/x86", "kernel/x86/microcode"].contains(&trimmed) {
                    if size != 0 {
                        parse_ok = false;
                        break;
                    }
                } else {
                    parse_ok = false;
                    break;
                }
                if in_file.seek(SeekFrom::Current(skip_i64)).is_err() {
                    parse_ok = false;
                    break;
                }
                prefix_len = match prefix_len
                    .checked_add(110 + namesize as u64)
                    .and_then(|v| v.checked_add(skip_total))
                {
                    Some(v) => v,
                    None => {
                        parse_ok = false;
                        break;
                    }
                };
            }
            if !(parse_ok && saw_trailer) {
                return Ok(false);
            }
            in_file.seek(SeekFrom::Start(0))?;
            if let (Some(vendor), true) = (host_vendor, found_host) {
                let want_member = member(vendor);
                loop {
                    let mut hdr = [0u8; 110];
                    in_file.read_exact(&mut hdr)?;
                    let hex = |from: usize, to: usize| -> Result<usize> {
                        let s = std::str::from_utf8(&hdr[from..to])?;
                        Ok(usize::from_str_radix(s, 16)?)
                    };
                    let size = hex(54, 62)?;
                    let namesize = hex(94, 102)?;
                    let name_pad = (4 - (110 + namesize) % 4) % 4;
                    let data_pad = (4 - (size % 4)) % 4;
                    let mut name_bytes = vec![0u8; namesize];
                    in_file.read_exact(&mut name_bytes)?;
                    skip_bytes(&mut in_file, name_pad)?;
                    let name_str = std::str::from_utf8(&name_bytes[..namesize - 1])?;
                    let trimmed = name_str.strip_prefix("./").unwrap_or(name_str);
                    if trimmed == "TRAILER!!!" {
                        if size != 0 {
                            return Ok(false);
                        }
                        write_raw_cpio_stream(&mut out_file, &hdr, &name_bytes, &mut in_file, 0)?;
                        break;
                    }
                    let is_other_vendor = VENDORS
                        .iter()
                        .any(|v| member(v) == trimmed && trimmed != want_member);
                    let is_allowed = VENDORS.iter().any(|v| member(v) == trimmed)
                        || (["kernel", "kernel/x86", "kernel/x86/microcode"].contains(&trimmed)
                            && size == 0);
                    if !is_allowed {
                        return Ok(false);
                    }
                    if is_other_vendor {
                        skip_bytes(&mut in_file, size + data_pad)?;
                    } else {
                        write_raw_cpio_stream(&mut out_file, &hdr, &name_bytes, &mut in_file, size)?;
                        skip_bytes(&mut in_file, data_pad)?;
                    }
                }
            } else {
                let mut take = (&in_file).take(prefix_len);
                std::io::copy(&mut take, &mut out_file)?;
            }
        }

        // 2. Trailing gzip- or zstd-compressed initramfs cpio stream.
        let stream_pos = in_file.stream_position()?;
        let mut buf_in = BufReader::with_capacity(256 * 1024, in_file);
        let head = std::io::BufRead::fill_buf(&mut buf_in)?;
        let is_gzip = head.len() >= 2 && head[..2] == [0x1f, 0x8b];
        let is_zstd = head.len() >= 4 && head[..4] == [0x28, 0xb5, 0x2f, 0xfd];
        if is_gzip || is_zstd {
            let inner_dec: Box<dyn Read> = if is_zstd {
                Box::new(zstd::stream::read::Decoder::with_buffer(&mut buf_in)?)
            } else {
                Box::new(flate2::bufread::GzDecoder::new(&mut buf_in))
            };
            let mut dec = CappedReader {
                inner: inner_dec,
                remaining: MAX_TAILOR_DECOMPRESSED_BYTES,
            };
            let mut first_hdr = [0u8; 110];
            let is_cpio = read_exact_or_eof(&mut dec, &mut first_hdr).unwrap_or(false)
                && &first_hdr[..6] == b"070701";
            if !is_cpio {
                drop(dec);
                let mut f = std::fs::File::open(src)?;
                f.seek(SeekFrom::Start(stream_pos))?;
                std::io::copy(&mut f, &mut out_file)?;
            } else {
                let want_bmap = keymap.map(|km| format!("{km}.bmap"));
                let mut enc = zstd::stream::write::Encoder::new(&mut out_file, 3)?;
                let mut pending_hdr = Some(first_hdr);
                let mut ok = true;
                let mut saw_trailer = false;
                loop {
                    let hdr = match pending_hdr.take() {
                        Some(h) => h,
                        None => {
                            let mut h = [0u8; 110];
                            if !read_exact_or_eof(&mut dec, &mut h).unwrap_or(false) {
                                ok = false;
                                break;
                            }
                            h
                        }
                    };
                    if &hdr[..6] != b"070701" {
                        ok = false;
                        break;
                    }
                    let hex = |from: usize, to: usize| -> Option<usize> {
                        let s = std::str::from_utf8(&hdr[from..to]).ok()?;
                        usize::from_str_radix(s, 16).ok()
                    };
                    let (Some(size), Some(namesize)) = (hex(54, 62), hex(94, 102)) else {
                        ok = false;
                        break;
                    };
                    if namesize == 0 || namesize > 4096 {
                        ok = false;
                        break;
                    }
                    let name_pad = (4 - (110 + namesize) % 4) % 4;
                    let data_pad = (4 - (size % 4)) % 4;
                    let mut name_bytes = vec![0u8; namesize];
                    if dec.read_exact(&mut name_bytes).is_err() || name_bytes.last() != Some(&0) {
                        ok = false;
                        break;
                    }
                    if skip_bytes(&mut dec, name_pad).is_err() {
                        ok = false;
                        break;
                    }
                    let name_str =
                        std::str::from_utf8(&name_bytes[..namesize - 1]).unwrap_or("");
                    let trimmed = name_str.strip_prefix("./").unwrap_or(name_str);

                    if trimmed == "TRAILER!!!" {
                        if size != 0 {
                            ok = false;
                            break;
                        }
                        if write_raw_cpio_stream(&mut enc, &hdr, &name_bytes, &mut dec, 0).is_err() {
                            ok = false;
                            break;
                        }
                        saw_trailer = true;
                        break;
                    }

                    let skip_bmap = trimmed
                        .strip_prefix("usr/share/recinit/kmaps/")
                        .is_some_and(|f| {
                            f.ends_with(".bmap")
                                && want_bmap
                                    .as_deref()
                                    .is_some_and(|want| f != "us.bmap" && f != want)
                        });
                    if !skip_bmap {
                        if write_raw_cpio_stream(&mut enc, &hdr, &name_bytes, &mut dec, size).is_err() {
                            ok = false;
                            break;
                        }
                    } else if skip_bytes(&mut dec, size).is_err() {
                        ok = false;
                        break;
                    }
                    if skip_bytes(&mut dec, data_pad).is_err() {
                        ok = false;
                        break;
                    }
                }
                // Drain remaining decompressed bytes (only NUL padding allowed) so the
                // stream checksum/footer is checked within the 512 MiB cap.
                let mut whole = true;
                if ok && saw_trailer {
                    let mut tail = [0u8; 4096];
                    loop {
                        match dec.read(&mut tail) {
                            Ok(0) => break,
                            Ok(n) => {
                                if tail[..n].iter().any(|b| *b != 0) {
                                    whole = false;
                                    break;
                                }
                            }
                            Err(_) => {
                                whole = false;
                                break;
                            }
                        }
                    }
                }
                drop(dec);
                let trailing_ok = if ok && saw_trailer && whole {
                    matches!(buf_in.read(&mut [0u8; 1]), Ok(0))
                } else {
                    false
                };
                if ok && saw_trailer && whole && trailing_ok {
                    enc.finish()?;
                } else {
                    drop(enc);
                    return Ok(false);
                }
            }
        } else {
            std::io::copy(&mut buf_in, &mut out_file)?;
        }

        out_file.flush()?;
        out_file.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        Ok(true)
    })();

    match write_res {
        Ok(true) => {
            if let Err(err) = commit_temp_vfat_safe(&tmp_path, dst) {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(err);
            }
            Ok(true)
        }
        Ok(false) => {
            let _ = std::fs::remove_file(&tmp_path);
            Ok(false)
        }
        Err(err) => {
            let _ = std::fs::remove_file(&tmp_path);
            Err(err)
        }
    }
}

fn write_raw_cpio_stream<W: std::io::Write, R: Read>(
    out: &mut W,
    hdr: &[u8; 110],
    name_bytes: &[u8],
    src: &mut R,
    size: usize,
) -> Result<()> {
    out.write_all(hdr)?;
    out.write_all(name_bytes)?;
    let name_pad = (4 - (110 + name_bytes.len()) % 4) % 4;
    if name_pad > 0 {
        out.write_all(&[0u8; 3][..name_pad])?;
    }
    if size > 0 {
        let mut take = src.take(size as u64);
        std::io::copy(&mut take, out)?;
    }
    let data_pad = (4 - (size % 4)) % 4;
    if data_pad > 0 {
        out.write_all(&[0u8; 3][..data_pad])?;
    }
    Ok(())
}
