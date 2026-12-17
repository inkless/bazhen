//! The gallery rail, `scripts/xtask.sh gallery`: the gallery's stories in the renderer their
//! baselines are drawn in, the gallery stage of tests/real/Dockerfile, through a plain docker on
//! any host. `make test-gallery` runs it, CI's gallery job among them, and `make gallery-baselines`
//! runs it with `--update` to draw them afresh.
//!
//! Its container runs no daemon, holder or agent, so nothing in it signals a process of the host's:
//! only the stories' dev server and Chromium, with no network, under the capped every test target
//! runs in, which owns the container's PID namespace. That is why it needs no disposable host.
//! Nor does it look for test-real's slice, which holds every run's containers under one memory cap
//! together: it runs where containers land, as Docker Desktop and rootful Docker put them outside
//! it, and gives its container a cap of its own instead, half the machine's memory and at most
//! [`MEMORY_CAP`], test-real's share of the CPUs, and [`PIDS`] tasks. So one run can't take the
//! machine, though gallery runs side by side are held to no total. It shares test-real's sweep,
//! labels and cleanup, and brings back the run's report and, with `--update`, the baselines it
//! drew, and nothing else.

use std::path::Path;

use crate::Refused;
use crate::args::make_run;
use crate::budget::{CPUS_VAR, MEMORY_VAR, cpu_budget, memory_budget};
use crate::gallery::{IN_CONTAINER, REPORTS, SNAPSHOTS, copy_out};
use crate::run::{Error, Made, Runner, build_command, cleaned_up, labels, owned, reason};
use crate::sweep::{REPOSITORY, run_prefix};
use crate::working::{RUN_ARG, host_name, run_tag};

/// The Dockerfile's stage the stories run in: the renderer, the repository and its packages.
pub const STAGE: &str = "gallery";
/// The make target the container runs: the stories, in the renderer.
pub const TARGET: &str = "test-gallery-in-renderer";
/// What `--update` has the gallery's Playwright do: write every story's baseline afresh.
pub const UPDATE_SNAPSHOTS: &str = "--update-snapshots=all";
/// The most memory the container gets, in bytes, unless the budget's variable says otherwise:
/// what CI's gallery job gave it. Its memory plus swap is the same, so a runaway meets the cap at
/// once.
pub const MEMORY_CAP: u64 = 6 * 1024 * 1024 * 1024;
/// The most tasks the container may run: Chromium's processes and threads, the dev server's, and
/// room besides, but no fork bomb.
pub const PIDS: &str = "4096";
/// What a build context is made with as falsify's base, which the gallery stage never reads.
const NO_BASE: &str = "HEAD";

/// What the rail is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// Draw every baseline afresh and bring them back into the worktree, in place of its own.
    pub update: bool,
    /// The platform docker builds and runs the image for, where it isn't the host's own.
    pub platform: Option<String>,
    /// An image already built from the stage, which the rail neither builds nor removes.
    pub image: Option<String>,
    /// Playwright's arguments, after `--`.
    pub args: Vec<String>,
}

/// The usage every refusal of the command line says.
pub const USAGE: &str = "usage: scripts/xtask.sh gallery [--update] [--platform <os/arch>] \
                         [--image <image built from the gallery stage>] [-- <playwright args>…]";

/// Reads the rail's command line. An option takes the word after it as its value; one that
/// starts with `-`, or none, is no value.
///
/// # Errors
///
/// A word it doesn't know, or an option with no value.
pub fn parse(args: &[String]) -> Result<Request, Refused> {
    let mut request = Request {
        update: false,
        platform: None,
        image: None,
        args: vec![],
    };
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--" => {
                request.args = words.cloned().collect();
                break;
            }
            "--update" => request.update = true,
            "--platform" | "--image" => {
                let value = words
                    .next()
                    .filter(|value| !value.is_empty() && !value.starts_with('-'))
                    .ok_or(Refused::Gallery)?
                    .clone();
                if word == "--platform" {
                    request.platform = Some(value);
                } else {
                    request.image = Some(value);
                }
            }
            _ => return Err(Refused::Gallery),
        }
    }
    if request.update && request.image.is_some() {
        return Err(Refused::GalleryUpdateImage);
    }
    Ok(request)
}

