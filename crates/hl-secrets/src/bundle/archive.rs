use std::fmt;

use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::error::{SecretsError, SecretsResult};

const MAGIC: &[u8; 8] = b"HLRECOV2";
const MAX_ENTRIES: usize = 4096;
const TAG_LEN: usize = 32;

type HmacSha256 = Hmac<Sha256>;

/// One relative file stored inside a recovery archive.
pub(crate) struct ArchiveEntry {
    pub(crate) path: String,
    pub(crate) contents: Vec<u8>,
}

impl fmt::Debug for ArchiveEntry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ArchiveEntry")
            .field("path", &self.path)
            .field("bytes", &self.contents.len())
            .finish()
    }
}

/// Deterministic binary container for recovery bundle files.
#[derive(Debug)]
pub(crate) struct Archive {
    pub(crate) entries: Vec<ArchiveEntry>,
}

impl Archive {
    pub(crate) fn new(entries: Vec<ArchiveEntry>) -> Self {
        Self { entries }
    }

    pub(crate) fn to_bytes(&self, key: &[u8]) -> SecretsResult<Vec<u8>> {
        if self.entries.len() > MAX_ENTRIES {
            return Err(SecretsError::InvalidBundle(
                "archive contains too many entries".to_owned(),
            ));
        }
        let count = u32::try_from(self.entries.len())
            .map_err(|_| SecretsError::InvalidBundle("too many archive entries".to_owned()))?;
        let mut body = Vec::new();
        body.extend_from_slice(MAGIC);
        body.extend_from_slice(&count.to_be_bytes());

        for entry in &self.entries {
            let path_len = u32::try_from(entry.path.len())
                .map_err(|_| SecretsError::InvalidBundle("archive path is too long".to_owned()))?;
            let content_len = u64::try_from(entry.contents.len()).map_err(|_| {
                SecretsError::InvalidBundle("archive entry is too large".to_owned())
            })?;
            body.extend_from_slice(&path_len.to_be_bytes());
            body.extend_from_slice(entry.path.as_bytes());
            body.extend_from_slice(&content_len.to_be_bytes());
            body.extend_from_slice(&entry.contents);
        }

        let mut mac = mac_for(key)?;
        mac.update(&body);
        body.extend_from_slice(&mac.finalize().into_bytes());
        Ok(body)
    }

    pub(crate) fn from_bytes(raw: &[u8], key: &[u8]) -> SecretsResult<Self> {
        if raw.len() < MAGIC.len() + 4 + TAG_LEN {
            return Err(SecretsError::InvalidBundle(
                "archive is truncated".to_owned(),
            ));
        }
        let (body, tag) = raw.split_at(raw.len() - TAG_LEN);
        let mut mac = mac_for(key)?;
        mac.update(body);
        mac.verify_slice(tag).map_err(|_| {
            SecretsError::InvalidBundle("archive authentication tag does not match".to_owned())
        })?;
        if body.get(..MAGIC.len()) != Some(MAGIC) {
            return Err(SecretsError::InvalidBundle(
                "archive magic header is invalid".to_owned(),
            ));
        }

        let mut cursor = Cursor {
            data: body,
            position: MAGIC.len(),
        };
        let count = cursor.read_u32()? as usize;
        if count > MAX_ENTRIES {
            return Err(SecretsError::InvalidBundle(
                "archive contains too many entries".to_owned(),
            ));
        }

        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            let path_len = cursor.read_u32()? as usize;
            let path_bytes = cursor.read_bytes(path_len)?;
            let path = std::str::from_utf8(path_bytes)
                .map_err(|_| SecretsError::InvalidBundle("archive path is not UTF-8".to_owned()))?;
            let content_len = cursor.read_u64()?;
            let content_len = usize::try_from(content_len).map_err(|_| {
                SecretsError::InvalidBundle("archive entry is too large".to_owned())
            })?;
            let contents = cursor.read_bytes(content_len)?.to_vec();
            entries.push(ArchiveEntry {
                path: path.to_owned(),
                contents,
            });
        }

        if cursor.position != body.len() {
            return Err(SecretsError::InvalidBundle(
                "archive has trailing data".to_owned(),
            ));
        }

        Ok(Self { entries })
    }
}

fn mac_for(key: &[u8]) -> SecretsResult<HmacSha256> {
    HmacSha256::new_from_slice(key)
        .map_err(|_| SecretsError::InvalidBundle("archive key is empty".to_owned()))
}

struct Cursor<'a> {
    data: &'a [u8],
    position: usize,
}

impl<'a> Cursor<'a> {
    fn read_bytes(&mut self, length: usize) -> SecretsResult<&'a [u8]> {
        let end = self
            .position
            .checked_add(length)
            .ok_or_else(|| SecretsError::InvalidBundle("archive offset overflow".to_owned()))?;
        let slice = self
            .data
            .get(self.position..end)
            .ok_or_else(|| SecretsError::InvalidBundle("archive is truncated".to_owned()))?;
        self.position = end;
        Ok(slice)
    }

    fn read_u32(&mut self) -> SecretsResult<u32> {
        let bytes = self.read_bytes(4)?;
        let array: [u8; 4] = bytes
            .try_into()
            .map_err(|_| SecretsError::InvalidBundle("archive integer is invalid".to_owned()))?;
        Ok(u32::from_be_bytes(array))
    }

    fn read_u64(&mut self) -> SecretsResult<u64> {
        let bytes = self.read_bytes(8)?;
        let array: [u8; 8] = bytes
            .try_into()
            .map_err(|_| SecretsError::InvalidBundle("archive integer is invalid".to_owned()))?;
        Ok(u64::from_be_bytes(array))
    }
}
