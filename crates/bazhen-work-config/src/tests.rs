use std::path::{Path, PathBuf};
use std::sync::Arc;

use bazhen_core::role_file::FILE_MAX;
use bazhen_protocol::names::Role;
use bazhen_protocol::roles::RoleProblem;

use crate::test_log::logged;
use crate::{Config, Snapshot};

/// A folder of the test's own, removed when the test ends, whether or not it passed.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("bz-work-config-{name}-{}-{n}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // A folder left in the temp dir costs nothing a test would see.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn keys(now: &Snapshot) -> Vec<&str> {
    now.book().roles().iter().map(|r| r.key.as_str()).collect()
}

fn problem(file: &str, problem: &str) -> RoleProblem {
    RoleProblem {
        file: file.to_owned(),
        problem: problem.to_owned(),
    }
}

fn role(key: &str) -> Role {
    Role::parse(key).unwrap()
}

#[test]
fn reads_the_user_s_files_again_once_one_changes_and_names_each_problem_from_the_config_folder() {
    let config = TempDir::new("reread");
    config.write(
        "roles/tester.md",
        "---\ntitle: Tester\ngrants: [worker]\n---\nTest it.\n",
    );
    config.write("roles/Bad.md", "---\ntitle: B\n---\nx\n");
    config.write("roles/.hidden.md", "not read");
    config.write("roles/notes.txt", "not read");
    let read = Config::new(Some(config.path().to_owned()));
    let first = read.current();
    assert_eq!(
        keys(&first),
        ["coordinator", "lead", "worker", "reviewer", "tester"]
    );
    assert_eq!(
        first.problems(),
        [problem(
            "roles/Bad.md",
            "a role file is named <role>.md, the role lowercase letters, digits or -"
        )]
    );
    assert!(
        Arc::ptr_eq(&first, &read.current()),
        "read again with nothing changed"
    );
    config.write("roles/Bad.md", "---\ntitle: Bad\n---\nchanged\n");
    let second = read.current();
    assert!(!Arc::ptr_eq(&first, &second), "not read again on a change");
}

#[test]
fn reads_no_user_files_from_a_folder_that_isn_t_there_and_refuses_what_isn_t_a_file() {
    let config = TempDir::new("absent");
    let read = Config::new(Some(config.path().to_owned()));
    assert_eq!(keys(&read.current()).len(), 4);
    std::fs::create_dir_all(config.path().join("roles/lead.md")).unwrap();
    config.write("roles/big.md", &"x".repeat(FILE_MAX + 1));
    assert_eq!(
        read.current().problems(),
        [
            problem(
                "roles/big.md",
                &format!("it is over {FILE_MAX} bytes, longer than a role file is")
            ),
            problem("roles/lead.md", "it isn't a regular file"),
        ]
    );
}

#[test]
fn keeps_a_role_file_s_last_good_copy_once_it_stops_parsing_or_resolving() {
    let config = TempDir::new("last-good");
    config.write(
        "roles/tester.md",
        "---\ntitle: Tester\ngrants: [worker]\n---\nTest it.\n",
    );
    let read = Config::new(Some(config.path().to_owned()));
    assert_eq!(
        read.current().book().get(&role("tester")).unwrap().prompt,
        "Test it."
    );
    config.write(
        "roles/tester.md",
        "---\ntitle: Tester\nshout: yes\n---\nTest it now.\n",
    );
    let unparsed = read.current();
    assert_eq!(
        (
            unparsed
                .book()
                .get(&role("tester"))
                .map(|r| r.prompt.as_str()),
            unparsed.problems()
        ),
        (
            Some("Test it."),
            &[problem(
                "roles/tester.md",
                "front matter Unrecognized key: \"shout\"; the copy read before stands"
            )][..]
        )
    );
    config.write(
        "roles/tester.md",
        "---\ntitle: Tester\ngrants: [tester]\n---\nTest it again.\n",
    );
    let refused = read.current();
    assert_eq!(
        (
            refused
                .book()
                .get(&role("tester"))
                .map(|r| r.prompt.as_str()),
            refused.problems()
        ),
        (
            Some("Test it."),
            &[problem(
                "roles/tester.md",
                "a tester can't grant its own role; the copy read before stands"
            )][..]
        )
    );
}

#[test]
fn skips_a_role_file_that_never_parsed_leaving_bazhen_s_own_role_of_its_key() {
    let config = TempDir::new("never-good");
    config.write(
        "roles/lead.md",
        "---\ntitle: Lead\ngrants: [nobody]\n---\nLead it.\n",
    );
    let now = Config::new(Some(config.path().to_owned())).current();
    assert_eq!(
        (
            now.book().get(&role("lead")).map(|r| r.title.as_str()),
            now.book()
                .get(&role("lead"))
                .is_some_and(|r| r.prompt != "Lead it."),
            now.problems()
        ),
        (
            Some("Lead"),
            true,
            &[problem(
                "roles/lead.md",
                "grants nobody, which no role defines"
            )][..]
        )
    );
}