/// What the container may use: its CPUs and memory, as docker reads them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    pub cpus: String,
    pub memory: String,
}

/// The container's CPUs, test-real's share of this machine's, and its memory, half the machine's
/// and at most [`MEMORY_CAP`]: the budget's variables override either.
///
/// # Errors
///
/// What the budget's variables refuse, or a machine whose memory is unknown with none set.
pub fn limits(host: &dyn crate::Host) -> Result<Limits, Refused> {
    let cpus = cpu_budget(host.var(CPUS_VAR).as_deref(), host.cores())?;
    let set = host.var(MEMORY_VAR).filter(|text| !text.is_empty());
    let half = memory_budget(set.as_deref(), host.total_memory(), true)?;
    let memory = match (&set, half.parse::<u64>()) {
        (None, Ok(bytes)) => bytes.min(MEMORY_CAP).to_string(),
        _ => half,
    };
    Ok(Limits { cpus, memory })
}

/// Runs the gallery as `args` asks: the exit code, 128 + the signal's number once one arrived.
///
/// # Errors
///
/// What the command line refuses, before anything is done, and a build context that couldn't be
/// made, after the rail has cleaned up.
pub fn gallery(args: &[String], host: &dyn crate::Host) -> Result<i32, Error> {
    let request = parse(args)?;
    let limits = limits(host)?;
    cleaned_up(host, |runner, made| draw(&request, &limits, runner, made))
}

/// The `--platform` of a build or run, where one is asked for.
fn platform(request: &Request) -> Vec<String> {
    request
        .platform
        .iter()
        .flat_map(|platform| ["--platform".to_owned(), platform.clone()])
        .collect()
}

/// The stories' container, as CI's gallery job ran it before it ran this.
fn gallery_run(
    request: &Request,
    limits: &Limits,
    container: &str,
    labels: &[String],
    image: &str,
) -> Vec<String> {
    let mut run = owned(&[
        "run",
        "--init",
        // The init passes a forwarded signal to the whole process group of make, so it reaches
        // capped, which passes it on to the stories' own.
        "--env",
        "TINI_KILL_PROCESS_GROUP=1",
        // capped claims the container's PID namespace: the container has no systemd to give it a
        // scope.
        "--env",
        "BZ_CAPPED_OWNS_PID_NAMESPACE=1",
        "--name",
        container,
    ]);
    run.extend(labels.iter().cloned());
    // Chromium needs more shared memory than a container's default 64 MB.
    run.extend(owned(&[
        "--network",
        "none",
        "--shm-size",
        "1g",
        "--cpus",
        &limits.cpus,
        "--memory",
        &limits.memory,
        "--memory-swap",
        &limits.memory,
        "--pids-limit",
        PIDS,
    ]));
    run.extend(platform(request));
    run.push(image.to_owned());
    let mut args: Vec<String> = vec![];
    if request.update {
        args.push(UPDATE_SNAPSHOTS.to_owned());
    }
    args.extend(request.args.iter().cloned());
    run.extend(make_run(TARGET, &args));
    run
}

