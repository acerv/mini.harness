// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Namespaces of the sandbox, and the capabilities they come with.

use std::fs;
use std::io;
use std::net::{Ipv4Addr, UdpSocket};
use std::os::fd::AsRawFd;

use rustix::process::{getgid, getuid};
use rustix::thread::{
    CapabilitySet, CapabilitySets, UnshareFlags, set_capabilities, unshare_unsafe,
};

use crate::{Context, check};

/// Give the process mounts of its own and, without `network`, a network
/// with nothing but a loopback. It stays the same user.
pub fn enter(network: bool) -> io::Result<()> {
    let (uid, gid) = (getuid(), getgid());
    let mut flags = UnshareFlags::NEWUSER | UnshareFlags::NEWNS;
    if !network {
        flags |= UnshareFlags::NEWNET;
    }
    // SAFETY: the table of file descriptors stays shared.
    unsafe { unshare_unsafe(flags) }.context("new namespaces")?;

    // The kernel wants setgroups denied before it lets map the group.
    for (file, map) in [
        ("setgroups", "deny".to_owned()),
        ("uid_map", format!("{uid} {uid} 1")),
        ("gid_map", format!("{gid} {gid} 1")),
    ] {
        fs::write(format!("/proc/self/{file}"), map).context(file)?;
    }
    if network { Ok(()) } else { raise_loopback() }
}

/// Bring up the loopback of a new network, for the tests that listen on it.
fn raise_loopback() -> io::Result<()> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).context("loopback")?;
    // SAFETY: zeros are a valid ifreq.
    let mut request: libc::ifreq = unsafe { std::mem::zeroed() };
    for (to, from) in request.ifr_name.iter_mut().zip(b"lo") {
        *to = *from as libc::c_char;
    }
    request.ifr_ifru.ifru_flags = libc::IFF_UP as libc::c_short;
    // SAFETY: the socket is open, and the kernel only reads the request.
    let result = unsafe { libc::ioctl(socket.as_raw_fd(), libc::SIOCSIFFLAGS as _, &request) };
    check(result.into()).context("loopback").map(drop)
}

/// Give up the capabilities over the new namespaces.
pub fn drop_capabilities() -> io::Result<()> {
    let none = CapabilitySet::empty();
    let sets = CapabilitySets {
        effective: none,
        permitted: none,
        inheritable: none,
    };
    set_capabilities(None, sets).context("capabilities")
}
