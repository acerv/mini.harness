// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Mounts of the sandbox: all read-only, but for what may change.

use std::ffi::CStr;
use std::fs::{self, File};
use std::io;
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::path::Path;

use rustix::fs::CWD;
use rustix::mount::{
    FsMountFlags, FsOpenFlags, MountAttrFlags, MountFlags, MountPropagationFlags, MoveMountFlags,
    OpenTreeFlags, fsconfig_create, fsconfig_set_string, fsmount, fsopen, mount, mount_bind,
    mount_change, move_mount, open_tree,
};

use crate::{Access, Context, Grants, check};

/// Terminals of the sandbox only: with those of the user, a program could
/// type commands in them.
pub const TERMINALS: &str = "/dev/pts";

/// Make everything read-only, then give each path of `grants` a mount with
/// its own access.
pub fn restrict(grants: &Grants) -> io::Result<()> {
    // Nothing mounted later outside comes in.
    let private = MountPropagationFlags::PRIVATE | MountPropagationFlags::REC;
    mount_change("/", private).context("private mounts")?;
    let read_only = libc::mount_attr {
        attr_set: libc::MOUNT_ATTR_RDONLY,
        ..NO_CHANGE
    };
    change_mount(CWD, c"/", libc::AT_RECURSIVE, &read_only).context("read-only mounts")?;

    // Take them all before the empty folders hide some.
    let mounts = grants
        .iter()
        .map(|(path, access)| Mount::new(path, *access).context(path.display()))
        .collect::<io::Result<Vec<_>>>()?;
    for mount in mounts {
        let path = mount.path;
        mount.attach().context(path.display())?;
    }

    let options = c"newinstance,ptmxmode=0666,mode=620";
    mount("devpts", TERMINALS, "devpts", MountFlags::NOSUID, options).context(TERMINALS)?;
    mount_bind("/dev/pts/ptmx", "/dev/ptmx").context("/dev/ptmx")
}

/// What to mount on a path.
struct Mount<'a> {
    path: &'a Path,
    is_dir: bool,
    tree: OwnedFd,
}

impl<'a> Mount<'a> {
    fn new(path: &'a Path, access: Access) -> io::Result<Self> {
        Ok(Self {
            path,
            is_dir: path.is_dir(),
            tree: match access {
                Access::Empty => empty_folder()?,
                Access::Read => copy(path)?,
                Access::Write => {
                    let tree = copy(path)?;
                    let writable = libc::mount_attr {
                        attr_clr: libc::MOUNT_ATTR_RDONLY,
                        ..NO_CHANGE
                    };
                    change_mount(&tree, c"", libc::AT_EMPTY_PATH, &writable)?;
                    tree
                }
            },
        })
    }

    fn attach(self) -> io::Result<()> {
        // Only what an empty folder now hides is missing.
        if !self.path.exists() {
            self.create()?;
        }
        let flags = MoveMountFlags::MOVE_MOUNT_F_EMPTY_PATH;
        Ok(move_mount(self.tree, "", CWD, self.path, flags)?)
    }

    /// Make an empty folder or file to mount on.
    fn create(&self) -> io::Result<()> {
        if self.is_dir {
            return fs::create_dir_all(self.path);
        }
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        File::create(self.path).map(drop)
    }
}

/// The mounts of `path` and below, all read-only by now.
fn copy(path: &Path) -> io::Result<OwnedFd> {
    let flags = OpenTreeFlags::OPEN_TREE_CLONE
        | OpenTreeFlags::OPEN_TREE_CLOEXEC
        | OpenTreeFlags::AT_RECURSIVE;
    Ok(open_tree(CWD, path, flags)?)
}

/// A new folder in memory.
fn empty_folder() -> io::Result<OwnedFd> {
    let tmpfs = fsopen("tmpfs", FsOpenFlags::FSOPEN_CLOEXEC)?;
    fsconfig_set_string(&tmpfs, "mode", "700")?;
    fsconfig_create(&tmpfs)?;
    let attributes = MountAttrFlags::MOUNT_ATTR_NOSUID;
    Ok(fsmount(&tmpfs, FsMountFlags::FSMOUNT_CLOEXEC, attributes)?)
}

const NO_CHANGE: libc::mount_attr = libc::mount_attr {
    attr_set: 0,
    attr_clr: 0,
    propagation: 0,
    userns_fd: 0,
};

/// Change the attributes of the mount at `path`, from `folder`.
fn change_mount(
    folder: impl AsFd,
    path: &CStr,
    flags: i32,
    change: &libc::mount_attr,
) -> io::Result<()> {
    // SAFETY: the path ends with a null byte, and the kernel only reads the
    // attributes, of the size given.
    check(unsafe {
        libc::syscall(
            libc::SYS_mount_setattr,
            folder.as_fd().as_raw_fd(),
            path.as_ptr(),
            flags,
            &raw const *change,
            size_of_val(change),
        )
    })
    .map(drop)
}