/// Builds the stage, unless the request names an image, and runs the stories in it: whether
/// they passed, and with `--update` whether their baselines came back.
fn draw(
    request: &Request,
    limits: &Limits,
    runner: &Runner<'_>,
    made: &mut Made,
) -> Result<i32, Error> {
    let host = runner.host;
    let labels = labels(host.pid(), &host_name(host));
    let (name, image) = if let Some(image) = &request.image {
        // `bz-real-<pid>`, so its container's name tells the sweep its owner, as a built run's.
        let prefix = run_prefix(host.pid());
        (prefix.trim_end_matches('-').to_owned(), image.clone())
    } else {
        let prepared = host.prepare(NO_BASE, &run_prefix(host.pid()))?;
        let dir = prepared.dir.to_string_lossy().into_owned();
        made.dir = Some(dir.clone());
        let name = Path::new(&dir)
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let image = format!("{REPOSITORY}:{name}");
        made.image = Some(image.clone());
        let mut build_args = prepared.build_args;
        let tag = run_tag(host, &name);
        build_args.push((RUN_ARG.to_owned(), tag.clone()));
        made.tag = Some(tag);
        let mut build = build_command(&image, &labels, &build_args, &dir);
        let mut stage = owned(&["--target", STAGE]);
        stage.extend(platform(request));
        build.splice(1..1, stage);
        if !runner.step(&build) {
            if runner.interrupted.get().is_none() {
                host.tell("gallery: failed, its image unbuilt");
            }
            return Ok(1);
        }
        (name, image)
    };
    let container = format!("{name}-{STAGE}");
    made.containers.push(container.clone());
    let mut passed = runner.step(&gallery_run(request, limits, &container, &labels, &image));
    if runner.interrupted.get().is_some() {
        return Ok(1);
    }
    for (inside, at) in REPORTS {
        match bring_back(runner, &container, inside, at) {
            Ok(()) => {}
            // A folder the run wrote none of, as when every story passed.
            Err(Missed::Copy(why)) => host.say(&format!("gallery: brought back no {at}: {why}")),
            Err(Missed::Refused(why)) => {
                host.say(&format!("gallery: refused {at}: {why}"));
                passed = false;
            }
        }
        if runner.interrupted.get().is_some() {
            return Ok(1);
        }
    }
    if passed && request.update {
        match bring_back(runner, &container, IN_CONTAINER, SNAPSHOTS) {
            Ok(()) => host.say(&format!(
                "gallery: drew the baselines afresh into {SNAPSHOTS}"
            )),
            Err(Missed::Copy(why) | Missed::Refused(why)) => {
                host.say(&format!(
                    "gallery: couldn't bring the baselines back, so {SNAPSHOTS} is as it was: {why}"
                ));
                passed = false;
            }
        }
        if runner.interrupted.get().is_some() {
            return Ok(1);
        }
    }
    host.tell(if passed {
        "gallery: passed"
    } else {
        "gallery: failed"
    });
    Ok(i32::from(!passed))
}

/// Why a folder wasn't brought back.
enum Missed {
    /// The copy out of the container failed: it isn't there, or docker couldn't copy it.
    Copy(String),
    /// The copy held what may not reach the worktree, a link above all, or couldn't be put there.
    Refused(String),
}

