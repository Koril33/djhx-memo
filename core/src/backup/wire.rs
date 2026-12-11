//! Bounded ZIP structural admission before constructing the ZIP crate index.

use super::*;
use std::collections::BTreeSet;
use std::io::{BufWriter, SeekFrom};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const END: u32 = 0x0605_4b50;
const END64: u32 = 0x0606_4b50;
const LOCATOR64: u32 = 0x0706_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const LOCAL: u32 = 0x0403_4b50;
const DESCRIPTOR: u32 = 0x0807_4b50;
const SENTINEL32: u64 = u32::MAX as u64;
const SENTINEL16: u64 = u16::MAX as u64;
const HAS_DESCRIPTOR: u16 = 1 << 3;
const UTF8: u16 = 1 << 11;

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(b[at..at + 2].try_into().unwrap())
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

fn sum(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b).ok_or(BackupError::Format)
}

fn read<const N: usize>(zip: &mut impl Read) -> Result<[u8; N]> {
    let mut bytes = [0u8; N];
    zip.read_exact(&mut bytes)
        .map_err(|_| BackupError::Corrupt)?;
    Ok(bytes)
}

fn directory(zip: &mut (impl Read + Seek), size: u64) -> Result<(usize, u64, u64)> {
    let end_at = size.checked_sub(22).ok_or(BackupError::Format)?;
    zip.seek(SeekFrom::Start(end_at))?;
    let b = read::<22>(zip)?;
    if u32_at(&b, 0) != END || u16_at(&b, 4) != 0 || u16_at(&b, 6) != 0 || u16_at(&b, 20) != 0 {
        return Err(BackupError::Format);
    }
    let here = u16_at(&b, 8) as u64;
    let count = u16_at(&b, 10) as u64;
    let bytes = u32_at(&b, 12) as u64;
    let offset = u32_at(&b, 16) as u64;
    let locator_at = end_at.checked_sub(20).ok_or(BackupError::Format)?;
    zip.seek(SeekFrom::Start(locator_at))?;
    let locator = read::<20>(zip)?;
    let (count, bytes, offset, stop) = if u32_at(&locator, 0) == LOCATOR64 {
        let header_offset = u64_at(&locator, 8);
        if u32_at(&locator, 4) != 0
            || u32_at(&locator, 16) != 1
            || sum(header_offset, 56)? != locator_at
        {
            return Err(BackupError::Format);
        }
        zip.seek(SeekFrom::Start(header_offset))?;
        let h = read::<56>(zip)?;
        if u32_at(&h, 0) != END64
            || u64_at(&h, 4) != 44
            || u32_at(&h, 16) != 0
            || u32_at(&h, 20) != 0
        {
            return Err(BackupError::Format);
        }
        let actual_count = u64_at(&h, 32);
        let actual_bytes = u64_at(&h, 40);
        let actual_offset = u64_at(&h, 48);
        if u64_at(&h, 24) != actual_count
            || (count != SENTINEL16 && count != actual_count)
            || (here != SENTINEL16 && here != actual_count)
            || (bytes != SENTINEL32 && bytes != actual_bytes)
            || (offset != SENTINEL32 && offset != actual_offset)
        {
            return Err(BackupError::Format);
        }
        (actual_count, actual_bytes, actual_offset, header_offset)
    } else {
        if here != count || count == SENTINEL16 || bytes == SENTINEL32 || offset == SENTINEL32 {
            return Err(BackupError::Format);
        }
        (count, bytes, offset, end_at)
    };
    if count > MAX_FILES as u64 || bytes > METADATA_MAX || size > ZIP_MAX {
        return Err(BackupError::Limit);
    }
    if count < 4 || bytes < count * 46 || sum(offset, bytes)? != stop || offset == 0 {
        return Err(BackupError::Format);
    }
    Ok((count as usize, offset, stop))
}

