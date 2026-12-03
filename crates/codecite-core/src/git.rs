//! The one way codecite runs `git` against a checkout it reads.
//!
//! The index run walks a local checkout with it and a query checks that
//! checkout's freshness with it, so both share the same guard rails.

use std::path::Path;
use std::process::Command;

/// A `git -C <root>` command with codecite's safety settings; the caller
/// adds the subcommand and runs it.
///
/// The repository's config is not trusted: it can name programs for git to
/// run (`core.fsmonitor`, clean filters). Callers run only commands that
/// read the index, the object store and directory listings, never `status`
/// or `diff`, and the file-system monitor is off for each of them.
///
/// Nothing touches the network. A partial clone fetches missing objects
/// from its promisor remote on demand, and the remote's config can name the
/// command that serves them (`remote.<name>.uploadpack`, `core.sshCommand`,
/// an `ext::` URL). An empty `GIT_ALLOW_PROTOCOL` allows no transport at
/// all and overrides any `protocol.*.allow` in the config, so a missing
/// object fails the command instead. `GIT_NO_LAZY_FETCH` says the same
/// thing to git 2.44 and later.
#[must_use]
pub fn command(root: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(root)
        .args(["-c", "core.fsmonitor=false"])
        // Read-only: don't let a command refresh and rewrite the index.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_NO_LAZY_FETCH", "1")
        // Callers match git's English stderr ("not a git repository"), so
        // a localized git must not translate it.
        .env("LC_ALL", "C")
        // `-C` picks the repository; an inherited GIT_DIR would override it.
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    command
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::ffi::OsStr;

    use super::*;

    #[test]
    fn command_sets_every_guard() {
        let command = command(Path::new("/some/repo"));
        assert_eq!(command.get_program(), "git");
        let args: Vec<&OsStr> = command.get_args().collect();
        assert_eq!(args, ["-C", "/some/repo", "-c", "core.fsmonitor=false"]);
        let envs: HashMap<&OsStr, Option<&OsStr>> = command.get_envs().collect();
        let set = |key: &str| envs.get(OsStr::new(key)).copied();
        assert_eq!(set("GIT_OPTIONAL_LOCKS"), Some(Some(OsStr::new("0"))));
        assert_eq!(set("GIT_ALLOW_PROTOCOL"), Some(Some(OsStr::new(""))));
        assert_eq!(set("GIT_NO_LAZY_FETCH"), Some(Some(OsStr::new("1"))));
        assert_eq!(set("LC_ALL"), Some(Some(OsStr::new("C"))));
        // `None` is how `Command` records `env_remove`.
        assert_eq!(set("GIT_DIR"), Some(None));
        assert_eq!(set("GIT_WORK_TREE"), Some(None));
        assert_eq!(set("GIT_INDEX_FILE"), Some(None));
    }
}
