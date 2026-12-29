//! The settings a repository has of its own, read from its files while no git runs in it.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::{ASK, Error, Git, failed};

/// The repository a worktree is of, as the worktree's own files say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    /// The folder all its worktrees share.
    pub shared: String,
    /// What it keeps for this worktree.
    own: PathBuf,
}

/// Its settings by the part before the first dot, with what is after the last.
const PLAIN: [(&str, &[&str]); 11] = [
    (
        "core",
        &[
            "abbrev",
            "autocrlf",
            "bare",
            "eol",
            "excludesfile",
            "filemode",
            // Both are set anew for each git run here.
            "fsmonitor",
            "hookspath",
            "ignorecase",
            "logallrefupdates",
            "longpaths",
            "precomposeunicode",
            "quotepath",
            "repositoryformatversion",
            "safecrlf",
            "sparsecheckout",
            "sparsecheckoutcone",
            "symlinks",
            "untrackedcache",
        ],
    ),
    (
        "extensions",
        &[
            "compatobjectformat",
            "objectformat",
            "partialclone",
            "refstorage",
            "worktreeconfig",
        ],
    ),
    ("user", &["email", "name", "signingkey"]),
    ("commit", &["gpgsign"]),
    ("tag", &["gpgsign"]),
    ("fetch", &["prune", "prunetags"]),
    ("pull", &["ff", "rebase"]),
    ("push", &["autosetupremote", "default", "followtags"]),
    ("init", &["defaultbranch"]),
    ("gc", &["auto"]),
    ("lfs", &["repositoryformatversion"]),
];

/// The same of those that name what they are for between the two.
const NAMED: [(&str, &[&str]); 2] = [
    (
        "remote",
        &[
            "fetch",
            "gh-resolved",
            "partialclonefilter",
            "promisor",
            "prune",
            "pushurl",
            "tagopt",
        ],
    ),
    ("submodule", &["active", "branch", "ignore", "path", "url"]),
];

/// The schemes of a URL that git asks over the network itself.
const SCHEMES: [&str; 4] = ["https", "http", "ssh", "git"];

impl Owner {
    /// The owner of the worktree at `checkout`.
    ///
    /// # Errors
    ///
    /// The system's, and one for a folder that is no worktree of another.
    pub fn of(checkout: &Path) -> std::io::Result<Self> {
        let not = || std::io::Error::other(format!("{} is no worktree", checkout.display()));
        let said = std::fs::read_to_string(checkout.join(".git"))?;
        let own = said.trim_end().strip_prefix("gitdir: ").ok_or_else(not)?;
        let own = std::fs::canonicalize(checkout.join(own))?;
        let shared = std::fs::read_to_string(own.join("commondir"))?;
        let shared = std::fs::canonicalize(own.join(shared.trim_end()))?;
        let shared = shared.to_str().ok_or_else(not)?.to_owned();
        Ok(Self { shared, own })
    }
}

impl Git {
    /// The [`Owner::shared`] of the repository `cwd` is in, or none for a folder in none.
    ///
    /// # Errors
    ///
    /// [`Error::Git`].
    pub async fn shared_by(&self, cwd: &str) -> Result<Option<String>, Error> {
        let args = ["rev-parse", "--git-common-dir"];
        let shared = match self.git(cwd, &args, ASK).await {
            Ok(shared) => shared,
            Err(Error::Git { why, .. }) if why.contains("not a git repository") => return Ok(None),
            Err(err) => return Err(err),
        };
        // Git may say it from `cwd`.
        let shared = std::fs::canonicalize(Path::new(cwd).join(shared));
        let shared = shared.map_err(|err| failed(&args, err.to_string()))?;
        match shared.into_os_string().into_string() {
            Ok(shared) => Ok(Some(shared)),
            Err(_) => Err(failed(&args, "its folder's name isn't UTF-8".to_owned())),
        }
    }

    /// The first setting `owner` has of its own that isn't known to be harmless, or none.
    ///
    /// # Errors
    ///
    /// [`Error::Git`] where git can't read them.
    pub async fn unknown_setting(&self, owner: &Owner) -> Result<Option<String>, Error> {
        let shared = Path::new(&owner.shared);
        let files = [
            shared.join("config"),
            shared.join("config.worktree"),
            owner.own.join("config.worktree"),
        ];
        for file in files {
            if let Err(err) = file.symlink_metadata()
                && err.kind() == ErrorKind::NotFound
            {
                continue;
            }
            let file = file.to_string_lossy();
            let args = [
                "config",
                "--file",
                &file,
                "--no-includes",
                "--null",
                "--list",
            ];
            // In the root folder, so git looks for no repository.
            let out = self.output("/", &args, "", ASK).await?;
            if out.code != Some(0) {
                return Err(failed(&args, out.stderr.trim_end().to_owned()));
            }
            let mut settings = out.stdout.split_terminator('\0');
            let unknown = settings.find_map(|setting| {
                let (key, value) = setting.split_once('\n').unwrap_or((setting, ""));
                (!harmless(key, value)).then(|| key.to_owned())
            });
            if unknown.is_some() {
                return Ok(unknown);
            }
        }
        Ok(None)
    }
}

