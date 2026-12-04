//! Whether a run's containers can join the slice every capped run shares, so their memory counts
//! against its cap with every other test's.

use bazhen_rails::SLICE;

use crate::Host;
use crate::sweep::{Quiet, lines};

/// Where a run's containers go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Placement {
    /// Into the slice, by `--cgroup-parent`.
    InSlice,
    /// Outside it, and why they can't go there.
    Outside(String),
}

impl Placement {
    /// The flags that put a container where this says.
    #[must_use]
    pub fn flags(&self) -> Vec<String> {
        match self {
            Self::InSlice => vec!["--cgroup-parent".to_owned(), SLICE.to_owned()],
            Self::Outside(_) => vec![],
        }
    }
}

/// The probe containers a run starts, by name, with its image and labels.
#[derive(Debug)]
pub struct Probe<'a> {
    pub image: &'a str,
    pub names: &'a [String],
    pub labels: &'a [String],
}

/// Where a run's containers land, decided by a probe container started with the slice as its
/// parent, tried twice, so a host under load alone doesn't keep a run out. It must land in this
/// user's own slice, under the user's systemd, and the slice must have a cap: rootful Docker makes
/// a system slice of the same name, and a run not started through capped may find it uncapped.
pub fn slice_parent(
    host: &dyn Host,
    quiet: &mut Quiet<'_>,
    probe: &Probe<'_>,
    interrupted: &dyn Fn() -> bool,
) -> Placement {
    let ours = format!("/user@{}.service/bazhen.slice/{SLICE}", host.uid());
    let mut why = format!("a probe container wouldn't start in {SLICE}");
    for name in probe.names {
        if interrupted() {
            break;
        }
        let mut start: Vec<String> = ["run", "--detach", "--rm", "--name", name]
            .iter()
            .map(|word| (*word).to_owned())
            .collect();
        start.extend(probe.labels.iter().cloned());
        start.extend(
            [
                "--network",
                "none",
                "--cgroup-parent",
                SLICE,
                "--entrypoint",
                "sleep",
            ]
            .map(str::to_owned),
        );
        start.push(probe.image.to_owned());
        // `--rm` removes it once stopped, or once it ends by itself, should this run be killed.
        start.push("60".to_owned());
        if quiet(&start).code != Some(0) {
            continue;
        }
        let inspected = lines(
            quiet,
            &["inspect", "--format", "{{.State.Pid}} {{.Id}}", name],
        );
        // Read while the probe runs: once it is stopped and reaped, its /proc entry is gone.
        let placement = landing(host, inspected.first().map_or("", String::as_str), &ours);
        quiet(&["stop", "--time", "0", name].map(str::to_owned));
        if let Some(placement) = placement {
            return placement;
        }
        "a probe container's cgroup couldn't be read".clone_into(&mut why);
    }
    Placement::Outside(why)
}

