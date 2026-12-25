// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The clipboard: copy through the terminal with OSC 52, paste images
//! with the Wayland or X11 helper.

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use mh_core::tools::{Image, MAX_IMAGE_BYTES};

/// Longest wait for a helper to hand over an image of the clipboard.
const PASTE_TIMEOUT: Duration = Duration::from_secs(2);
/// Most bytes read of the list of types of the clipboard.
const MAX_TYPES_BYTES: u64 = 64 * 1024;
/// The image types the providers take, preferred first.
const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];
const HELPER_POLL: Duration = Duration::from_millis(10);

/// Copy `text` to the clipboard of the terminal, with OSC 52.
pub fn copy(text: &str) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    write!(stdout, "\x1b]52;c;{}\x07", STANDARD.encode(text))?;
    stdout.flush()
}

/// The image in the clipboard, read with the Wayland or X11 helper.
pub fn paste_image() -> Result<Image, String> {
    let bytes = native_image().ok_or("no image in the clipboard")?;
    Image::from_bytes(&bytes)
}

fn native_image() -> Option<Vec<u8>> {
    // Up to one byte more than an image may hold, to tell it is too large.
    let max = MAX_IMAGE_BYTES + 1;
    if wayland_socket().is_some_and(|p| p.exists()) {
        let types = read_helper("wl-paste", &["--list-types"], MAX_TYPES_BYTES)?;
        let mime = image_type(&types)?;
        return read_helper("wl-paste", &["--no-newline", "--type", mime], max);
    }
    if x11_socket().is_some_and(|p| p.exists()) {
        let xclip =
            |mime, max| read_helper("xclip", &["-selection", "clipboard", "-o", "-t", mime], max);
        let types = xclip("TARGETS", MAX_TYPES_BYTES)?;
        return xclip(image_type(&types)?, max);
    }
    None
}

/// The image type the providers take among the `types` of the clipboard,
/// one per line.
fn image_type(types: &[u8]) -> Option<&'static str> {
    let types = String::from_utf8_lossy(types);
    IMAGE_TYPES
        .into_iter()
        .find(|mime| types.lines().any(|line| line.trim() == *mime))
}

fn wayland_socket() -> Option<PathBuf> {
    let display = std::env::var_os("WAYLAND_DISPLAY")?;
    if display.is_empty() {
        return None;
    }
    let path = PathBuf::from(&display);
    if path.is_absolute() {
        return Some(path);
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    Some(PathBuf::from(runtime).join(path))
}

fn x11_socket() -> Option<PathBuf> {
    let display = std::env::var("DISPLAY").ok()?;
    let rest = display
        .strip_prefix("unix:")
        .unwrap_or(&display)
        .strip_prefix(':')?;
    let num = rest.split('.').next()?;
    if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(PathBuf::from(format!("/tmp/.X11-unix/X{num}")))
}

/// Up to `max` bytes of what `program` writes, when it succeeds in time.
fn read_helper(program: &str, args: &[&str], max: u64) -> Option<Vec<u8>> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    // Read apart, for the wait to stop a helper that hangs. What comes
    // past `max` is read and dropped, for the helper to end.
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        (&mut stdout).take(max).read_to_end(&mut bytes)?;
        io::copy(&mut stdout, &mut io::sink())?;
        Ok::<_, io::Error>(bytes)
    });
    let ok = wait_helper(&mut child, PASTE_TIMEOUT);
    // The helper is gone, and the end of its output with it.
    let bytes = reader.join().ok()?.ok()?;
    ok.then_some(bytes)
}

/// Whether `child` succeeds within `timeout`; it is killed otherwise.
fn wait_helper(child: &mut Child, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => thread::sleep(HELPER_POLL),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}
