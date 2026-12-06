use std::collections::HashMap;
use std::io::{BufReader, Read, Seek};

use zip::ZipArchive;

/// Largest decompressed size accepted for a single entry.
const MAX_ENTRY_BYTES: u64 = 200 * 1024 * 1024;

/// Largest decompressed total accepted across every entry read from one archive.
///
/// A per-entry limit alone leaves a workbook of many small, highly compressed parts free to
/// expand into gigabytes; this bounds what one open can make the process hold.
const MAX_ARCHIVE_BYTES: u64 = 1024 * 1024 * 1024;

/// Upper bound on the buffer reserved up front for an entry.
///
/// The declared size comes from the archive itself, so reserving all of it would let a header
/// that lies about its size pin hundreds of megabytes per entry before a byte is read.
const MAX_INITIAL_RESERVE: u64 = 8 * 1024 * 1024;

/// Unused buffer capacity above which a read entry is shrunk to its length.
const SHRINK_SLACK: usize = 1024 * 1024;

/// Wraps a ZipArchive with a case-insensitive path cache for robust entry lookup.
pub struct ZipReader<R: Read + Seek> {
    pub archive: ZipArchive<R>,
    path_cache: HashMap<String, String>,
    /// Decompressed bytes this reader may still hand out.
    remaining_budget: u64,
}

impl<R: Read + Seek> ZipReader<R> {
    pub fn new(reader: R) -> crate::Result<Self> {
        let mut archive = ZipArchive::new(reader)?;
        let mut path_cache = HashMap::with_capacity(archive.len());
        for i in 0..archive.len() {
            // An entry that does not open, or whose name does not decode, stays out of the cache.
            if let Ok(entry) = archive.by_index_raw(i)
                && let Ok(name) = entry.name()
            {
                let name = name.into_owned();
                let key = name.replace('\\', "/").to_ascii_lowercase();
                path_cache.insert(key, name);
            }
        }
        Ok(Self {
            archive,
            path_cache,
            remaining_budget: MAX_ARCHIVE_BYTES,
        })
    }

    /// Resolve a path through the case-insensitive cache.
    pub fn resolve_path<'a>(&'a self, path: &'a str) -> &'a str {
        let key = path.to_ascii_lowercase();
        self.path_cache
            .get(&key)
            .map(|s| s.as_str())
            .unwrap_or(path)
    }

    /// Read an entry's full contents as bytes. Returns None if not found.
    ///
    /// Fails with [`crate::Error::InvalidData`] when the entry, or the running total for this
    /// archive, would exceed the decompression limits. The limits are enforced on the bytes
    /// actually produced, not on the sizes the archive declares.
    pub fn read_entry(&mut self, path: &str) -> Option<crate::Result<Vec<u8>>> {
        let resolved = self.resolve_path(path).to_string();
        let remaining_budget = self.remaining_budget;
        match self.archive.by_name(&resolved) {
            Ok(entry) => {
                let limit = MAX_ENTRY_BYTES.min(remaining_budget);
                if entry.size() > limit {
                    return Some(Err(Self::too_large(path, entry.size())));
                }
                let reserve = entry.size().min(MAX_INITIAL_RESERVE) as usize;
                let mut buf = Vec::with_capacity(reserve);
                // One byte past the limit, so an entry that decompresses beyond it is detected
                // rather than silently truncated.
                if let Err(e) = entry.take(limit + 1).read_to_end(&mut buf) {
                    return Some(Err(e.into()));
                }
                let read = buf.len() as u64;
                if read > limit {
                    return Some(Err(Self::too_large(path, read)));
                }
                self.remaining_budget -= read;
                // Parts carried through an edit are held until the next save, so a reservation
                // the entry did not use is handed back rather than kept for the workbook's life.
                if buf.capacity() - buf.len() > SHRINK_SLACK {
                    buf.shrink_to_fit();
                }
                Some(Ok(buf))
            }
            Err(zip::result::ZipError::FileNotFound) => None,
            Err(e) => Some(Err(e.into())),
        }
    }

    fn too_large(path: &str, size: u64) -> crate::Error {
        crate::Error::InvalidData(format!(
            "entry '{path}' decompresses to {size} bytes, past the limit of \
             {MAX_ENTRY_BYTES} bytes per entry and {MAX_ARCHIVE_BYTES} bytes per workbook; \
             the file is corrupt or a decompression bomb"
        ))
    }

    /// Check if an entry exists.
    #[allow(dead_code)]
    pub fn has_entry(&self, path: &str) -> bool {
        let key = path.to_ascii_lowercase();
        self.path_cache.contains_key(&key)
    }
}

impl ZipReader<BufReader<std::fs::File>> {
    pub fn open(path: &std::path::Path) -> crate::Result<Self> {
        // Check for OLE/CFB magic bytes (password-protected xlsx files are CFB containers)
        let mut file = std::fs::File::open(path)?;
        let mut magic = [0u8; 8];
        if std::io::Read::read(&mut file, &mut magic).is_ok()
            && magic == [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]
        {
            return Err(crate::Error::Password);
        }
        // Reset to beginning for zip reading
        std::io::Seek::seek(&mut file, std::io::SeekFrom::Start(0))?;
        Self::new(BufReader::new(file))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn zip_with(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            writer.start_file(*name, opts).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn total_decompressed_bytes_are_bounded_per_archive() {
        let mib = vec![0u8; 1024 * 1024];
        let bytes = zip_with(&[
            ("a.xml", mib.clone()),
            ("b.xml", mib.clone()),
            ("c.xml", mib),
        ]);
        let mut zip = ZipReader::new(Cursor::new(bytes)).unwrap();
        zip.remaining_budget = 2 * 1024 * 1024 + 512 * 1024;
        assert_eq!(zip.read_entry("a.xml").unwrap().unwrap().len(), 1024 * 1024);
        assert_eq!(zip.read_entry("b.xml").unwrap().unwrap().len(), 1024 * 1024);
        match zip.read_entry("c.xml") {
            Some(Err(crate::Error::InvalidData(message))) => {
                assert!(message.contains("c.xml"), "{message}");
            }
            other => panic!("expected the third entry to exceed the budget, got {other:?}"),
        }
    }

    #[test]
    fn a_large_declared_size_does_not_reserve_it_up_front() {
        // A stored entry whose header claims more bytes than it holds.
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.start_file("small.xml", opts).unwrap();
        writer.write_all(b"<x/>").unwrap();
        let mut bytes = writer.finish().unwrap().into_inner();
        let claimed: u32 = 150 * 1024 * 1024;
        // Local header: uncompressed size at offset 22. Central directory header: at 24.
        bytes[22..26].copy_from_slice(&claimed.to_le_bytes());
        let central = bytes
            .windows(4)
            .position(|w| w == [0x50, 0x4b, 0x01, 0x02])
            .unwrap();
        bytes[central + 24..central + 28].copy_from_slice(&claimed.to_le_bytes());

        let mut zip = ZipReader::new(Cursor::new(bytes)).unwrap();
        match zip.read_entry("small.xml") {
            Some(Ok(buf)) => {
                assert_eq!(buf, b"<x/>");
                assert!(
                    buf.capacity() <= SHRINK_SLACK,
                    "kept {} bytes",
                    buf.capacity()
                );
            }
            // zip may also refuse the short entry outright; either way nothing was reserved
            // for the claimed size.
            Some(Err(_)) => {}
            None => panic!("entry should be found"),
        }
    }
}