/// Whether `id` is a container's full id.
fn is_container_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Where a probe landed, from its `inspect` pid and id, or nothing where its cgroup can't be read.
/// The pid is the runtime's, and in a pid namespace of the runtime's own it can name one of this
/// host's processes, even one in the slice, so the cgroup must also be the container's own.
fn landing(host: &dyn Host, inspected: &str, ours: &str) -> Option<Placement> {
    let mut words = inspected.split_whitespace();
    let pid = words.next().and_then(|pid| pid.parse::<u32>().ok())?;
    let id = words.next().filter(|id| is_container_id(id))?;
    let cgroup = host.cgroup_of(pid).filter(|_| pid > 1)?;
    if !cgroup.contains(id) {
        return Some(Placement::Outside(format!(
            "the probe's pid {pid} names a process in {cgroup}, not the probe"
        )));
    }
    let Some(at) = cgroup.find(&format!("{ours}/")) else {
        return Some(Placement::Outside(format!(
            "a container lands in {cgroup}, not {ours}"
        )));
    };
    // The slice itself, however deep a runtime puts its containers below it.
    let slice = cgroup.get(..at + ours.len()).unwrap_or(&cgroup);
    // A cap of the whole machine holds nothing together.
    Some(match host.memory_max(slice) {
        Some(cap) if host.total_memory().is_some_and(|total| cap < total) => Placement::InSlice,
        _ => Placement::Outside(format!("{SLICE} has no memory cap")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{Answer, Fake, IMAGE, PROBE_ID, PROBES, passing, result, user_slice, verb};

    const LABELS: [&str; 2] = ["--label", "org.bazhen.test-real=1"];

    fn placed(fake: &Fake) -> Placement {
        let names = PROBES.map(str::to_owned);
        let labels = LABELS.map(str::to_owned);
        let probe = Probe {
            image: IMAGE,
            names: &names,
            labels: &labels,
        };
        slice_parent(fake, &mut |args| fake.quiet(args), &probe, &|| false)
    }

    /// A probe whose `inspect` prints `inspected`.
    fn inspected(inspected: &'static str) -> impl Fn(&[String]) -> Answer {
        move |args: &[String]| {
            if verb(args) == "inspect --format" {
                result(0, inspected, "")
            } else {
                passing(args)
            }
        }
    }

    fn in_user_slice() -> String {
        format!("{}/libpod-{PROBE_ID}.scope", user_slice())
    }

    const PID_AND_ID: &str =
        "4343 8308b241d5e554f9f53cb7d564ac0d4005e37119f15c6cb6bbd630ea6d859ded\n";

    #[test]
    fn starts_a_labelled_probe_in_the_slice_that_ends_by_itself() {
        let fake = Fake::new(passing);
        placed(&fake);
        let mut wanted: Vec<String> = ["run", "--detach", "--rm", "--name", PROBES[0]]
            .map(str::to_owned)
            .to_vec();
        wanted.extend(LABELS.map(str::to_owned));
        wanted.extend(
            [
                "--network",
                "none",
                "--cgroup-parent",
                SLICE,
                "--entrypoint",
                "sleep",
                IMAGE,
                "60",
            ]
            .map(str::to_owned),
        );
        assert_eq!(fake.calls().first(), Some(&wanted));
    }

    #[test]
    fn reads_no_landing_from_an_inspect_that_names_no_probe_it_can_read() {
        for answer in [
            "4343 8308b241d5e554f9\n",
            "4343 8308B241D5E554F9F53CB7D564AC0D4005E37119F15C6CB6BBD630EA6D859DED\n",
            "4343 8308b241d5e554f9f53cb7d564ac0d4005e37119f15c6cb6bbd630ea6d859dez\n",
            "1 8308b241d5e554f9f53cb7d564ac0d4005e37119f15c6cb6bbd630ea6d859ded\n",
            "0 8308b241d5e554f9f53cb7d564ac0d4005e37119f15c6cb6bbd630ea6d859ded\n",
            "8308b241d5e554f9f53cb7d564ac0d4005e37119f15c6cb6bbd630ea6d859ded\n",
        ] {
            // The cgroup names the probe's id in its own case, so a looser check would match it.
            let cgroup = format!(
                "{}/libpod-{}.scope",
                user_slice(),
                answer.trim().rsplit(' ').next().unwrap_or("")
            );
            let fake = Fake::new(inspected(answer)).lands(&cgroup, Some(1 << 34));
            assert_eq!(
                placed(&fake),
                Placement::Outside("a probe container's cgroup couldn't be read".to_owned()),
                "{answer}"
            );
        }
        let fake = Fake::new(inspected(PID_AND_ID)).lands(&in_user_slice(), Some(1 << 34));
        assert_eq!(placed(&fake), Placement::InSlice);
    }

    #[test]
    fn keeps_out_of_a_slice_whose_name_only_begins_with_the_shared_ones() {
        let cgroup = format!("{}-not/libpod-{PROBE_ID}.scope", user_slice());
        let fake = Fake::new(inspected(PID_AND_ID)).lands(&cgroup, Some(1 << 34));
        assert!(matches!(placed(&fake), Placement::Outside(why) if why.contains("lands in")));
    }
}