/// Parses the exact recognized v1 names. This rejects device names, path
/// aliases, directory entries and both case- and normalization-based aliases.
fn role(path: &str) -> Result<(FileRole, Option<&str>, Option<&str>)> {
    if path.len() > 512 || !path.is_ascii() {
        return Err(BackupError::Format);
    }
    match path {
        "data/storage.json" => return Ok((FileRole::Storage, None, None)),
        "data/profiles.json" => return Ok((FileRole::Profiles, None, None)),
        "config/preferences.json" => return Ok((FileRole::Preferences, None, None)),
        _ => {}
    }
    let mut parts = path.split('/');
    let Some("data") = parts.next() else {
        return Err(BackupError::Format);
    };
    let collection = parts.next();
    let identity = parts.next().ok_or(BackupError::Format)?;
    if collection == Some("evidence") {
        let digest = identity
            .strip_suffix(".sqlite")
            .ok_or(BackupError::Format)?;
        if hash(digest) && parts.next().is_none() {
            return Ok((FileRole::EvidenceDatabase, None, None));
        }
    } else if collection.is_some_and(|s| matches!(s, "spaces" | "recovery")) && uuid(identity) {
        match parts.next() {
            Some("notes.sqlite") if parts.next().is_none() => {
                return Ok((FileRole::Database, Some(identity), None));
            }
            Some("attachments") => {
                let generation = parts
                    .next()
                    .and_then(|s| s.strip_prefix("blob-"))
                    .ok_or(BackupError::Format)?;
                if uuid(generation) && parts.next().is_none() {
                    return Ok((FileRole::Attachment, Some(identity), Some(generation)));
                }
            }
            _ => {}
        }
    }
    Err(BackupError::Format)
}

#[derive(Debug)]
struct Entry {
    name: String,
    crc: u32,
    size: u64,
    local_at: u64,
    flags: u16,
    wide: bool,
}

fn name_extra(zip: &mut impl Read, name_len: u16, extra_len: u16) -> Result<(String, Vec<u8>)> {
    if !(1..=512).contains(&name_len) || extra_len > 28 {
        return Err(BackupError::Format);
    }
    let mut name = vec![0; name_len as usize];
    let mut extra = vec![0; extra_len as usize];
    zip.read_exact(&mut name)
        .map_err(|_| BackupError::Corrupt)?;
    zip.read_exact(&mut extra)
        .map_err(|_| BackupError::Corrupt)?;
    let name = String::from_utf8(name).map_err(|_| BackupError::Format)?;
    Ok((name, extra))
}

fn resolve_extra(
    extra: &[u8],
    expanded: u64,
    stored: u64,
    offset: Option<u64>,
) -> Result<(u64, u64, Option<u64>)> {
    let mut remaining = extra;
    if !remaining.is_empty() {
        if remaining.len() < 12
            || u16_at(remaining, 0) != 1
            || u16_at(remaining, 2) as usize != remaining.len() - 4
        {
            return Err(BackupError::Format);
        }
        remaining = &remaining[4..];
    }
    let mut take = |v| {
        if v != SENTINEL32 {
            return Ok(v);
        }
        if remaining.len() < 8 {
            return Err(BackupError::Format);
        }
        let v = u64_at(remaining, 0);
        remaining = &remaining[8..];
        Ok(v)
    };
    let expanded = take(expanded)?;
    let stored = take(stored)?;
    let offset = offset.map(take).transpose()?;
    if !remaining.is_empty() || (expanded != stored) {
        return Err(BackupError::Format);
    }
    Ok((expanded, stored, offset))
}

