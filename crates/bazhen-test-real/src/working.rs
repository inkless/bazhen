//! The working containers Podman's build engine leaves in its storage when a build dies before it
//! can remove them, mounted, each pinning the layer it was made from. Neither a run's labels nor
//! its names reach them, so each build is given one more build argument, [`RUN_ARG`], which the
//! engine records in every working container's `buildah.json` and the Dockerfile never declares:
//! a declared one would be part of the cache key of every `RUN` after it.

use std::path::{Path, PathBuf};

use crate::sweep::{Quiet, errors, gone, lines, owner_of};
use crate::{DockerResult, Host};

/// The build argument naming the host and run a build's working containers belong to.
pub const RUN_ARG: &str = "BZ_TEST_REAL_RUN";

/// What a tag names a host whose pid namespace can't be named with: no host's own name for it.
const UNNAMED_SPACE: &str = "-";

/// What a run names its host with, in its host label and its builds' tags: `<host id>/<pid
/// namespace>`. A host whose namespace can't be named still names itself, so a run finds what it
/// made, but with a namespace no sweep's own matches.
#[must_use]
pub fn host_name(host: &dyn Host) -> String {
    let space = host.pid_space().unwrap_or(UNNAMED_SPACE);
    format!("{}/{space}", host.id())
}

/// The value of [`RUN_ARG`] for the run `name` on `host`, `<host name>/<name>`.
#[must_use]
pub fn run_tag(host: &dyn Host, name: &str) -> String {
    format!("{}/{name}", host_name(host))
}

/// This host as its tags name it, `<host id>/<pid namespace>`, or why it can't be named. The
/// namespace is what makes a tag's owner pid one whose liveness this host can check: a run in
/// another namespace on a host of the same name, a devcontainer driving this host's Podman, has
/// pids that name other processes here, or none.
///
/// # Errors
///
/// When the host's pid namespace can't be named, with why.
pub fn tag_host(host: &dyn Host) -> Result<String, String> {
    let space = host.pid_space()?;
    Ok(format!("{}/{space}", host.id()))
}

/// The host, as [`tag_host`] names it, and the run's owner pid a tag names, when it names a run.
#[must_use]
pub fn tag_owner(tag: &str) -> Option<(&str, u32)> {
    let (id, name) = tag.rsplit_once('/')?;
    Some((id, owner_of(name)?))
}

/// What a working container's `buildah.json` says of the run that built it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tag {
    Run(String),
    /// Built by something else: a build without the argument, or `buildah from`.
    Untagged,
    /// Not a file this code knows how to read, and why.
    Unreadable(String),
}

/// Reads a `buildah.json`'s [`RUN_ARG`].
#[must_use]
pub fn tag_of(json: &[u8]) -> Tag {
    let parsed: serde_json::Value = match serde_json::from_slice(json) {
        Ok(parsed) => parsed,
        Err(error) => return Tag::Unreadable(error.to_string()),
    };
    if !parsed.is_object() {
        return Tag::Unreadable("not a JSON object".to_owned());
    }
    match parsed.get("Args").and_then(|args| args.get(RUN_ARG)) {
        Some(serde_json::Value::String(tag)) => Tag::Run(tag.clone()),
        _ => Tag::Untagged,
    }
}

/// The working containers docker lists, each with the tag that names its run, and why any of
/// them couldn't be read, which leaves the sweep blind to it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub tagged: Vec<(String, String)>,
    pub blind: Option<String>,
}

/// The state Podman gives a container its storage has and its own records don't: a working
/// container is one of them.
const IN_STORAGE: &str = "storage";

/// How Docker refuses `ps --external`: it has no build engine that leaves working containers.
const NO_EXTERNAL: &str = "unknown flag: --external";

