//! The legs CI's Linux job runs the Rust tests in, each the tests of whole crates: xtask runs a
//! leg's, and the standards check that a workflow runs every leg once.

/// A leg of `test-all` in CI's Linux job: the crates whose tests it runs. Every leg builds each
/// binary of the workspace first, so a test that runs another crate's binary finds it in any leg.
#[derive(Debug, PartialEq, Eq)]
pub struct Leg {
    pub name: &'static str,
    pub crates: &'static [&'static str],
}

/// The legs, which between them hold each crate of the workspace once, dealt by the time their
/// tests take. xtask's `gate test-all --leg` runs none while a crate is in no leg or in two, so a
/// new crate's tests can't go unrun.
pub const LEGS: [Leg; 3] = [
    Leg {
        name: "falsify",
        crates: &[
            "bazhen-falsify",
            "bazhen-protocol",
            "bazhen-standards",
            "bazhen-store",
        ],
    },
    Leg {
        name: "xtask",
        crates: &[
            "bazhen-xtask",
            "bazhen-capped",
            "bazhen-holder",
            "bazhen-stand-in-daemon",
            "bazhen-test-real",
            "bazhen-soak",
            "bazhen-testkit",
        ],
    },
    Leg {
        name: "daemon",
        crates: &[
            "bazhen-daemon",
            "bazhen",
            "bazhen-hook",
            "bazhen-holder-engine",
            "bazhen-host-guard",
            "bazhen-runtime-holder",
            "bazhen-test-signal",
            "bazhen-client",
            "bazhen-core",
            "bazhen-fs-trust",
            "bazhen-harness",
            "bazhen-holder-proto",
            "bazhen-json",
            "bazhen-peer",
            "bazhen-pid",
            "bazhen-rails",
            "bazhen-tools",
        ],
    },
];

/// What keeps `legs` from holding each of `members`, the workspace's crates, once: a crate in no
/// leg, in two, or in a leg but not the workspace.
#[must_use]
pub fn failures(legs: &[Leg], members: &[String]) -> Vec<String> {
    let held = |crate_: &str| {
        legs.iter()
            .filter(|leg| leg.crates.contains(&crate_))
            .count()
    };
    let mut failures: Vec<String> = members
        .iter()
        .filter_map(|member| match held(member) {
            1 => None,
            0 => Some(format!(
                "{member} is in no leg of test-all: add it to one in LEGS, \
                 crates/bazhen-xtask/src/gate.rs, or CI runs none of its tests"
            )),
            n => Some(format!(
                "{member} is in {n} legs of test-all: CI would run its tests {n} times"
            )),
        })
        .collect();
    failures.extend(
        legs.iter()
            .flat_map(|leg| leg.crates.iter())
            .filter(|crate_| !members.iter().any(|m| m == *crate_))
            .map(|crate_| format!("{crate_} is in a leg of test-all but not in the workspace")),
    );
    failures
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_legs_that_leave_a_crate_out_hold_one_twice_or_hold_one_the_workspace_lacks() {
        let legs = [
            Leg {
                name: "one",
                crates: &["a", "b"],
            },
            Leg {
                name: "two",
                crates: &["b", "gone"],
            },
        ];
        let members = ["a", "b", "new"].map(str::to_owned);
        let failures = failures(&legs, &members);
        assert_eq!(failures.len(), 3, "{failures:?}");
        assert!(failures[0].starts_with("b is in 2 legs"), "{failures:?}");
        assert!(failures[1].starts_with("new is in no leg"), "{failures:?}");
        assert!(failures[2].starts_with("gone is in a leg"), "{failures:?}");
    }
}