/// Copies `inside` out of `container`, and puts it at `at` in the worktree in place of what was
/// there, or says why it didn't.
fn bring_back(runner: &Runner<'_>, container: &str, inside: &str, at: &str) -> Result<(), Missed> {
    let mut why = String::new();
    let replaced = runner.host.replace(at, &mut |staging| {
        let Some(to) = staging.to_str() else {
            why = format!("{} is no UTF-8 path", staging.display());
            return false;
        };
        match copy_out(container, inside, to).map(|cp| runner.quiet(&cp)) {
            Ok(copied) if copied.code == Some(0) => true,
            Ok(copied) => {
                why = reason(&copied);
                false
            }
            Err(refused) => {
                why = refused.to_string();
                false
            }
        }
    });
    match replaced {
        Ok(true) => Ok(()),
        Ok(false) => Err(Missed::Copy(why)),
        Err(error) => Err(Missed::Refused(error.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::Stop;
    use crate::fake::{Answer, Fake, IMAGE, OWN_PID, PINS, RUN, TOP, passing, result, verb};

    const SIGINT: i32 = 2;

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    fn ran(fake: &Fake, args: &[&str]) -> i32 {
        gallery(&words(args), fake).unwrap()
    }

    fn is_gallery(args: &[String]) -> bool {
        args.first().is_some_and(|w| w == "run") && args.iter().any(|a| a == TARGET)
    }

    fn of_kind(fake: &Fake, kind: &str) -> Vec<Vec<String>> {
        fake.calls()
            .into_iter()
            .filter(|c| c.first().is_some_and(|w| w == kind))
            .collect()
    }

    fn cleanup(fake: &Fake) -> Vec<Vec<String>> {
        fake.calls()
            .into_iter()
            .filter(|c| c.first().is_some_and(|w| w == "rm") || verb(c) == "image rm")
            .collect()
    }

    fn staged(at: &str) -> PathBuf {
        PathBuf::from(format!("{TOP}/{at}.staged-{OWN_PID}"))
    }

    fn reports() -> Vec<PathBuf> {
        REPORTS.iter().map(|(_, at)| staged(at)).collect()
    }

    /// The labels everything the fake's run makes carries.
    fn own_labels(fake: &Fake) -> Vec<String> {
        labels(OWN_PID, &host_name(fake))
    }

    fn answers(gallery: Answer, cp: Answer) -> impl Fn(&[String]) -> Answer {
        move |args: &[String]| {
            if is_gallery(args) {
                gallery.clone()
            } else if args.first().is_some_and(|w| w == "cp") {
                cp.clone()
            } else {
                passing(args)
            }
        }
    }

    #[test]
    fn builds_the_gallery_stage_and_runs_its_tests_as_ci_did_with_no_network_or_probe() {
        let fake = Fake::new(passing).workstation();
        assert_eq!(
            ran(
                &fake,
                &["--platform", "linux/amd64", "--", "--shard", "1/2"]
            ),
            0
        );
        let build = of_kind(&fake, "build").remove(0);
        assert_eq!(
            build.get(..5),
            Some(&words(&["build", "--target", "gallery", "--platform", "linux/amd64"])[..])
        );
        for (name, value) in PINS {
            assert!(build.contains(&format!("{name}={value}")), "{build:?}");
        }
        assert!(
            !build.iter().any(|w| w.starts_with("BASE_REF=")),
            "{build:?}"
        );
        let mut expected = words(&[
            "run",
            "--init",
            "--env",
            "TINI_KILL_PROCESS_GROUP=1",
            "--env",
            "BZ_CAPPED_OWNS_PID_NAMESPACE=1",
            "--name",
            &format!("{RUN}-gallery"),
        ]);
        expected.extend(own_labels(&fake));
        expected.extend(words(&[
            "--network",
            "none",
            "--shm-size",
            "1g",
            // Half the fake's 16 cores, and its 64 GiB halved, then held to 6 GiB.
            "--cpus",
            "8",
            "--memory",
            "6442450944",
            "--memory-swap",
            "6442450944",
            "--pids-limit",
            "4096",
            "--platform",
            "linux/amd64",
            IMAGE,
            "make",
            "test-gallery-in-renderer",
            "ARGS=--shard 1/2",
        ]));
        assert_eq!(of_kind(&fake, "run"), [expected]);
        assert_eq!(fake.told(), ["gallery: passed"]);
        // Its report alone, with no --update: no baselines come back.
        assert_eq!(fake.replaced(), reports());
        assert!(
            !of_kind(&fake, "cp")
                .iter()
                .any(|cp| cp.iter().any(|w| w.contains(IN_CONTAINER))),
            "{:?}",
            fake.calls()
        );
        assert_eq!(fake.removed(), [PathBuf::from(format!("/tmp/{RUN}"))]);
        assert_eq!(
            cleanup(&fake),
            [
                words(&["rm", "--force", &format!("{RUN}-gallery")]),
                words(&["image", "rm", IMAGE])
            ]
        );
    }

    #[test]
    fn runs_an_image_it_is_handed_and_neither_builds_nor_removes_it() {
        let fake = Fake::new(passing);
        assert_eq!(ran(&fake, &["--image", "bazhen-gallery"]), 0);
        assert_eq!(of_kind(&fake, "build"), [] as [Vec<String>; 0]);
        let container = format!("bz-real-{OWN_PID}-gallery");
        let run = of_kind(&fake, "run").remove(0);
        assert!(
            run.ends_with(&words(&["bazhen-gallery", "make", TARGET])),
            "{run:?}"
        );
        assert!(run.windows(2).any(|w| w == ["--name", container.as_str()]));
        assert_eq!(cleanup(&fake), [words(&["rm", "--force", &container])]);
        assert_eq!(fake.removed(), [] as [PathBuf; 0]);
    }

    #[test]
    fn brings_back_its_report_and_with_update_the_baselines_it_drew_afresh() {
        let fake = Fake::new(passing);
        assert_eq!(ran(&fake, &["--update"]), 0);
        let run = of_kind(&fake, "run").remove(0);
        assert!(
            run.ends_with(&words(&[
                IMAGE,
                "make",
                TARGET,
                "ARGS=--update-snapshots=all"
            ])),
            "{run:?}"
        );
        let container = format!("{RUN}-gallery");
        let mut copied: Vec<Vec<String>> = REPORTS
            .iter()
            .map(|(inside, at)| {
                words(&[
                    "cp",
                    &format!("{container}:{inside}"),
                    &staged(at).display().to_string(),
                ])
            })
            .collect();
        copied.push(words(&[
            "cp",
            &format!("{container}:{IN_CONTAINER}"),
            &staged(SNAPSHOTS).display().to_string(),
        ]));
        assert_eq!(of_kind(&fake, "cp"), copied);
        let mut replaced = reports();
        replaced.push(staged(SNAPSHOTS));
        assert_eq!(fake.replaced(), replaced);
    }

    /// A redraw passes a shard or filter on to Playwright, which draws only the stories it names;
    /// the image holds every baseline the worktree has, so the folder brought back keeps the rest.
    #[test]
    fn passes_a_shard_or_filter_on_to_playwright_when_redrawing() {
        let fake = Fake::new(passing);
        assert_eq!(
            ran(&fake, &["--update", "--", "--shard", "2/3", "-g", "button"]),
            0
        );
        let run = of_kind(&fake, "run").remove(0);
        assert!(
            run.ends_with(&words(&[
                IMAGE,
                "make",
                TARGET,
                "ARGS=--update-snapshots=all --shard 2/3 -g button"
            ])),
            "{run:?}"
        );
    }

    #[test]
    fn brings_back_the_report_of_a_failed_run_but_no_baselines() {
        let fake = Fake::new(answers(result(1, "", ""), result(0, "", "")));
        assert_eq!(ran(&fake, &["--update"]), 1);
        assert_eq!(fake.replaced(), reports());
        assert_eq!(fake.told(), ["gallery: failed"]);
        assert_eq!(
            cleanup(&fake),
            [
                words(&["rm", "--force", &format!("{RUN}-gallery")]),
                words(&["image", "rm", IMAGE])
            ]
        );
    }

    #[test]
    fn passes_without_a_report_folder_the_run_left_none_of_but_fails_without_its_baselines() {
        let why = "Error: Could not find the file";
        let fake = Fake::new(answers(result(0, "", ""), result(1, "", why)));
        assert_eq!(ran(&fake, &[]), 0);
        assert_eq!(fake.told(), ["gallery: passed"]);
        let said = fake.said().join("\n");
        assert!(
            said.contains(&format!(
                "gallery: brought back no tests/e2e/gallery-report/test-results: {why}"
            )),
            "{said}"
        );
        let updating = Fake::new(answers(result(0, "", ""), result(1, "", why)));
        assert_eq!(ran(&updating, &["--update"]), 1);
        assert_eq!(updating.replaced(), [] as [PathBuf; 0]);
        let said = updating.said().join("\n");
        assert!(
            said.contains(&format!(
                "gallery: couldn't bring the baselines back, so {SNAPSHOTS} is as it was: {why}"
            )),
            "{said}"
        );
        assert_eq!(updating.told(), ["gallery: failed"]);
    }

    #[test]
    fn stops_the_stories_on_a_signal_brings_nothing_back_and_cleans_up() {
        let fake = Fake::new(answers(Answer::Pending, result(0, "", "")))
            .signal_when("run --init", SIGINT);
        assert_eq!(ran(&fake, &["--update"]), 130);
        assert_eq!(fake.stopped(), [Stop::Int]);
        assert_eq!(of_kind(&fake, "cp"), [] as [Vec<String>; 0]);
        assert_eq!(fake.replaced(), [] as [PathBuf; 0]);
        assert_eq!(fake.told(), [] as [String; 0]);
        assert_eq!(
            cleanup(&fake),
            [
                words(&["rm", "--force", &format!("{RUN}-gallery")]),
                words(&["image", "rm", IMAGE])
            ]
        );
    }

    #[test]
    fn stops_copying_out_on_a_signal_and_leaves_the_baselines_as_they_were() {
        let first = format!("cp {RUN}-gallery:{}", REPORTS[0].0);
        let fake =
            Fake::new(answers(result(0, "", ""), Answer::Pending)).signal_when(&first, SIGINT);
        assert_eq!(ran(&fake, &["--update"]), 130);
        assert_eq!(fake.stopped(), [Stop::Int]);
        assert_eq!(of_kind(&fake, "cp").len(), 1);
        assert_eq!(fake.replaced(), [] as [PathBuf; 0]);
        assert_eq!(fake.told(), [] as [String; 0]);
        assert_eq!(
            cleanup(&fake),
            [
                words(&["rm", "--force", &format!("{RUN}-gallery")]),
                words(&["image", "rm", IMAGE])
            ]
        );
    }

    #[test]
    fn runs_no_stories_when_the_image_wont_build_and_says_so() {
        let fake = Fake::new(|args: &[String]| {
            if args.first().is_some_and(|w| w == "build") {
                result(1, "", "")
            } else {
                passing(args)
            }
        });
        assert_eq!(ran(&fake, &[]), 1);
        assert_eq!(of_kind(&fake, "run"), [] as [Vec<String>; 0]);
        assert_eq!(fake.told(), ["gallery: failed, its image unbuilt"]);
        assert_eq!(cleanup(&fake), [words(&["image", "rm", IMAGE])]);
        assert_eq!(fake.removed(), [PathBuf::from(format!("/tmp/{RUN}"))]);
    }

    #[test]
    fn refuses_an_unknown_word_or_an_option_without_its_value_before_it_does_anything() {
        for args in [
            &["gallery"][..],
            &["--platform"],
            &["--platform", "--update"],
            &["--image"],
            &["--image", ""],
            &["--shard", "1/2"],
        ] {
            let fake = Fake::new(passing);
            assert!(
                matches!(
                    gallery(&words(args), &fake),
                    Err(Error::Refused(Refused::Gallery))
                ),
                "{args:?}"
            );
            assert_eq!(fake.calls(), [] as [Vec<String>; 0], "{args:?}");
        }
        assert_eq!(
            parse(&words(&["--update", "--image", "bazhen-gallery"])),
            Err(Refused::GalleryUpdateImage)
        );
        assert_eq!(
            parse(&words(&["--update", "--", "--update", "-g", "Tokens"])).unwrap(),
            Request {
                update: true,
                platform: None,
                image: None,
                args: words(&["--update", "-g", "Tokens"]),
            }
        );
    }
}
