//! What runs on this host that died without cleaning up left behind, and its removal. Every
//! container, image and context dir a run makes is named `bz-real-<owner pid>-<random>`, and its
//! containers and image are labelled with the owner pid and this host.

use crate::working::{remove, tag_host, tag_owner, working_containers};
use crate::{DockerResult, Host};

/// The repository every run's image is tagged in.
pub const REPOSITORY: &str = "bazhen-test-real";
/// The label on everything a run makes.
pub const LABEL: &str = "org.bazhen.test-real";
/// The label naming the pid of the run that made it.
pub const OWNER_LABEL: &str = "org.bazhen.test-real.owner-pid";
/// Which machine's pids the owner label counts in: a pid means nothing on another host.
pub const HOST_LABEL: &str = "org.bazhen.test-real.host";

/// Runs one quiet docker command to its end, or its timeout.
pub type Quiet<'a> = dyn FnMut(&[String]) -> DockerResult + 'a;

/// A run's name, `bz-real-<owner pid>-`, which its random part follows.
#[must_use]
pub fn run_prefix(pid: u32) -> String {
    format!("bz-real-{pid}-")
}

/// The pid of the run a context dir, image tag or container is named for.
#[must_use]
pub fn owner_of(name: &str) -> Option<u32> {
    let (pid, rest) = name.strip_prefix("bz-real-")?.split_once('-')?;
    let named = !pid.is_empty()
        && pid.bytes().all(|b| b.is_ascii_digit())
        && !rest.is_empty()
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b));
    let pid: u32 = pid.parse().ok().filter(|_| named)?;
    (pid > 1).then_some(pid)
}