fn central(zip: &mut (impl Read + Seek), stop: u64) -> Result<Entry> {
    let h = read::<46>(zip)?;
    if u32_at(&h, 0) != CENTRAL || u16_at(&h, 10) != 0 || u16_at(&h, 32) != 0 || u16_at(&h, 34) != 0
    {
        return Err(BackupError::Format);
    }
    let flags = u16_at(&h, 8);
    let external = u32_at(&h, 38);
    if flags & !(HAS_DESCRIPTOR | UTF8) != 0
        || external & 0x18 != 0
        || !matches!((external >> 16) & 0xf000, 0 | 0x8000)
        || (external >> 16) & 0o7111 != 0
    {
        return Err(BackupError::Format);
    }
    let name_len = u16_at(&h, 28);
    let extra_len = u16_at(&h, 30);
    if sum(zip.stream_position()?, name_len as u64 + extra_len as u64)? > stop {
        return Err(BackupError::Format);
    }
    let (name, extra) = name_extra(zip, name_len, extra_len)?;
    let expanded = u32_at(&h, 24) as u64;
    let stored = u32_at(&h, 20) as u64;
    let wide = expanded == SENTINEL32 || stored == SENTINEL32;
    let (size, _, offset) = resolve_extra(&extra, expanded, stored, Some(u32_at(&h, 42) as u64))?;
    let limit = if name == "manifest.json" {
        METADATA_MAX
    } else {
        role(&name)?.0.max()
    };
    if size > limit {
        return Err(BackupError::Limit);
    }
    Ok(Entry {
        name,
        crc: u32_at(&h, 16),
        size,
        local_at: offset.unwrap(),
        flags,
        wide,
    })
}

fn local(zip: &mut (impl Read + Seek), entry: &Entry, next_at: u64) -> Result<()> {
    zip.seek(SeekFrom::Start(entry.local_at))?;
    let h = read::<30>(zip)?;
    if u32_at(&h, 0) != LOCAL || u16_at(&h, 6) != entry.flags || u16_at(&h, 8) != 0 {
        return Err(BackupError::Format);
    }
    let (name, extra) = name_extra(zip, u16_at(&h, 26), u16_at(&h, 28))?;
    let expanded = u32_at(&h, 22) as u64;
    let stored = u32_at(&h, 18) as u64;
    let descriptor = entry.flags & HAS_DESCRIPTOR != 0;
    let wide = entry.wide || expanded == SENTINEL32 || stored == SENTINEL32;
    // A streamed ZIP64 writer can leave the local size fields zero and reserve
    // the two 64-bit size values in its ZIP64 extra, also zero until the descriptor.
    let size = if descriptor && wide && expanded == 0 && stored == 0 && !extra.is_empty() {
        resolve_extra(&extra, SENTINEL32, SENTINEL32, None)?.0
    } else {
        resolve_extra(&extra, expanded, stored, None)?.0
    };
    if name != entry.name {
        return Err(BackupError::Format);
    }
    let data_end = sum(zip.stream_position()?, entry.size)?;
    let local_crc = u32_at(&h, 14);
    if !descriptor {
        if size != entry.size || local_crc != entry.crc || data_end != next_at {
            return Err(BackupError::Format);
        }
        return Ok(());
    }
    if !matches!(size, 0) && size != entry.size || local_crc != 0 && local_crc != entry.crc {
        return Err(BackupError::Format);
    }
    let descending = next_at.checked_sub(data_end).ok_or(BackupError::Format)?;
    let plain_length = if wide { 20 } else { 12 };
    zip.seek(SeekFrom::Start(data_end))?;
    if descending == plain_length + 4 {
        if u32_at(&read::<4>(zip)?, 0) != DESCRIPTOR {
            return Err(BackupError::Format);
        }
    } else if descending != plain_length {
        return Err(BackupError::Format);
    }
    if u32_at(&read::<4>(zip)?, 0) != entry.crc {
        return Err(BackupError::Format);
    }
    let sizes = if wide {
        let b = read::<16>(zip)?;
        (u64_at(&b, 0), u64_at(&b, 8))
    } else {
        let b = read::<8>(zip)?;
        (u32_at(&b, 0) as u64, u32_at(&b, 4) as u64)
    };
    if sizes != (entry.size, entry.size) {
        return Err(BackupError::Format);
    }
    Ok(())
}

pub(super) struct Index {
    entries: Vec<Entry>,
    pub bytes: u64,
}