/// Whether the setting `key`, as git lists it, is known to have git run no program and look at no
/// other repository.
fn harmless(key: &str, value: &str) -> bool {
    let Some((section, rest)) = key.split_once('.') else {
        return false;
    };
    let listed = |known: &[(&str, &[&str])], name: &str| {
        let mut known = known.iter();
        known.any(|(of, names)| *of == section && names.contains(&name))
    };
    match rest.rsplit_once('.') {
        None => listed(&PLAIN, rest),
        Some((_, "url")) if section == "remote" => far(value),
        Some(_) if section == "branch" => true,
        Some((_, name)) => listed(&NAMED, name),
    }
}

/// Whether `url` is asked over the network, not another folder of this machine, nor by a program
/// it names.
fn far(url: &str) -> bool {
    if let Some((scheme, _)) = url.split_once("://") {
        return SCHEMES.contains(&scheme);
    }
    // As `git@host:path`.
    url.split_once(':').is_some_and(|(host, path)| {
        !host.is_empty() && !host.contains('/') && !host.starts_with('-') && !path.starts_with(':')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_settings_a_clone_and_everyday_commands_leave() {
        let unknown: Vec<_> = [
            ("core.repositoryformatversion", "0"),
            ("core.bare", "false"),
            ("core.hookspath", ".husky/_"),
            ("remote.origin.url", "https://git.example.invalid/a/b.git"),
            ("remote.origin.url", "git@git.example.invalid:a/b.git"),
            ("remote.origin.url", "ssh://git@git.example.invalid:22/a"),
            ("remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*"),
            ("remote.origin.gh-resolved", "base"),
            ("branch.main.merge", "refs/heads/main"),
            ("branch.v1.2.remote", "origin"),
            ("extensions.worktreeconfig", "true"),
            ("user.email", "t@example.invalid"),
            ("submodule.lib/part.url", "https://git.example.invalid/c"),
        ]
        .into_iter()
        .filter(|(key, value)| !harmless(key, value))
        .collect();
        assert_eq!(unknown, []);
    }

    #[test]
    fn takes_every_other_setting_for_one_it_doesnt_know() {
        let known: Vec<_> = [
            ("core.sshcommand", "a"),
            ("core.askpass", "a"),
            ("core.pager", "a"),
            ("core.editor", "a"),
            ("core.gitproxy", "a"),
            ("core.alternaterefscommand", "a"),
            ("core.worktree", "/a"),
            ("core.attributesfile", "/a"),
            ("filter.a.clean", "a"),
            ("filter.a.smudge", "a"),
            ("filter.a.process", "a"),
            ("diff.external", "a"),
            ("diff.a.command", "a"),
            ("diff.a.textconv", "a"),
            ("merge.a.driver", "a"),
            ("credential.helper", "a"),
            ("credential.https://git.example.invalid.helper", "a"),
            ("remote.origin.uploadpack", "a"),
            ("remote.origin.receivepack", "a"),
            ("remote.origin.vcs", "a"),
            ("remote.origin.proxy", "a"),
            ("submodule.a.update", "a"),
            ("gpg.program", "a"),
            ("gpg.ssh.program", "a"),
            ("log.showsignature", "true"),
            ("alias.status", "a"),
            ("include.path", "/a"),
            ("includeif.gitdir:/a/.path", "/a"),
            ("url./a.insteadof", "https://git.example.invalid/"),
            ("protocol.ext.allow", "always"),
            ("http.proxy", "a"),
            ("uploadpack.packobjectshook", "a"),
            ("remote.a", ""),
            ("branch", ""),
            ("url", ""),
        ]
        .into_iter()
        .filter(|(key, value)| harmless(key, value))
        .collect();
        assert_eq!(known, []);
    }

    #[test]
    fn knows_an_origin_only_where_git_asks_it_over_the_network() {
        let far = [
            "/srv/app",
            "../app",
            "app",
            "file:///srv/app",
            "./a:b",
            "ext::a",
            "a::b",
            "a+b://git.example.invalid/a",
            "-a:b",
            ":a",
            "",
        ]
        .map(far);
        assert_eq!(far, [false; 11]);
    }
}
