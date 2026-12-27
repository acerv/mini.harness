// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Landlock rules of the sandbox: what they do not allow is denied.

use std::io::{self, ErrorKind};
use std::path::Path;

use landlock::{
    ABI, Access as _, AccessFs, BitFlags, CompatLevel, Compatible, PathBeneath, PathFd, Ruleset,
    RulesetAttr, RulesetCreated, RulesetCreatedAttr, RulesetError, Scope, make_bitflags,
};

use crate::mounts::TERMINALS;
use crate::{Access, Context, Grants};

/// What the sandbox can not do without: Linux 6.12, the first with scopes.
const REQUIRED: ABI = ABI::V6;

const DEVICE: BitFlags<AccessFs> = make_bitflags!(AccessFs::{ReadFile | WriteFile | Truncate});
const TERMINAL: BitFlags<AccessFs> =
    make_bitflags!(AccessFs::{ReadFile | WriteFile | Truncate | ReadDir | IoctlDev});

/// The devices programs expect. The terminal of the user is not there: a
/// program could type commands in it.
const DEVICES: &[(&str, BitFlags<AccessFs>)] = &[
    ("/dev/null", DEVICE),
    ("/dev/zero", DEVICE),
    ("/dev/full", DEVICE),
    ("/dev/random", DEVICE),
    ("/dev/urandom", DEVICE),
    ("/dev/ptmx", TERMINAL),
    (TERMINALS, TERMINAL),
];

/// Rules that deny everything until some paths are allowed. Fails when the
/// kernel can not enforce what the sandbox promises.
pub fn deny_all() -> io::Result<RulesetCreated> {
    handle_all()
        .map_err(|err| {
            let message = format!("Landlock of Linux 6.12 or later is needed: {err}");
            io::Error::new(ErrorKind::Unsupported, message)
        })?
        .create()
        .map_err(io::Error::other)
        .context("Landlock")
}

/// Handle all that is [`REQUIRED`], and connecting to the sockets of other
/// processes where the kernel can deny it.
fn handle_all() -> Result<Ruleset, RulesetError> {
    Ruleset::default()
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(AccessFs::from_all(REQUIRED))?
        .scope(Scope::from_all(REQUIRED))?
        // From here on, also for the rules: one that asks for what the kernel
        // does not know, or for the rights of a folder on a file, allows less.
        .set_compatibility(CompatLevel::BestEffort)
        .handle_access(AccessFs::ResolveUnix)
}

/// Confine the calling thread, and what it starts, to `grants` and what all
/// programs need. Setuid programs give no privileges any more.
pub fn restrict(mut rules: RulesetCreated, grants: &Grants) -> io::Result<()> {
    let read = AccessFs::from_read(REQUIRED);
    let write = (AccessFs::from_all(REQUIRED) | AccessFs::ResolveUnix)
        & !(AccessFs::MakeChar | AccessFs::MakeBlock | AccessFs::IoctlDev);
    for (path, access) in grants {
        let rights = match access {
            Access::Read => read,
            Access::Write | Access::Empty => write,
        };
        allow(&mut rules, path, rights)?;
    }
    for (path, rights) in DEVICES {
        allow(&mut rules, path.as_ref(), *rights)?;
    }
    rules
        .restrict_self()
        .map(drop)
        .map_err(io::Error::other)
        .context("Landlock")
}

/// Allow `rights` on `path` and all it holds.
fn allow(rules: &mut RulesetCreated, path: &Path, rights: BitFlags<AccessFs>) -> io::Result<()> {
    let file = PathFd::new(path).map_err(io::Error::other)?;
    rules
        .add_rule(PathBeneath::new(file, rights))
        .map(drop)
        .map_err(io::Error::other)
        .context(path.display())
}
