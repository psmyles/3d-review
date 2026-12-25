//! Loading a glTF file's buffers: the GLB binary chunk, a `data:` URI, or a
//! file beside the `.gltf`.
//!
//! The `gltf` crate does this only behind its `import` feature, which also
//! decodes every image with the `image` crate. Nothing here needs a decoded
//! image, so the three sources are resolved by hand.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use gltf::buffer::Source;
use serde_json::Value;

use crate::ImportError;

/// Every buffer's bytes, by index, or which one could not be read. `directory` is where a relative URI resolves; `None` (a file given as
/// bytes) leaves only the binary chunk and `data:` URIs readable.
pub(super) fn load(
    document: &gltf::Document,
    blob: Option<Vec<u8>>,
    directory: Option<&Path>,
) -> Result<Vec<Vec<u8>>, ImportError> {
    let mut blob = blob;
    let mut buffers = Vec::with_capacity(document.buffers().len());
    for buffer in document.buffers() {
        let mut bytes = match buffer.source() {
            Source::Bin => blob.take().ok_or_else(|| {
                ImportError::LoadFailed(format!(
                    "buffer {} names a binary chunk the file does not have",
                    buffer.index()
                ))
            })?,
            Source::Uri(uri) => match file_of(uri) {
                None => data_uri(uri).ok_or_else(|| {
                    ImportError::LoadFailed(format!(
                        "buffer {}'s data URI is not base64",
                        buffer.index()
                    ))
                })?,
                Some(file) => {
                    let unreadable = |reason: String| ImportError::GltfSeparateFile {
                        file: file.display().to_string(),
                        reason,
                    };
                    let directory = directory
                        .ok_or_else(|| unreadable("only the .gltf itself was given".to_owned()))?;
                    std::fs::read(directory.join(&file))
                        .map_err(|error| unreadable(error.to_string()))?
                }
            },
        };
        if bytes.len() < buffer.length() {
            return Err(ImportError::LoadFailed(format!(
                "buffer {} holds {} bytes of the {} it declares",
                buffer.index(),
                bytes.len(),
                buffer.length()
            )));
        }
        // The GLB chunk is padded to four bytes; the buffer is what it declares.
        bytes.truncate(buffer.length());
        buffers.push(bytes);
    }
    Ok(buffers)
}

/// The files the glTF at `path` keeps buffers in, as [`load`] would open them from
/// the folder it is in. None for a model that is one file, and for one that can't be
/// read, whose import says why.
pub fn separate_files(path: &Path) -> Vec<PathBuf> {
    let json = json_of(path).and_then(|json| serde_json::from_slice::<Value>(&json).ok());
    let buffers = json.as_ref().and_then(|json| json["buffers"].as_array());
    buffers
        .into_iter()
        .flatten()
        .filter_map(|buffer| file_of(buffer["uri"].as_str()?))
        .collect()
}

/// The JSON of the glTF at `path`: all of a `.gltf`, and of a `.glb` only its first
/// chunk, since the binary one after it can be large and names nothing.
fn json_of(path: &Path) -> Option<Vec<u8>> {
    // A container's header, then its first chunk's length and type.
    const HEAD: u64 = 20;
    let mut file = File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.by_ref().take(HEAD).read_to_end(&mut bytes).ok()?;
    if bytes.starts_with(b"glTF") {
        let length = u32::from_le_bytes(bytes.get(12..16)?.try_into().ok()?);
        bytes.clear();
        file.take(u64::from(length)).read_to_end(&mut bytes).ok()?;
    } else {
        file.read_to_end(&mut bytes).ok()?;
    }
    Some(bytes)
}

/// The file a buffer's `uri` names, from the folder of the glTF; `None` when it is
/// a `data:` URI, which holds the buffer itself.
fn file_of(uri: &str) -> Option<PathBuf> {
    (!uri.starts_with("data:")).then(|| percent_decoded(uri).into())
}