/// Lists the working containers in storage with their tags, none under a Docker, which knows no
/// `--external`. A listing that fails otherwise blinds the sweep, as does a container whose file can't be
/// found or read, which is left out: the file's place is the storage's layout, which a new Podman
/// may move.
pub fn working_containers(host: &dyn Host, quiet: &mut Quiet<'_>) -> Listing {
    let args: Vec<String> = [
        "ps",
        "--all",
        "--external",
        "--no-trunc",
        "--format",
        "{{.ID}}\t{{.State}}",
    ]
    .map(str::to_owned)
    .into();
    let listed = quiet(&args);
    if listed.code != Some(0) && listed.err.contains(NO_EXTERNAL) {
        return Listing::default();
    }
    if listed.code != Some(0) {
        return Listing {
            tagged: vec![],
            blind: Some(format!(
                "docker couldn't list the containers in storage: {}",
                errors(&listed.err).join("; ")
            )),
        };
    }
    let ids: Vec<String> = listed
        .out
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .filter(|(_, state)| *state == IN_STORAGE)
        .map(|(id, _)| id.to_owned())
        .collect();
    let mut listing = Listing::default();
    if ids.is_empty() {
        return listing;
    }
    let Some(store) = store(quiet) else {
        listing.blind = Some(format!(
            "docker info names no container store, and {} containers are in storage",
            ids.len()
        ));
        return listing;
    };
    for id in ids {
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            listing
                .blind
                .get_or_insert(format!("docker listed {id:?} as a container id"));
            continue;
        }
        let file = store.join(&id).join("userdata").join("buildah.json");
        let tag = match host.read(&file) {
            Ok(json) => tag_of(&json),
            Err(error) => Tag::Unreadable(error.to_string()),
        };
        match tag {
            Tag::Run(tag) => listing.tagged.push((id, tag)),
            Tag::Untagged => {}
            Tag::Unreadable(why) => {
                listing
                    .blind
                    .get_or_insert(format!("{}: {why}", file.display()));
            }
        }
    }
    listing
}

/// Where the storage keeps its containers' files, `<graph root>/<driver>-containers`.
fn store(quiet: &mut Quiet<'_>) -> Option<PathBuf> {
    let found = lines(
        quiet,
        &[
            "info",
            "--format",
            "{{.Store.GraphRoot}}\t{{.Store.GraphDriverName}}",
        ],
    );
    let (root, driver) = found.first()?.split_once('\t')?;
    (Path::new(root).is_absolute() && !driver.is_empty() && !driver.contains('/'))
        .then(|| Path::new(root).join(format!("{driver}-containers")))
}

/// Force-removes the working containers `remove` picks by their tags, as a dead build leaves them
/// mounted: those docker couldn't remove, each with why.
pub fn remove(
    listing: &Listing,
    quiet: &mut Quiet<'_>,
    remove: impl Fn(&str) -> bool,
) -> Vec<(String, DockerResult)> {
    listing
        .tagged
        .iter()
        .filter(|(_, tag)| remove(tag))
        .filter_map(|(id, _)| {
            let removed = quiet(&["rm".to_owned(), "--force".to_owned(), id.clone()]);
            (!gone(&removed)).then(|| (id.clone(), removed))
        })
        .collect()
}

