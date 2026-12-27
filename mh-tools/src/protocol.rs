// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The messages between `mh` and a worker running its tools: one JSON
//! value per line, of a limited size.

use std::io::{self, BufRead, Read};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt};

use crate::ToolDetails;

/// Largest message, with its newline: the image of a `read` call fits.
pub const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;

/// A line buffer that grew past this is given back, so that one large
/// message does not stay in memory.
const RETAINED_BUF_CAP: usize = 64 * 1024;

/// What `mh` asks the worker, on its standard input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// Run a tool; the `id` is not used again.
    Call { id: u64, name: String, args: Value },
    /// Stop the call, which then gets no result.
    Cancel { id: u64 },
}

/// What the worker answers, on its standard output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Response {
    /// Sent once, when the worker starts.
    Ready,
    /// Live output of a call. Some may be left out when it comes faster
    /// than it is read: the result has what the model needs.
    Output { id: u64, chunk: String },
    /// The last answer to a call.
    Result {
        id: u64,
        content: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        details: Option<ToolDetails>,
    },
}

/// `message` as a line, failing when it is larger than the other side
/// reads.
pub(crate) fn frame(message: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    check_len(line.len())?;
    Ok(line)
}

/// Read a line into `buf`, emptied first, failing when it is larger than
/// [`MAX_FRAME_BYTES`]. Returns its size, 0 at the end of the input.
pub(crate) fn read_line(reader: &mut impl BufRead, buf: &mut Vec<u8>) -> io::Result<usize> {
    reset(buf);
    let mut reader = reader.take(MAX_FRAME_BYTES as u64 + 1);
    check_len(reader.read_until(b'\n', buf)?)
}

/// Like [`read_line`], without blocking.
pub(crate) async fn read_line_async(
    reader: &mut (impl AsyncBufRead + Unpin),
    buf: &mut Vec<u8>,
) -> io::Result<usize> {
    reset(buf);
    let mut reader = reader.take(MAX_FRAME_BYTES as u64 + 1);
    check_len(reader.read_until(b'\n', buf).await?)
}

fn reset(buf: &mut Vec<u8>) {
    buf.clear();
    buf.shrink_to(RETAINED_BUF_CAP);
}

fn check_len(len: usize) -> io::Result<usize> {
    if len > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("message larger than {} MiB", MAX_FRAME_BYTES >> 20),
        ));
    }
    Ok(len)
}