#[test]
fn composes_from_the_user_s_prompt_files_in_place_of_bazhen_s_own() {
    let config = TempDir::new("prompts");
    config.write("prompts/fleet.md", "You are in a fleet.\n");
    config.write(
        "prompts/role.md",
        "{{fleet}}\n\nRole {{title}}:\n{{prompt}}\n",
    );
    let now = Config::new(Some(config.path().to_owned())).current();
    let worker = now.book().get(&role("worker")).unwrap().clone();
    assert_eq!(
        (
            now.launch_prompt(None),
            now.launch_prompt(Some(&role("worker"))),
            now.launch_prompt(Some(&role("gone"))),
        ),
        (
            "You are in a fleet.".to_owned(),
            format!("You are in a fleet.\n\nRole Worker:\n{}", worker.prompt),
            "You are in a fleet.".to_owned(),
        )
    );
}

#[test]
fn names_a_prompt_placeholder_it_doesn_t_take_and_keeps_the_last_good_or_bazhen_s_own() {
    let config = TempDir::new("bad-prompt");
    config.write("prompts/role-mail.md", "Task {{task}}: {{fleet}}\n");
    config.write("prompts/greeting.md", "Hello\n");
    let read = Config::new(Some(config.path().to_owned()));
    let first = read.current();
    let worker = first.book().get(&role("worker")).unwrap().clone();
    assert_eq!(
        first.problems(),
        [
            problem(
                "prompts/role-mail.md",
                "{{fleet}} isn't a placeholder it takes; it takes {{task}}, {{title}} and \
                 {{prompt}}; Bazhen's own stands"
            ),
            problem(
                "prompts/greeting.md",
                "Bazhen has no prompt named greeting; it has fleet, role, role-mail"
            ),
        ]
    );
    assert!(
        first
            .role_mail("t1", &worker)
            .starts_with("## Your role on task t1: Worker")
    );
    config.write(
        "prompts/role-mail.md",
        "Now {{task}} {{title}} {{prompt}}\n",
    );
    assert_eq!(
        read.current().role_mail("t1", &worker),
        format!("Now t1 Worker {}", worker.prompt)
    );
    config.write("prompts/role-mail.md", "Broken {{ again\n");
    let kept = read.current();
    assert_eq!(
        (kept.role_mail("t1", &worker), &kept.problems()[0].problem),
        (
            format!("Now t1 Worker {}", worker.prompt),
            &"it has a {{ that doesn't start a placeholder: a name of lowercase letters or -, \
              then }}; the copy read before stands"
                .to_owned()
        )
    );
}

#[test]
fn takes_a_prompt_that_leaves_out_a_placeholder_and_says_so_as_a_notice() {
    let config = TempDir::new("omits");
    config.write("prompts/role.md", "{{fleet}}\n\nYou are a {{title}}.\n");
    let now = Config::new(Some(config.path().to_owned())).current();
    assert_eq!(
        (
            now.problems(),
            now.notices(),
            now.launch_prompt(Some(&role("lead")))
                .ends_with("You are a Lead.")
        ),
        (
            &[][..],
            &[problem(
                "prompts/role.md",
                "it leaves out {{prompt}}, which Bazhen's own fills in; it is used as written"
            )][..],
            true
        )
    );
}

#[test]
fn logs_a_bad_file_by_its_name_and_kind_never_by_words_from_it() {
    let config = TempDir::new("log");
    config.write(
        "roles/keyed.md",
        "---\ntitle: Keyed\nzzleakkey: 1\n---\nx\n",
    );
    config.write("roles/quoted.md", "---\ntitle: [\"zzleakquoted\"\n---\nx\n");
    config.write("prompts/role.md", "{{zzleakplaceholder}}\n");
    let (now, log) = logged(|| Config::new(Some(config.path().to_owned())).current());
    let told: String = now.problems().iter().map(|p| p.problem.clone()).collect();
    assert!(
        ["zzleakkey", "zzleakplaceholder"]
            .iter()
            .all(|word| told.contains(word)),
        "the human is told: {told}"
    );
    assert!(!log.contains("zzleak"), "{log}");
    for (file, kind) in [
        ("roles/keyed.md", "role"),
        ("roles/quoted.md", "role"),
        ("prompts/role.md", "template"),
    ] {
        assert!(
            log.lines()
                .any(|line| line.contains(&format!("file={file}"))
                    && line.contains(&format!("kind=\"{kind}\""))),
            "{file} {kind}: {log}"
        );
    }
}
