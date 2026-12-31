// SPDX-License-Identifier: Apache-2.0

//! Small things done to text.

pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or(path)
}