pub(super) fn preflight(zip: &mut File, size: u64, canceled: &AtomicBool) -> Result<Index> {
    let (count, start, stop) = directory(zip, size)?;
    let mut entries = Vec::with_capacity(count);
    let mut bytes = 0u64;
    zip.seek(SeekFrom::Start(start))?;
    for _ in 0..count {
        check_cancel(canceled)?;
        let entry = central(zip, stop)?;
        bytes = sum(bytes, entry.size)?;
        entries.push(entry);
    }
    if bytes > ZIP_MAX {
        return Err(BackupError::Limit);
    }
    if zip.stream_position()? != stop {
        return Err(BackupError::Format);
    }
    entries.sort_unstable_by_key(|entry| entry.local_at);
    if entries.first().is_none_or(|entry| entry.local_at != 0) {
        return Err(BackupError::Format);
    }
    for (i, entry) in entries.iter().enumerate() {
        check_cancel(canceled)?;
        let boundary = entries.get(i + 1).map_or(start, |entry| entry.local_at);
        if boundary <= entry.local_at || boundary > start {
            return Err(BackupError::Format);
        }
        local(zip, entry, boundary)?;
    }
    entries.sort_unstable_by(|l, r| l.name.cmp(&r.name));
    if entries.windows(2).any(|w| w[0].name == w[1].name) {
        return Err(BackupError::Format);
    }
    Ok(Index { entries, bytes })
}

fn validate_manifest(manifest: &BackupManifest, index: &Index) -> Result<()> {
    if manifest.format_version != 1
        || manifest.storage_format_version != 1
        || manifest.profiles_format_version != 1
    {
        return Err(BackupError::Version);
    }
    if manifest.document_type != "backup_manifest"
        || manifest.application_id != crate::APPLICATION_ID
        || !uuid(&manifest.backup_id)
        || !uuid(&manifest.dataset_id)
        || manifest.scope.kind != "dataset_all"
        || manifest.scope.dataset_id != manifest.dataset_id
        || manifest.source_version.len() > 64
        || !semver::Version::parse(&manifest.source_version).is_ok_and(|v| v.build.is_empty())
        || !manifest.created_at.ends_with('Z')
        || chrono::DateTime::parse_from_rfc3339(&manifest.created_at).is_err()
        || !(1..=128).contains(&manifest.schemas.len())
        || manifest.missing_attachments.len() > MAX_FILES
        || manifest.files.len() + 1 != index.entries.len()
        || (manifest.completeness == Completeness::Complete)
            != manifest.missing_attachments.is_empty()
    {
        return Err(BackupError::Format);
    }
    let mut profiles = BTreeSet::new();
    for schema in &manifest.schemas {
        if !uuid(&schema.profile_id)
            || !profiles.insert(&schema.profile_id)
            || schema.schema_version < 1
            || !hash(&schema.migrations_sha256)
        {
            return Err(BackupError::Format);
        }
    }
    let mut missing = BTreeSet::new();
    for entry in &manifest.missing_attachments {
        if !profiles.contains(&entry.profile_id)
            || !hash(&entry.digest)
            || entry.object_generation.as_deref().is_some_and(|s| !uuid(s))
            || !missing.insert((&entry.profile_id, &entry.digest))
        {
            return Err(BackupError::Format);
        }
    }
    let mut seen = BTreeSet::new();
    let mut storage = false;
    let mut registry = false;
    for file in &manifest.files {
        let (kind, profile, generation) = role(&file.path)?;
        let offset = index
            .entries
            .binary_search_by(|e| e.name.cmp(&file.path))
            .map_err(|_| BackupError::Format)?;
        if !seen.insert(&file.path)
            || file.role != kind
            || file.profile_id.as_deref() != profile
            || file.object_generation.as_deref() != generation
            || !hash(&file.sha256)
            || count(&file.size_bytes)? != index.entries[offset].size
        {
            return Err(BackupError::Format);
        }
        storage |= kind == FileRole::Storage;
        registry |= kind == FileRole::Profiles;
    }
    if !storage || !registry {
        return Err(BackupError::Format);
    }
    Ok(())
}

pub(super) struct Extracted {
    pub manifest: BackupManifest,
    pub manifest_sha256: String,
    pub bytes: u64,
}

