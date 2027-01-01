// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! Size limits both sides of a transfer agree on (#268): the server refuses
//! uploads over them and the client stops reading downloads over them.

use crate::chunking::MAX_CHUNK_BYTES;
use crate::pack::{MAX_PACK_BYTES, MAX_PACK_CHUNKS};

/// The largest pack entry, in bytes (#114): the 5-byte entry header, the
/// largest chunk the client ever makes (`MAX_CHUNK_BYTES`), and 64 KiB for
/// codec and encryption overhead. Also the largest single piece or piece
/// difference a server sends or accepts.
pub const MAX_PACK_ENTRY_BYTES: u64 = 5 + MAX_CHUNK_BYTES as u64 + 64 * 1024;

/// #184: a manifest lists a file's chunks (about 100 bytes each); 256 MiB
/// covers files of several terabytes.
pub const MAX_MANIFEST_BYTES: u64 = 256 * 1024 * 1024;

/// The largest pack a client can build: its writer seals a pack once the byte
/// cap is reached, so the entries are at most the highest cap
/// (`TAKEWHALE_PACK_BYTES`) plus one more entry, followed by 44 index bytes per
/// chunk and 57 bytes of header, count and trailer.
pub const LARGEST_PACK_BYTES: u64 =
    MAX_PACK_BYTES + MAX_PACK_ENTRY_BYTES + 44 * MAX_PACK_CHUNKS as u64 + 57;
