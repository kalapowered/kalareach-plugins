// SPDX-License-Identifier: Apache-2.0

//! The files of a plugin, as they stand in the section `kalareach.files` of its module: for each of
//! them the length of its name (4 bytes, the lowest first), the name, the length of the file in the
//! same way, and the file. A plugin without files has no such section.

/// How long the section is.
pub const fn packed(files: &[(&str, &str)]) -> usize {
    let (mut length, mut at) = (0, 0);
    while at < files.len() {
        length += 8 + files[at].0.len() + files[at].1.len();
        at += 1;
    }
    length
}

pub const fn pack<const LENGTH: usize>(files: &[(&str, &str)]) -> [u8; LENGTH] {
    let mut out = [0; LENGTH];
    let (mut end, mut at) = (0, 0);
    while at < files.len() {
        end = put(&mut out, end, files[at].0.as_bytes());
        end = put(&mut out, end, files[at].1.as_bytes());
        at += 1;
    }
    out
}

/// Gives where the next one begins.
const fn put(out: &mut [u8], start: usize, bytes: &[u8]) -> usize {
    let (_, rest) = out.split_at_mut(start);
    let (length, rest) = rest.split_at_mut(4);
    length.copy_from_slice(&(bytes.len() as u32).to_le_bytes());
    rest.split_at_mut(bytes.len()).0.copy_from_slice(bytes);
    start + 4 + bytes.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_file_follows_its_name() {
        const FILES: &[(&str, &str)] = &[("a.sh", "one\n"), ("b", "")];
        const PACKED: [u8; packed(FILES)] = pack(FILES);
        assert_eq!(PACKED, *b"\x04\0\0\0a.sh\x04\0\0\0one\n\x01\0\0\0b\0\0\0\0");
    }
}
