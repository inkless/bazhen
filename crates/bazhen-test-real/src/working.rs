//! The working containers Podman's build engine leaves in its storage when a build dies before it
//! can remove them, mounted, each pinning the layer it was made from. Neither a run's labels nor
//! its names reach them, so each build is given one more build argument, [`RUN_ARG`], which the
//! engine records in every working container's `buildah.json` and the Dockerfile never declares:
//! a declared one would be part of the cache key of every `RUN` after it.

use std::path::{Path, PathBuf};

use crate::sweep::{Quiet, gone, lines, owner_of};
use crate::{DockerResult, Host};

/// The build argument naming the host and run a build's working containers belong to.
pub const RUN_ARG: &str = "BZ_TEST_REAL_RUN";

/// The value of [`RUN_ARG`] for the run `name` on the host `id`.
#[must_use]
pub fn run_tag(id: &str, name: &str) -> String {
    format!("{id}/{name}")
}

/// The host and run's owner pid a tag names, when it names a run.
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

/// Lists the working containers in storage with their tags. A docker that knows no `--external`
/// lists none. One whose file can't be found or read is left out, and named as what blinds the
/// sweep: the file's place is the storage's layout, which a new Podman may move.
pub fn working_containers(host: &dyn Host, quiet: &mut Quiet<'_>) -> Listing {
    let listed = lines(
        quiet,
        &[
            "ps",
            "--all",
            "--external",
            "--no-trunc",
            "--format",
            "{{.ID}}\t{{.State}}",
        ],
    );
    let ids: Vec<String> = listed
        .iter()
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
        Fake, HOST, buildah_json, passing, result, with_args, with_storage, working_id,
    };

    fn listed(fake: &Fake) -> Listing {
        working_containers(fake, &mut |args| fake.quiet(args))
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
        let refuses = |_: &[String]| result(125, "", "Error: unknown flag: --external");
        assert_eq!(listed(&Fake::new(refuses)), Listing::default());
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