/// A working container's id as docker shortens it.
#[must_use]
pub fn short(id: &str) -> &str {
    id.get(..12).unwrap_or(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{
        Fake, HOST, SPACE, buildah_json, passing, result, with_args, with_storage, working_id,
    };

    fn listed(fake: &Fake) -> Listing {
        working_containers(fake, &mut |args| fake.quiet(args))
    }

    #[test]
    fn tags_a_run_with_its_hosts_pid_namespace_and_a_host_without_one_with_none_a_sweep_names() {
        let fake = Fake::new(passing);
        assert_eq!(
            run_tag(&fake, "bz-real-12-abc"),
            format!("{HOST}/{SPACE}/bz-real-12-abc")
        );
        assert_eq!(tag_host(&fake), Ok(format!("{HOST}/{SPACE}")));
        let unnamed = Fake::new(passing).unnamed_space("gone");
        assert_eq!(
            run_tag(&unnamed, "bz-real-12-abc"),
            format!("{HOST}/-/bz-real-12-abc")
        );
        assert_eq!(tag_host(&unnamed), Err("gone".to_owned()));
        let tag = run_tag(&fake, "bz-real-12-abc");
        assert_eq!(
            tag_owner(&tag),
            Some((format!("{HOST}/{SPACE}").as_str(), 12))
        );
    }

    #[test]
    fn reads_the_run_a_build_argument_names_and_nothing_from_a_file_without_it() {
        let tag = format!(r#"{{"{RUN_ARG}":"h/bz-real-12-abc","NODE_VERSION":"26"}}"#);
        assert_eq!(
            tag_of(&with_args(&tag)),
            Tag::Run("h/bz-real-12-abc".to_owned())
        );
        assert_eq!(tag_of(&with_args("{}")), Tag::Untagged);
        assert_eq!(tag_of(&with_args("null")), Tag::Untagged);
        assert_eq!(
            tag_of(&with_args(&format!(r#"{{"{RUN_ARG}":7}}"#))),
            Tag::Untagged
        );
        assert_eq!(tag_of(br#"{"type":"buildah 0.0.1"}"#), Tag::Untagged);
        assert!(matches!(tag_of(b"{\"Args\":"), Tag::Unreadable(_)));
        assert!(matches!(tag_of(b"[]"), Tag::Unreadable(_)));
    }

    #[test]
    fn reads_an_owner_only_from_a_tag_that_names_a_host_and_a_run() {
        assert_eq!(tag_owner("h/bz-real-12-abc"), Some(("h", 12)));
        assert_eq!(tag_owner("a/b/bz-real-12-abc"), Some(("a/b", 12)));
        for tag in [
            "bz-real-12-abc",
            "h/bz-real-1-abc",
            "h/bz-real-0-dry-run",
            "h/x",
            "",
        ] {
            assert_eq!(tag_owner(tag), None, "{tag}");
        }
    }

    #[test]
    fn lists_only_containers_in_storage_with_their_tags_and_leaves_out_the_untagged() {
        let (tagged, untagged, podmans) = (working_id('a'), working_id('b'), working_id('c'));
        let tag = format!("{HOST}/bz-real-12-abc");
        let listed_by_docker = vec![
            (tagged.clone(), "storage"),
            (untagged.clone(), "storage"),
            (podmans.clone(), "exited"),
        ];
        let fake = Fake::new(with_storage(listed_by_docker, passing))
            .working(&tagged, Some(&tag))
            .working(&untagged, None)
            .working(&podmans, Some(&tag));
        assert_eq!(
            listed(&fake),
            Listing {
                tagged: vec![(tagged, tag)],
                blind: None,
            }
        );
    }

    #[test]
    fn asks_nothing_more_of_a_docker_that_lists_nothing_in_storage() {
        for listed_by_docker in [vec![], vec![(working_id('c'), "exited")]] {
            let fake = Fake::new(with_storage(listed_by_docker, passing));
            assert_eq!(listed(&fake), Listing::default());
            assert_eq!(fake.calls().len(), 1);
        }
    }

    #[test]
    fn is_blind_when_podman_cant_list_the_containers_in_storage() {
        let refuses = |_: &[String]| result(125, "", "Error: database is locked");
        let fake = Fake::new(refuses);
        let listing = listed(&fake);
        assert_eq!(listing.tagged, vec![]);
        let blind = listing.blind;
        assert!(
            blind
                .as_deref()
                .is_some_and(|why| why.contains("database is locked")),
            "{blind:?}"
        );
        assert_eq!(fake.calls().len(), 1);
    }

    #[test]
    fn reads_dockers_refusal_of_external_as_nothing_in_storage() {
        // Docker has no build engine that leaves working containers, so there is nothing to
        // be blind to, and a warning on every run there would only teach people to skip it.
        let refuses =
            |_: &[String]| result(125, "", "unknown flag: --external\nSee 'docker ps --help'.");
        let fake = Fake::new(refuses);
        assert_eq!(listed(&fake), Listing::default());
        assert_eq!(fake.calls().len(), 1);
    }

    #[test]
    fn is_blind_to_a_container_in_storage_whose_file_is_missing_or_wont_parse() {
        let (first, second) = (working_id('a'), working_id('b'));
        let both = || vec![(first.clone(), "storage"), (second.clone(), "storage")];
        let missing = Fake::new(with_storage(both(), passing)).working(&second, None);
        let garbled = Fake::new(with_storage(both(), passing))
            .file(&buildah_json(&first), b"{")
            .file(&buildah_json(&second), b"{");
        for fake in [missing, garbled] {
            let listing = listed(&fake);
            assert_eq!(listing.tagged, [] as [(String, String); 0]);
            let blind = listing.blind.unwrap();
            assert!(blind.starts_with(&buildah_json(&first)), "{blind}");
        }
    }

    #[test]
    fn is_blind_when_docker_names_no_store_for_the_containers_in_storage() {
        let id = working_id('a');
        let listed_by_docker = format!("{id}\tstorage\n");
        let no_store = move |args: &[String]| {
            if args.iter().any(|arg| arg == "--external") {
                result(0, &listed_by_docker, "")
            } else {
                result(0, "<no value>\t<no value>\n", "")
            }
        };
        let fake = Fake::new(no_store).working(&id, None);
        let blind = listed(&fake).blind.unwrap();
        assert!(blind.contains("names no container store"), "{blind}");
    }

    #[test]
    fn is_blind_to_an_id_that_isnt_one_rather_than_reading_a_path_built_from_it() {
        let fake = Fake::new(with_storage(
            vec![("../../x".to_owned(), "storage")],
            passing,
        ));
        assert!(listed(&fake).blind.unwrap().contains("\"../../x\""));
    }
}
