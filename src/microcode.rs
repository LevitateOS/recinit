//! The early-microcode archive in front of an initramfs: one uncompressed newc
//! archive holding the directories `kernel`, `kernel/x86` and
//! `kernel/x86/microcode` and one file per vendor,
//! `kernel/x86/microcode/GenuineIntel.bin` and
//! `kernel/x86/microcode/AuthenticAMD.bin`, which is what the kernel's early
//! microcode loader reads. recinit writes these bytes before the gzip stream;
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
/// gzip stream.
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