/// The lines a quiet docker command printed, or none when it failed.
pub(crate) fn lines(quiet: &mut Quiet<'_>, args: &[&str]) -> Vec<String> {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let result = quiet(&args);
    if result.code != Some(0) {
        return vec![];
    }
    result
        .out
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// What podman-docker's `docker` prints on every call, unless the host opted out.
const SHIM_NOTICE: &str = "Emulate Docker CLI using podman.";

/// What a command said went wrong.
#[must_use]
pub fn errors(err: &str) -> Vec<&str> {
    err.lines()
        .filter(|line| !line.is_empty() && !line.starts_with(SHIM_NOTICE))
        .collect()
}

/// Whether a removal failed only because there was nothing left to remove.
#[must_use]
pub fn gone(result: &DockerResult) -> bool {
    match result.code {
        Some(0) => true,
        // Docker says "No such image"; Podman, "image not known".
        Some(_) => errors(&result.err).iter().all(|line| {
            let line = line.to_lowercase();
            line.contains("no such") || line.contains("not known")
        }),
        None => false,
    }
}

/// Whether `reference` is an image of this repository, as Docker lists it or as Podman does,
/// under `localhost/`.
fn is_ours(reference: &str) -> bool {
    let bare = reference.strip_prefix("localhost/").unwrap_or(reference);
    bare.strip_prefix(REPOSITORY)
        .is_some_and(|tag| tag.starts_with(':'))
}

/// Container states in which a container has stopped, in Docker's words and in Podman's. A
/// container left "removing" by a removal that was killed partway has stopped too.
const STOPPED: [&str; 6] = [
    "created",
    "configured",
    "exited",
    "stopped",
    "dead",
    "removing",
];

/// The names of the containers labelled as made by the run `pid` on the host `id`, or nothing
/// when docker couldn't list them. They are read from docker's list, not from each container's
/// storage, which `inspect` needs and a half-done removal may already have taken.
pub(crate) fn labelled_as(quiet: &mut Quiet<'_>, pid: u32, id: &str) -> Option<Vec<String>> {
    let owner = format!("label={OWNER_LABEL}={pid}");
    let host = format!("label={HOST_LABEL}={id}");
    let result = quiet(
        &[
            "ps",
            "--all",
            "--filter",
            &owner,
            "--filter",
            &host,
            "--format",
            "{{.Names}}",
        ]
        .map(str::to_owned),
    );
    (result.code == Some(0)).then(|| {
        result
            .out
            .lines()
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect()
    })
}

/// The owner pid and host an image is labelled with, as the labels read.
fn image_owner(quiet: &mut Quiet<'_>, reference: &str) -> (Option<u32>, String) {
    let format = format!(
        "{{{{index .Config.Labels \"{OWNER_LABEL}\"}}}}\t{{{{index .Config.Labels \"{HOST_LABEL}\"}}}}"
    );
    let found = lines(quiet, &["image", "inspect", "--format", &format, reference]);
    let first = found.first().map_or("", String::as_str);
    let (owner, id) = first.split_once('\t').unwrap_or((first, ""));
    (owner.trim().parse().ok(), id.to_owned())
}

/// Removes what runs on this host that died without cleaning up left behind: their stopped
/// containers, a container counting as a run's only when its name and its labels both name the
/// run's pid and its labels this host, then the working containers their builds left, by the tag
/// each build gave them, then each image of this repository labelled by a run whose owner is gone
/// and which no container uses, then their context dirs. A pid that was reused reads as alive, so
/// the sweep can only keep a dead run's leftovers longer, never take a live run's. Only the working
/// containers are forced, as a dead build leaves them mounted. What made it blind to the working
/// containers, if anything did.
pub fn remove_leftovers(host: &dyn Host, quiet: &mut Quiet<'_>) -> Option<String> {
    let dead = |pid: Option<u32>| {
        pid.is_some_and(|pid| pid > 1 && pid != host.pid() && !host.is_alive(pid))
    };
    // An owner pid is this namespace's only where the host name, namespace and all, is its own:
    // where it can't be named, nothing is judged.
    let here = match tag_host(host) {
        Ok(here) => here,
        Err(why) => {
            return Some(format!(
                "this host's pid namespace can't be named, so no run's owner can be checked: {why}"
            ));
        }
    };
    let owner_filter = format!("label={OWNER_LABEL}");
    let host_filter = format!("label={HOST_LABEL}={here}");
    let ours = ["--filter", &owner_filter, "--filter", &host_filter];
    // Labels and states are read with templates and filters both Docker and Podman know: Podman
    // refuses `status=dead` and the `.Label` function, and an error here would read as no output.
    let mut list = vec!["ps", "--all"];
    list.extend(ours);
    list.extend(["--format", "{{.Names}}\t{{.State}}"]);
    for line in lines(quiet, &list) {
        let (name, state) = line.split_once('\t').unwrap_or((&line, ""));
        let owner = owner_of(name);
        if !STOPPED.contains(&state) || !dead(owner) {
            continue;
        }
        let labelled = owner.and_then(|pid| labelled_as(quiet, pid, &here));
        if labelled.is_some_and(|names| names.iter().any(|listed| listed == name)) {
            lines(quiet, &["rm", name]);
        }
    }
    let working = working_containers(host, quiet);
    remove(&working, quiet, |tag| {
        tag_owner(tag).is_some_and(|(at, pid)| at == here && dead(Some(pid)))
    });
    let reference = format!("reference={REPOSITORY}");
    let mut list = vec!["image", "ls", "--filter", &reference];
    list.extend(ours);
    list.extend(["--format", "{{.Repository}}:{{.Tag}}"]);
    for image in lines(quiet, &list).into_iter().filter(|r| is_ours(r)) {
        let (owner, id) = image_owner(quiet, &image);
        if id != here || !dead(owner) {
            continue;
        }
        let ancestor = format!("ancestor={image}");
        let users = lines(quiet, &["ps", "--all", "--quiet", "--filter", &ancestor]);
        if !users.is_empty() {
            continue;
        }
        let removed = quiet(&["image".to_owned(), "rm".to_owned(), image.clone()]);
        host.say(&if removed.code == Some(0) {
            format!("test-real: removed {image}, left by a run that is gone")
        } else {
            format!(
                "test-real: kept {image}: {}",
                errors(&removed.err).join("; ")
            )
        });
    }
    for dir in host.run_dirs() {
        let name = dir
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        if dead(name.as_deref().and_then(owner_of)) {
            host.remove_dir(&dir);
        }
    }
    working.blind
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::fake::{Answer, Fake, HOST, OWN_PID, SPACE, result, with_storage, working_id};

    const DEAD: &str = "bazhen-test-real:bz-real-111-aaaaaa";
    const LIVE: &str = "bazhen-test-real:bz-real-222-bbbbbb";
    const IN_USE: &str = "bazhen-test-real:bz-real-333-cccccc";
    const UNLABELLED: &str = "bazhen-test-real:bz-real-444-dddddd";
    const FOREIGN: &str = "postgres:bz-real-555-eeeeee";
    const ELSEWHERE: &str = "bazhen-test-real:bz-real-666-ffffff";
    /// Labelled as init's: no run's owner, though no process 1 a test can see is alive.
    const INITS: &str = "bazhen-test-real:bz-real-1-hhhhhh";
    /// Another repository's, whose name only begins with this one's.
    const LOOKALIKE: &str = "bazhen-test-realm:bz-real-111-iiiiii";
    /// A run's under this host's name in another pid namespace, whose owner is no process here.
    const OTHER_SPACE: &str = "bazhen-test-real:bz-real-888-jjjjjj";
    /// Another pid namespace of this machine.
    const OTHER: &str = "0123abcd:4026532999";

    fn labels(reference: &str) -> String {
        match reference {
            DEAD
            | LOOKALIKE
            | "bz-real-111-aaaaaa-api"
            | "bz-real-111-aaaaaa-e2e"
            | "postgres-db" => {
                format!("111\t{HOST}/{SPACE}")
            }
            LIVE | "bz-real-222-bbbbbb-api" | "bz-real-222-bbbbbb-rust" => {
                format!("222\t{HOST}/{SPACE}")
            }
            STRANDED_REMOVING | UNREADABLE | "bz-real-555-hhhhhh-rust" => {
                format!("111\t{HOST}/{SPACE}")
            }
            IN_USE => format!("333\t{HOST}/{SPACE}"),
            UNLABELLED => "\t".to_owned(),
            INITS => format!("1\t{HOST}/{SPACE}"),
            FOREIGN => format!("555\t{HOST}/{SPACE}"),
            ELSEWHERE => "666\tdevcontainer".to_owned(),
            "bz-real-777-gggggg-e2e" => "777\tdevcontainer".to_owned(),
            OTHER_SPACE | "bz-real-888-jjjjjj-api" => format!("888\t{HOST}/{OTHER}"),
            _ => String::new(),
        }
    }

    /// Every container the labels match, and its state.
    const CONTAINERS: [&str; 6] = [
        "bz-real-111-aaaaaa-api\texited",
        "bz-real-111-aaaaaa-e2e\trunning",
        "bz-real-222-bbbbbb-api\texited",
        "bz-real-777-gggggg-e2e\texited",
        "bz-real-888-jjjjjj-api\texited",
        "postgres-db\texited",
    ];

    /// A dead run's container a killed removal left "removing", its storage gone.
    const STRANDED_REMOVING: &str = "bz-real-111-aaaaaa-rust";
    /// A dead run's container whose layer is gone, so `inspect` can't read it.
    const UNREADABLE: &str = "bz-real-111-aaaaaa-falsify";

    /// Containers no `inspect` can read, as Podman leaves them, though its list still has them.
    fn unreadable(name: &str) -> bool {
        [STRANDED_REMOVING, UNREADABLE].contains(&name)
    }

    /// The containers a removal or a build left stranded, beside some the sweep must keep: one
    /// of a live run, one with no labels, one labelled as another run's than its name says.
    const STRANDED: [&str; 5] = [
        "bz-real-111-aaaaaa-rust\tremoving",
        "bz-real-111-aaaaaa-falsify\tcreated",
        "bz-real-222-bbbbbb-rust\tremoving",
        "bz-real-333-cccccc-rust\tremoving",
        "bz-real-555-hhhhhh-rust\tremoving",
    ];

    /// A container CLI as Docker or Podman answers the sweep. Podman refuses `status=dead` and
    /// the `.Label` template function, lists an image under `localhost/`, and calls a missing
    /// image "not known"; it answers a ref with or without that prefix.
    fn cli(podman: bool) -> impl Fn(&[String]) -> Answer {
        listing(podman, &CONTAINERS)
    }

    /// [`cli`], listing `containers` and answering a query by owner and host from their labels.
    fn listing(podman: bool, containers: &'static [&'static str]) -> impl Fn(&[String]) -> Answer {
        move |args: &[String]| {
            let has = |word: &str| args.iter().any(|arg| arg == word);
            let last = args
                .last()
                .map_or("", String::as_str)
                .replace("localhost/", "");
            if podman && has("status=dead") {
                return result(125, "", "Error: unknown container state: dead");
            }
            if podman && args.iter().any(|arg| arg.contains(".Label ")) {
                return result(125, "", "Error: template: can't evaluate field Label");
            }
            let verb: Vec<&str> = args.iter().take(2).map(String::as_str).collect();
            if verb == ["image", "ls"] {
                let listed = [
                    DEAD,
                    LIVE,
                    IN_USE,
                    UNLABELLED,
                    FOREIGN,
                    ELSEWHERE,
                    INITS,
                    LOOKALIKE,
                    OTHER_SPACE,
                ];
                let out: String = listed
                    .iter()
                    .flat_map(|r| {
                        let prefix = if r.starts_with("postgres") {
                            "docker.io/library/"
                        } else if podman {
                            "localhost/"
                        } else {
                            ""
                        };
                        [prefix, r, "\n"]
                    })
                    .collect();
                return result(0, &out, "");
            }
            if verb.get(1) == Some(&"inspect") {
                if unreadable(&last) {
                    return result(
                        125,
                        "",
                        "Error: getting container from store: container not known",
                    );
                }
                return result(0, &format!("{}\n", labels(&last)), "");
            }
            let owner = args
                .iter()
                .find_map(|arg| arg.strip_prefix(&format!("label={OWNER_LABEL}=")));
            let host = args
                .iter()
                .find_map(|arg| arg.strip_prefix(&format!("label={HOST_LABEL}=")));
            if verb.first() == Some(&"ps")
                && let (Some(owner), Some(host)) = (owner, host)
            {
                let out: String = containers
                    .iter()
                    .filter_map(|line| line.split_once('\t').map(|(name, _)| name))
                    .filter(|name| labels(name) == format!("{owner}\t{host}"))
                    .flat_map(|name| [name, "\n"])
                    .collect();
                return result(0, &out, "");
            }
            if verb.first() == Some(&"ps") && has("--quiet") {
                let used = last.ends_with(&format!("={IN_USE}"));
                return result(0, if used { "f00d\n" } else { "" }, "");
            }
            if verb.first() == Some(&"ps") {
                return result(0, &format!("{}\n", containers.join("\n")), "");
            }
            result(0, "", "")
        }
    }

    fn swept(fake: &Fake) -> Option<String> {
        remove_leftovers(fake, &mut |args| fake.quiet(args))
    }

    fn removals(fake: &Fake) -> Vec<Vec<String>> {
        fake.calls()
            .into_iter()
            .filter(|c| {
                c.first().is_some_and(|w| w == "rm")
                    || c.starts_with(&["image".into(), "rm".into()])
            })
            .collect()
    }

    fn call(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn lists_by_this_hosts_labels_all_but_the_working_containers_no_label_reaches() {
        let fake = Fake::new(cli(false)).alive(&[222]);
        swept(&fake);
        let calls = fake.calls();
        let external = |c: &Vec<String>| c.contains(&"--external".into());
        assert_eq!(calls.iter().filter(|c| external(c)).count(), 1);
        let lists: Vec<&Vec<String>> = calls
            .iter()
            .filter(|c| {
                c.starts_with(&call(&["image", "ls"]))
                    || (c.first().is_some_and(|w| w == "ps")
                        && !external(c)
                        && !c.contains(&"--quiet".into())
                        && !c
                            .iter()
                            .any(|a| a.starts_with(&format!("label={OWNER_LABEL}="))))
            })
            .collect();
        assert_eq!(lists.len(), 2);
        for list in lists {
            assert!(list.contains(&OWNER_LABEL.replace("org", "label=org")));
            assert!(list.contains(&format!("label={HOST_LABEL}={HOST}/{SPACE}")));
        }
        let images = calls
            .iter()
            .find(|c| c.starts_with(&call(&["image", "ls"])));
        assert!(
            images
                .unwrap()
                .contains(&"reference=bazhen-test-real".to_owned())
        );
    }

    #[test]
    fn removes_the_stopped_containers_of_this_hosts_gone_runs_then_their_unused_images() {
        let fake = Fake::new(cli(false)).alive(&[222]);
        swept(&fake);
        assert_eq!(
            removals(&fake),
            [
                call(&["rm", "bz-real-111-aaaaaa-api"]),
                call(&["image", "rm", DEAD])
            ]
        );
    }

    #[test]
    fn removes_the_same_leftovers_under_podman_which_words_its_lists_and_errors_its_own_way() {
        let fake = Fake::new(cli(true)).alive(&[222]);
        swept(&fake);
        assert_eq!(
            removals(&fake),
            [
                call(&["rm", "bz-real-111-aaaaaa-api"]),
                call(&["image", "rm", &format!("localhost/{DEAD}")]),
            ]
        );
    }

    #[test]
    fn removes_a_gone_runs_containers_left_removing_or_unreadable_by_their_labels_then_their_image()
    {
        let fake = Fake::new(listing(true, &STRANDED)).alive(&[222]);
        swept(&fake);
        assert_eq!(
            removals(&fake),
            [
                call(&["rm", STRANDED_REMOVING]),
                call(&["rm", UNREADABLE]),
                call(&["image", "rm", &format!("localhost/{DEAD}")]),
            ]
        );
    }

    #[test]
    fn force_removes_the_working_containers_of_this_hosts_gone_runs_before_their_images() {
        let tagged = [
            ('a', Some(format!("{HOST}/{SPACE}/bz-real-111-aaaaaa"))),
            ('b', Some(format!("{HOST}/{SPACE}/bz-real-222-bbbbbb"))),
            (
                'c',
                Some(format!("{HOST}/{SPACE}/bz-real-{OWN_PID}-cccccc")),
            ),
            ('d', Some(format!("{HOST}/{SPACE}/bz-real-1-dddddd"))),
            ('e', Some(format!("elsewhere/{SPACE}/bz-real-111-aaaaaa"))),
            ('f', None),
            ('0', Some(format!("{HOST}/{SPACE}/bz-real-111-aaaaaa"))),
        ];
        let listed: Vec<(String, &str)> = tagged
            .iter()
            .map(|(digit, _)| {
                (
                    working_id(*digit),
                    if *digit == '0' { "exited" } else { "storage" },
                )
            })
            .collect();
        let fake = tagged
            .iter()
            .fold(
                Fake::new(with_storage(listed, cli(true))),
                |fake, (digit, tag)| fake.working(&working_id(*digit), tag.as_deref()),
            )
            .alive(&[222]);
        assert_eq!(swept(&fake), None);
        assert_eq!(
            removals(&fake),
            [
                call(&["rm", "bz-real-111-aaaaaa-api"]),
                call(&["rm", "--force", &working_id('a')]),
                call(&["image", "rm", &format!("localhost/{DEAD}")]),
            ]
        );
    }

    /// A host with one working container in storage, of the run 111, gone from here, tagged
    /// `tag`.
    fn one_working(tag: &str) -> Fake {
        let listed = vec![(working_id('a'), "storage")];
        Fake::new(with_storage(listed, cli(true))).working(&working_id('a'), Some(tag))
    }

    fn forced(fake: &Fake) -> Vec<Vec<String>> {
        removals(fake)
            .into_iter()
            .filter(|call| call.get(1).is_some_and(|arg| arg == "--force"))
            .collect()
    }

    #[test]
    fn keeps_the_working_containers_of_a_run_in_another_pid_namespace_of_this_host() {
        // A devcontainer that drives this host's Podman, and is named as it is: its run's pid is
        // no process here, but that says nothing of whether the run is alive.
        let fake = one_working(&format!("{HOST}/{OTHER}/bz-real-111-aaaaaa"));
        assert_eq!(swept(&fake), None);
        assert_eq!(forced(&fake), Vec::<Vec<String>>::new());
    }

    #[test]
    fn keeps_the_working_containers_whose_tag_names_no_pid_namespace_or_an_unnamed_one() {
        for tag in [
            format!("{HOST}/bz-real-111-aaaaaa"),
            format!("{HOST}/-/bz-real-111-aaaaaa"),
        ] {
            let fake = one_working(&tag);
            assert_eq!(swept(&fake), None, "{tag}");
            assert_eq!(forced(&fake), Vec::<Vec<String>>::new(), "{tag}");
        }
    }

    #[test]
    fn keeps_the_containers_and_images_another_pid_namespace_under_this_hosts_name_labelled() {
        let fake = Fake::new(cli(true));
        swept(&fake);
        let removed = removals(&fake);
        assert!(
            !removed
                .iter()
                .flatten()
                .any(|arg| arg.contains("bz-real-888-")),
            "{removed:?}"
        );
    }

    #[test]
    fn removes_nothing_and_is_blind_where_its_pid_namespace_cant_be_named() {
        let fake = one_working(&format!("{HOST}/{SPACE}/bz-real-111-aaaaaa"))
            .dirs(&["/tmp/bz-real-111-xxxxxx".to_owned()])
            .unnamed_space("/proc/self/ns/pid: No such file or directory");
        let blind = swept(&fake);
        assert!(
            blind
                .as_deref()
                .is_some_and(|why| why.contains("pid namespace can't be named")
                    && why.contains("/proc/self/ns/pid")),
            "{blind:?}"
        );
        assert_eq!(removals(&fake), Vec::<Vec<String>>::new());
        assert_eq!(fake.removed(), Vec::<std::path::PathBuf>::new());
    }

    #[test]
    fn is_blind_and_forces_out_nothing_when_podman_cant_list_the_containers_in_storage() {
        let fake = Fake::new(|args: &[String]| {
            if args.iter().any(|arg| arg == "--external") {
                result(125, "", "Error: database is locked")
            } else {
                cli(true)(args)
            }
        });
        let blind = swept(&fake);
        assert!(
            blind
                .as_deref()
                .is_some_and(|why| why.contains("database is locked")),
            "{blind:?}"
        );
        assert_eq!(forced(&fake), Vec::<Vec<String>>::new());
    }

    #[test]
    fn removes_only_the_context_dirs_of_runs_that_are_gone_never_its_own() {
        let dirs = [
            "/tmp/bz-real-111-xxxxxx".to_owned(),
            "/tmp/bz-real-222-yyyyyy".to_owned(),
            format!("/tmp/bz-real-{OWN_PID}-zzzzzz"),
            "/tmp/bz-real-1-wwwwww".to_owned(),
        ];
        let fake = Fake::new(cli(false)).alive(&[222]).dirs(&dirs);
        swept(&fake);
        assert_eq!(fake.removed(), [PathBuf::from("/tmp/bz-real-111-xxxxxx")]);
    }

    #[test]
    fn says_which_gone_runs_image_it_removed_and_which_it_couldnt() {
        let refuses = |args: &[String]| {
            if args.starts_with(&call(&["image", "rm"])) {
                result(
                    1,
                    "",
                    "Emulate Docker CLI using podman. x\nError: image is in use",
                )
            } else {
                cli(false)(args)
            }
        };
        let fake = Fake::new(cli(false)).alive(&[222]);
        swept(&fake);
        let kept = Fake::new(refuses).alive(&[222]);
        swept(&kept);
        assert_eq!(
            [fake.said(), kept.said()],
            [
                vec![format!(
                    "test-real: removed {DEAD}, left by a run that is gone"
                )],
                vec![format!("test-real: kept {DEAD}: Error: image is in use")],
            ]
        );
    }

    #[test]
    fn reads_an_owner_only_from_a_name_a_run_made() {
        assert_eq!(owner_of("bz-real-4242-AbC123"), Some(4242));
        assert_eq!(owner_of("bz-real-4242-AbC123-slice-probe-0"), Some(4242));
        for name in [
            "bz-real-WDZqbF",
            "bz-real-1-abcdef",
            "bz-real-0-dry-run",
            "bz-real-12-",
            "bz-real--abc",
            "bz-real-12-a b",
            "bz-real-1x-abc",
            "xbz-real-12-abc",
        ] {
            assert_eq!(owner_of(name), None, "{name}");
        }
    }

    #[test]
    fn calls_a_removal_done_when_there_was_nothing_left_to_remove() {
        let ended = |code, err: &str| DockerResult {
            code,
            out: String::new(),
            err: err.to_owned(),
        };
        let notice = "Emulate Docker CLI using podman. Create /etc/containers/nodocker.";
        assert!(gone(&ended(Some(0), "")));
        assert!(gone(&ended(
            Some(1),
            "Error response from daemon: No such container: x"
        )));
        assert!(gone(&ended(
            Some(2),
            &format!("{notice}\nError: x: image not known\n")
        )));
        assert!(!gone(&ended(
            Some(1),
            "Error response from daemon: conflict"
        )));
        assert!(!gone(&ended(None, "docker rm timed out")));
    }
}