/// The bytes of a `data:[<type>];base64,<payload>` URI.
pub(super) fn data_uri(uri: &str) -> Option<Vec<u8>> {
    let (header, payload) = uri.strip_prefix("data:")?.split_once(',')?;
    if !header.ends_with(";base64") {
        return None;
    }
    base64(payload)
}

/// Standard base64 (RFC 4648), padding optional, whitespace not allowed.
fn base64(text: &str) -> Option<Vec<u8>> {
    fn value(byte: u8) -> Option<u32> {
        Some(match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    }
    let text = text.trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    for chunk in text.chunks(4) {
        if chunk.len() == 1 {
            return None;
        }
        let mut bits = 0u32;
        for (at, &byte) in chunk.iter().enumerate() {
            bits |= value(byte)? << (18 - 6 * at);
        }
        let bytes = bits.to_be_bytes();
        out.extend_from_slice(&bytes[1..chunk.len()]);
    }
    Some(out)
}

/// A URI path with its `%XX` escapes decoded. An escape that is not two hex
/// digits is kept as written.
fn percent_decoded(uri: &str) -> String {
    let bytes = uri.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%'
            && let Some(hex) = bytes.get(at + 1..at + 3)
            && let Ok(text) = std::str::from_utf8(hex)
            && let Ok(byte) = u8::from_str_radix(text, 16)
        {
            out.push(byte);
            at += 3;
            continue;
        }
        out.push(bytes[at]);
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_decodes_with_and_without_padding() {
        assert_eq!(base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64("aGVsbG8").unwrap(), b"hello");
        assert_eq!(base64("AAEC/w==").unwrap(), [0, 1, 2, 255]);
        assert_eq!(base64("").unwrap(), b"");
        assert!(base64("a").is_none());
        assert!(base64("a b=").is_none());
    }

    #[test]
    fn a_data_uri_must_say_base64() {
        assert_eq!(
            data_uri("data:application/octet-stream;base64,AAEC").unwrap(),
            [0, 1, 2]
        );
        assert!(data_uri("data:text/plain,hello").is_none());
    }

    /// The list a commit's check and a run's scheduling go by, which has to be what
    /// [`load`] opens: a `.gltf`'s, and a container's that keeps one outside itself.
    #[test]
    fn a_model_names_the_files_its_buffers_are_in() {
        let folder = std::env::temp_dir().join(format!("review-gltf-files-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let json = r#"{"asset":{"version":"2.0"},"buffers":[
            {"byteLength":3,"uri":"my%20part.bin"},
            {"byteLength":3,"uri":"data:application/octet-stream;base64,AAEC"},
            {"byteLength":3},
            {"byteLength":3,"uri":"../shared/rock.bin"}
        ]}"#;
        let mut container = b"glTF\x02\0\0\0".to_vec();
        container.extend((20 + json.len() as u32 + 8 + 4).to_le_bytes());
        container.extend((json.len() as u32).to_le_bytes());
        container.extend(b"JSON");
        container.extend(json.as_bytes());
        container.extend(b"\x04\0\0\0BIN\0\x01\x02\x03\0");

        for (name, bytes) in [("a.gltf", json.as_bytes()), ("a.glb", &container)] {
            let path = folder.join(name);
            std::fs::write(&path, bytes).unwrap();
            assert_eq!(
                separate_files(&path),
                [
                    PathBuf::from("my part.bin"),
                    PathBuf::from("../shared/rock.bin")
                ],
                "{name}"
            );
        }
        let broken = folder.join("broken.gltf");
        std::fs::write(&broken, b"{ not JSON").unwrap();
        assert!(separate_files(&broken).is_empty());
        assert!(separate_files(&folder.join("gone.gltf")).is_empty());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn escapes_decode_and_odd_ones_stay() {
        assert_eq!(percent_decoded("my%20part.bin"), "my part.bin");
        assert_eq!(percent_decoded("100%.bin"), "100%.bin");
        assert_eq!(percent_decoded("%zz.bin"), "%zz.bin");
    }
}