pub(super) fn extract(
    zip: File,
    index: Index,
    payload: &Path,
    canceled: &AtomicBool,
) -> Result<Extracted> {
    // Keep the preflight metadata bound before asking the library for another
    // index and before allocating the deserialized manifest.
    let manifest_len = index
        .entries
        .iter()
        .find(|e| e.name == "manifest.json")
        .ok_or(BackupError::Format)?
        .size;
    let estimated_index_bytes = index
        .entries
        .iter()
        .try_fold(0u64, |n, e| sum(n, 640 + 4 * e.name.len() as u64))?;
    if sum(estimated_index_bytes, manifest_len * 2)? > 96 * MIB {
        return Err(BackupError::Limit);
    }
    let mut archive = ZipArchive::new(zip).map_err(|_| BackupError::Corrupt)?;
    if archive.len() != index.entries.len() {
        return Err(BackupError::Format);
    }
    let mut raw = Vec::with_capacity(manifest_len as usize);
    let (length, manifest_sha256) = stream(
        archive
            .by_name("manifest.json")
            .map_err(|_| BackupError::Corrupt)?,
        &mut raw,
        METADATA_MAX,
        canceled,
        |_| BackupError::Corrupt,
    )?;
    if length != manifest_len {
        return Err(BackupError::Corrupt);
    }
    let manifest: BackupManifest = serde_json::from_slice(&raw).map_err(|_| BackupError::Format)?;
    drop(raw);
    validate_manifest(&manifest, &index)?;
    for file in &manifest.files {
        let destination = payload.join(&file.path);
        fs::create_dir_all(destination.parent().ok_or(BackupError::Format)?)?;
        let mut output = BufWriter::with_capacity(BUFFER, File::create_new(destination)?);
        let (size, digest) = stream(
            archive
                .by_name(&file.path)
                .map_err(|_| BackupError::Corrupt)?,
            &mut output,
            count(&file.size_bytes)?,
            canceled,
            |_| BackupError::Corrupt,
        )?;
        output.flush()?;
        if digest != file.sha256 || size.to_string() != file.size_bytes {
            return Err(BackupError::Corrupt);
        }
    }
    Ok(Extracted {
        manifest,
        manifest_sha256,
        bytes: index.bytes - manifest_len,
    })
}

pub(super) fn manifest_bytes(manifest: &BackupManifest) -> Result<Vec<u8>> {
    struct Metadata(Vec<u8>);
    impl Write for Metadata {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            if self.0.len() as u64 + buffer.len() as u64 > METADATA_MAX {
                return Err(io::ErrorKind::FileTooLarge.into());
            }
            self.0.write(buffer)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let mut bytes = Metadata(Vec::new());
    serde_json::to_writer(&mut bytes, manifest).map_err(|error| {
        if error.io_error_kind() == Some(io::ErrorKind::FileTooLarge) {
            BackupError::Limit
        } else {
            BackupError::Format
        }
    })?;
    Ok(bytes.0)
}

pub(super) fn archive_zip(
    manifest: &BackupManifest,
    metadata: &[u8],
    root: &Path,
    mut file: &mut File,
    canceled: &AtomicBool,
) -> Result<()> {
    let mut archive = ZipWriter::new(&mut file);
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .unix_permissions(0o600);

    archive
        .start_file("manifest.json", options)
        .map_err(|_| BackupError::Target)?;
    for part in metadata.chunks(BUFFER) {
        check_cancel(canceled)?;
        archive.write_all(part)?;
    }
    for entry in &manifest.files {
        check_cancel(canceled)?;
        let size = count(&entry.size_bytes)?;
        archive
            .start_file(&entry.path, options.large_file(size >= SENTINEL32))
            .map_err(|_| BackupError::Target)?;
        let (copied, digest) = stream(
            File::open(root.join(&entry.path))?,
            &mut archive,
            size,
            canceled,
            BackupError::from,
        )?;
        if copied != size || digest != entry.sha256 {
            return Err(BackupError::Corrupt);
        }
    }
    archive.finish().map_err(|_| BackupError::Target)?;
    file.sync_all()?;
    if file.metadata()?.len() > ZIP_MAX {
        return Err(BackupError::Limit);
    }
    Ok(())
}
