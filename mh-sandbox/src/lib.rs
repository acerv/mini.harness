// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Confine the calling process, and all it starts, to a project folder:
//!
//! ```no_run
//! # fn main() -> std::io::Result<()> {
//! mh_sandbox::Sandbox::new(".")?.read("/opt/sdk").enter()?;
//! // From here on, only the project can change.
//! # Ok(())
//! # }
//! ```
//!
//! Two layers of the kernel do it, without privileges nor other programs:
//!
//! - Namespaces: every mount is read-only but the project, the home and the
//!   temporary folders start empty and are lost at the end, and the network
//!   is a loopback of its own.
//! - Landlock: what is not granted can not be read, nor can the processes
//!   out of the sandbox be sent signals.
//!
//! It needs Linux 6.12, and a system that lets users create namespaces.
//!
//! What stays possible: to see that a path exists, its size and dates; to
//! see the command lines of other processes; to use up memory and disk;
//! and to leave in the project, or in the parts of `.git` that commits
//! change, files that run commands once used out of the sandbox.

mod git;
mod landlock;
mod mounts;
mod namespaces;

use std::collections::BTreeMap;
use std::fmt::Display;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

/// What programs need of the system, where it exists: the certificates of
/// openSUSE and the DNS servers may be out of `/etc`.
const SYSTEM: &[&str] = &[
    "/usr",
    "/bin",
    "/sbin",
    "/lib",
    "/lib64",
    "/etc",
    "/etc/resolv.conf",
    "/proc",
    "/var/lib/ca-certificates",
];

/// Folders of temporary files, and of the sockets of services.
const TEMPORARY: &[&str] = &["/tmp", "/dev/shm", "/run"];

/// What the sandbox lets do with a path and all it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Access {
    /// Use an empty folder instead, lost with the sandbox.
    Empty,
    /// Read and run.
    Read,
    /// Change too.
    Write,
}

/// The paths a sandbox lets use, without symlinks. The order puts a folder
/// before what it holds, which can have another access.
type Grants = BTreeMap<PathBuf, Access>;

/// What a process keeps once it [enters](Sandbox::enter) the sandbox.
#[derive(Clone, Debug)]
pub struct Sandbox {
    project: PathBuf,
    read: Vec<PathBuf>,
    write: Vec<PathBuf>,
    network: bool,
}

impl Sandbox {
    /// A sandbox where the project of `folder` can change: the repository
    /// holding it, or `folder` when it is in none.
    pub fn new(folder: impl AsRef<Path>) -> io::Result<Self> {
        let folder = folder.as_ref();
        let folder = folder.canonicalize().context(folder.display())?;
        let project = folder
            .ancestors()
            .find(|dir| dir.join(".git").symlink_metadata().is_ok())
            .unwrap_or(&folder)
            .to_owned();
        Ok(Self {
            project,
            read: SYSTEM.iter().map(PathBuf::from).collect(),
            write: Vec::new(),
            network: false,
        })
    }

    /// The folder that can change.
    pub fn project(&self) -> &Path {
        &self.project
    }

    /// Let `path` be read and run too. It is skipped when it does not exist.
    ///
    /// Of the home, programs may want their settings, such as those of git,
    /// or the tools installed there.
    pub fn read(mut self, path: impl Into<PathBuf>) -> Self {
        self.read.push(path.into());
        self
    }

    /// Let `path` change too. It must exist.
    pub fn write(mut self, path: impl Into<PathBuf>) -> Self {
        self.write.push(path.into());
        self
    }

    /// Whether to keep the network, and so the services of this machine that
    /// listen on it. Off by default.
    pub fn network(mut self, network: bool) -> Self {
        self.network = network;
        self
    }

    /// Confine the calling process for good.
    ///
    /// Call it before starting threads or making the process non-dumpable: it
    /// fails otherwise. Files already open stay so, but not for the programs
    /// it starts. The working folder is kept when it is in the project, and
    /// becomes the project otherwise. After an error the process may be
    /// partly confined: it should exit.
    pub fn enter(&self) -> io::Result<()> {
        let rules = landlock::deny_all()?;
        let grants = self.grants()?;
        let cwd = std::env::current_dir().context("working folder")?;

        namespaces::enter(self.network)?;
        mounts::restrict(&grants)?;
        // Until then, the process is in the mounts the new ones cover.
        let cwd = Some(cwd.as_path()).filter(|cwd| cwd.starts_with(&self.project));
        std::env::set_current_dir(cwd.unwrap_or(&self.project)).context("working folder")?;
        landlock::restrict(rules, &grants)?;
        namespaces::drop_capabilities()?;
        close_on_exec()
    }

    fn grants(&self) -> io::Result<Grants> {
        let project = &self.project;
        let home = std::env::home_dir().and_then(|home| home.canonicalize().ok());
        if project.parent().is_none() || home.as_ref().is_some_and(|home| home.starts_with(project))
        {
            return Err(refused(project, "holds the home folder: not a project"));
        }

        // A service may have the root as its home.
        let home = home.filter(|home| home.parent().is_some());
        let empty = TEMPORARY.iter().map(PathBuf::from).chain(home);
        let read = self.read.iter().cloned();
        let optional = empty
            .map(|path| (path, Access::Empty))
            .chain(read.map(|path| (path, Access::Read)));

        // The last access given to a path wins.
        let mut grants = Grants::new();
        for (path, access) in optional {
            match path.canonicalize().context(path.display()) {
                Err(err) if err.kind() == ErrorKind::NotFound => {}
                found => {
                    grants.insert(found?, access);
                }
            }
        }
        for path in &self.write {
            grants.insert(path.canonicalize().context(path.display())?, Access::Write);
        }
        grants.insert(project.clone(), Access::Write);
        grants.extend(git::grants(project)?);
        Ok(grants)
    }
}

/// Tells what an error is about.
trait Context<T> {
    fn context(self, what: impl Display) -> io::Result<T>;
}

impl<T, E: Into<io::Error>> Context<T> for Result<T, E> {
    fn context(self, what: impl Display) -> io::Result<T> {
        self.map_err(|err| {
            let err = err.into();
            io::Error::new(err.kind(), format!("{what}: {err}"))
        })
    }
}

/// Keep the open files, standard ones aside, from the programs started from
/// now on: whoever started this process may have left some open.
fn close_on_exec() -> io::Result<()> {
    let (first, last, flags) = (3, libc::c_uint::MAX, libc::CLOSE_RANGE_CLOEXEC);
    // SAFETY: nothing is closed in this process.
    check(unsafe { libc::syscall(libc::SYS_close_range, first, last, flags) })
        .context("open files")
        .map(drop)
}

/// The result of a system call that has no wrapper.
fn check(result: libc::c_long) -> io::Result<libc::c_long> {
    match result {
        -1 => Err(io::Error::last_os_error()),
        value => Ok(value),
    }
}

/// The error of a `path` the sandbox does not work with.
fn refused(path: &Path, why: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, format!("{} {why}", path.display()))
}
