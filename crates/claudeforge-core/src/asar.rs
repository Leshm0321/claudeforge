use crate::error::{ForgeError, ForgeResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

const DEFAULT_BLOCK_SIZE: usize = 4 * 1024 * 1024; // 4 MiB

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AsarFileMeta {
    pub path: String,
    pub offset: u64,
    pub size: u64,
    pub hash: Option<String>,
    pub block_size: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AsarVerifyStats {
    pub total_entries: usize,
    pub verified_entries: usize,
    pub header_sha256: String,
}

#[derive(Debug, Clone)]
pub struct AsarRebuildOutput {
    pub bytes: Vec<u8>,
    pub old_header_sha256: String,
    pub new_header_sha256: String,
    pub delta: i64,
    pub verified_entries: usize,
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

fn read_u32_le(raw: &[u8], off: usize) -> ForgeResult<u32> {
    if raw.len() < off + 4 {
        return Err(ForgeError::InvalidAsar(format!(
            "archive truncated at offset {off} (len={})",
            raw.len()
        )));
    }
    Ok(u32::from_le_bytes([
        raw[off],
        raw[off + 1],
        raw[off + 2],
        raw[off + 3],
    ]))
}

pub struct AsarArchive<'a> {
    raw: &'a [u8],
    data_start: usize,
    header_json: Value,
    header_sha256: String,
}

impl<'a> AsarArchive<'a> {
    pub fn parse(raw: &'a [u8]) -> ForgeResult<Self> {
        if raw.len() < 16 {
            return Err(ForgeError::InvalidAsar("file smaller than 16-byte header".into()));
        }
        let header_buf_len = read_u32_le(raw, 4)? as usize;
        let json_len = read_u32_le(raw, 12)? as usize;
        let data_start = 8usize
            .checked_add(header_buf_len)
            .ok_or_else(|| ForgeError::InvalidAsar("header_buf_len overflow".into()))?;
        if 16 + json_len > raw.len() || data_start > raw.len() {
            return Err(ForgeError::InvalidAsar(format!(
                "invalid header bounds: json_len={json_len}, data_start={data_start}, raw_len={}",
                raw.len()
            )));
        }
        let json_bytes = &raw[16..16 + json_len];
        let header_sha256 = sha256_hex(json_bytes);
        let header_json: Value = serde_json::from_slice(json_bytes)?;
        Ok(Self {
            raw,
            data_start,
            header_json,
            header_sha256,
        })
    }

    pub fn header_sha256(&self) -> &str {
        &self.header_sha256
    }

    pub fn list_files(&self) -> Vec<AsarFileMeta> {
        let mut out = Vec::new();
        walk_files(&self.header_json, "", &mut out);
        out
    }

    pub fn read_entry_bytes(&self, meta: &AsarFileMeta) -> ForgeResult<&'a [u8]> {
        let start = self
            .data_start
            .checked_add(meta.offset as usize)
            .ok_or_else(|| ForgeError::InvalidAsar("offset overflow".into()))?;
        let end = start
            .checked_add(meta.size as usize)
            .ok_or_else(|| ForgeError::InvalidAsar("size overflow".into()))?;
        if end > self.raw.len() {
            return Err(ForgeError::InvalidAsar(format!(
                "entry {} out of bounds ({}..{} > {})",
                meta.path,
                start,
                end,
                self.raw.len()
            )));
        }
        Ok(&self.raw[start..end])
    }

    /// Locate the first file entry whose bytes contain all `markers`.
    pub fn find_entry_by_markers(&self, markers: &[String]) -> ForgeResult<(AsarFileMeta, Vec<u8>)> {
        if markers.is_empty() {
            return Err(ForgeError::TargetNotFound("no target markers configured".into()));
        }
        let first_marker = markers[0].as_bytes();
        let finder = memchr::memmem::Finder::new(first_marker);

        for entry in self.list_files() {
            let bytes = self.read_entry_bytes(&entry)?;
            if finder.find(bytes).is_some()
                && markers[1..]
                    .iter()
                    .all(|m| memchr::memmem::find(bytes, m.as_bytes()).is_some())
            {
                return Ok((entry, bytes.to_vec()));
            }
        }
        Err(ForgeError::TargetNotFound(format!(
            "no ASAR entry matched markers {:?}",
            markers
        )))
    }

    /// Rebuild the ASAR archive by byte-splicing `new_content` in place of `target_path`,
    /// recomputing integrity hashes and offsets, and running a full-file hash verification.
    pub fn rebuild_with_replaced_entry(
        &self,
        target_path: &str,
        new_content: &[u8],
    ) -> ForgeResult<AsarRebuildOutput> {
        let files = self.list_files();
        let target = files
            .iter()
            .find(|f| f.path == target_path)
            .ok_or_else(|| ForgeError::TargetNotFound(format!("entry {target_path} missing")))?;

        let off0 = target.offset;
        let size0 = target.size;
        let abs0 = self.data_start + off0 as usize;
        let delta = new_content.len() as i64 - size0 as i64;

        let mut new_hdr = self.header_json.clone();
        update_header_tree(&mut new_hdr, "", target_path, off0, delta, new_content)?;

        let new_json = serde_json::to_vec(&new_hdr)?;
        let new_header_sha256 = sha256_hex(&new_json);

        let pad = (4 - (new_json.len() % 4)) % 4;
        let payload_len = 4 + new_json.len() + pad;
        let mut header_buf = Vec::with_capacity(4 + payload_len);
        header_buf.extend_from_slice(&(payload_len as u32).to_le_bytes());
        header_buf.extend_from_slice(&(new_json.len() as u32).to_le_bytes());
        header_buf.extend_from_slice(&new_json);
        header_buf.resize(4 + payload_len, 0u8);

        let total_len = 8 + header_buf.len() + (self.raw.len() - self.data_start) - size0 as usize
            + new_content.len();
        let mut out = Vec::with_capacity(total_len);
        out.extend_from_slice(&4u32.to_le_bytes());
        out.extend_from_slice(&(header_buf.len() as u32).to_le_bytes());
        out.extend_from_slice(&header_buf);
        out.extend_from_slice(&self.raw[self.data_start..abs0]);
        out.extend_from_slice(new_content);
        out.extend_from_slice(&self.raw[abs0 + size0 as usize..]);

        // Full-file integrity verification before returning bytes.
        let verify = verify_asar_bytes(&out)?;
        Ok(AsarRebuildOutput {
            bytes: out,
            old_header_sha256: self.header_sha256.clone(),
            new_header_sha256,
            delta,
            verified_entries: verify.verified_entries,
        })
    }
}

pub fn verify_asar_bytes(raw: &[u8]) -> ForgeResult<AsarVerifyStats> {
    let archive = AsarArchive::parse(raw)?;
    let files = archive.list_files();
    let mut bad = 0usize;
    let mut verified = 0usize;

    for entry in &files {
        let bytes = match archive.read_entry_bytes(entry) {
            Ok(b) => b,
            Err(_) => {
                bad += 1;
                continue;
            }
        };
        if let Some(expected_hash) = &entry.hash {
            let actual = sha256_hex(bytes);
            if &actual != expected_hash {
                bad += 1;
                continue;
            }
            verified += 1;
        }
    }

    if bad > 0 {
        return Err(ForgeError::IntegrityFailed(format!(
            "{bad} of {} ASAR entries failed SHA-256 verification",
            files.len()
        )));
    }

    Ok(AsarVerifyStats {
        total_entries: files.len(),
        verified_entries: verified,
        header_sha256: archive.header_sha256().to_owned(),
    })
}

fn walk_files(node: &Value, path: &str, out: &mut Vec<AsarFileMeta>) {
    if let Some(files) = node.get("files").and_then(Value::as_object) {
        for (name, child) in files {
            let child_path = format!("{path}/{name}");
            walk_files(child, &child_path, out);
        }
    } else if let Some(offset_val) = node.get("offset") {
        let offset = offset_val
            .as_str()
            .and_then(|s| s.parse::<u64>().ok())
            .or_else(|| offset_val.as_u64());
        let size = node.get("size").and_then(Value::as_u64);
        if let (Some(offset), Some(size)) = (offset, size) {
            let integrity = node.get("integrity");
            let hash = integrity
                .and_then(|i| i.get("hash"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            let block_size = integrity
                .and_then(|i| i.get("blockSize"))
                .and_then(Value::as_u64)
                .map(|v| v as usize)
                .filter(|&v| v > 0)
                .unwrap_or(DEFAULT_BLOCK_SIZE);
            out.push(AsarFileMeta {
                path: path.to_owned(),
                offset,
                size,
                hash,
                block_size,
            });
        }
    }
}

fn update_header_tree(
    node: &mut Value,
    path: &str,
    target_path: &str,
    off0: u64,
    delta: i64,
    new_content: &[u8],
) -> ForgeResult<()> {
    if let Some(files) = node.get_mut("files").and_then(Value::as_object_mut) {
        for (name, child) in files.iter_mut() {
            let child_path = format!("{path}/{name}");
            update_header_tree(child, &child_path, target_path, off0, delta, new_content)?;
        }
        return Ok(());
    }

    if let Some(obj) = node.as_object_mut() {
        if path == target_path {
            obj.insert("size".into(), Value::from(new_content.len() as u64));
            let bs = obj
                .get("integrity")
                .and_then(|i| i.get("blockSize"))
                .and_then(Value::as_u64)
                .map(|v| v as usize)
                .filter(|&v| v > 0)
                .unwrap_or(DEFAULT_BLOCK_SIZE);

            let blocks: Vec<Value> = if new_content.is_empty() {
                vec![Value::String(sha256_hex(&[]))]
            } else {
                new_content
                    .chunks(bs)
                    .map(|chunk| Value::String(sha256_hex(chunk)))
                    .collect()
            };

            if let Some(integrity) = obj.get_mut("integrity").and_then(Value::as_object_mut) {
                integrity.insert("hash".into(), Value::String(sha256_hex(new_content)));
                integrity.insert("blocks".into(), Value::Array(blocks));
            }
        } else if let Some(offset_val) = obj.get("offset") {
            let old_off = offset_val
                .as_str()
                .and_then(|s| s.parse::<u64>().ok())
                .or_else(|| offset_val.as_u64());
            if let Some(o) = old_off
                && o >= off0
            {
                let shifted = (o as i64 + delta) as u64;
                obj.insert("offset".into(), Value::String(shifted.to_string()));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn build_synthetic_asar(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut map = serde_json::Map::new();
        let mut body = Vec::new();
        let mut offset = 0usize;

        for (name, data) in files {
            let hash = sha256_hex(data);
            map.insert(
                (*name).to_owned(),
                json!({
                    "size": data.len(),
                    "offset": offset.to_string(),
                    "integrity": {
                        "algorithm": "SHA256",
                        "hash": hash,
                        "blockSize": DEFAULT_BLOCK_SIZE,
                        "blocks": [hash]
                    }
                }),
            );
            body.extend_from_slice(data);
            offset += data.len();
        }

        let hdr = json!({ "files": map });
        let json_bytes = serde_json::to_vec(&hdr).unwrap();
        let pad = (4 - (json_bytes.len() % 4)) % 4;
        let payload_len = 4 + json_bytes.len() + pad;
        let mut header_buf = Vec::with_capacity(4 + payload_len);
        header_buf.extend_from_slice(&(payload_len as u32).to_le_bytes());
        header_buf.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        header_buf.extend_from_slice(&json_bytes);
        header_buf.resize(4 + payload_len, 0u8);

        let mut raw = Vec::new();
        raw.extend_from_slice(&4u32.to_le_bytes());
        raw.extend_from_slice(&(header_buf.len() as u32).to_le_bytes());
        raw.extend_from_slice(&header_buf);
        raw.extend_from_slice(&body);
        raw
    }

    #[test]
    fn roundtrip_rebuild_and_verify() {
        let raw = build_synthetic_asar(&[
            ("a.js", b"console.log('before');"),
            ("chunk.js", b"const x={17519066:g,3990395613:g};builtinBrowserEnabled"),
            ("z.js", b"console.log('after');"),
        ]);

        let archive = AsarArchive::parse(&raw).unwrap();
        let (target, content) = archive
            .find_entry_by_markers(&["17519066".into(), "builtinBrowserEnabled".into()])
            .unwrap();
        assert_eq!(target.path, "/chunk.js");
        assert!(String::from_utf8_lossy(&content).contains("17519066"));

        let new_chunk = b"const x={17519066:g,3990395613:g,4293378213:g};builtinBrowserEnabled";
        let rebuilt = archive
            .rebuild_with_replaced_entry(&target.path, new_chunk)
            .unwrap();
        assert_eq!(rebuilt.verified_entries, 3);
        assert_ne!(rebuilt.old_header_sha256, rebuilt.new_header_sha256);
        assert_eq!(rebuilt.delta, 13);

        // Ensure neighbor files survived intact
        let parsed2 = AsarArchive::parse(&rebuilt.bytes).unwrap();
        let files2 = parsed2.list_files();
        let z = files2.iter().find(|f| f.path == "/z.js").unwrap();
        assert_eq!(parsed2.read_entry_bytes(z).unwrap(), b"console.log('after');");
    }

    #[test]
    fn tamper_fails_verification() {
        let mut raw = build_synthetic_asar(&[("a.js", b"hello world")]);
        let last = raw.len() - 1;
        raw[last] ^= 0xFF;
        assert!(verify_asar_bytes(&raw).is_err());
    }
}
