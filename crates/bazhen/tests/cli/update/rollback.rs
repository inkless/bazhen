//! `bazhen rollback`, in the scene of an update that 0.2.0 came by.

use bazhen::bazhen_protocol::shells;

use super::*;
use crate::support::fixtures::shell;

const LOGS: &str = "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c71";
const OTHER: &str = "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c72";
const WAS_LEFT: &str = "To have 0.2.0 again: bazhen update\n";
#[cfg(target_os = "linux")]
const WAS_LEFT_WITH_ALL: &str = "To have 0.2.0 again, without what was recorded since: bazhen update\nWith \
     that: bazhen docs upgrades\n";
#[cfg(target_os = "linux")]
const STAYS_SO: &str = "What you revoked, stopped or switched off since stays so. The newer database is kept \
     beside the older.\n";

/// Bazhen 0.2.0 runs, and 0.1.0 was before it.
fn updated() -> Res<Updating> {
    updated_by(Updating::new()?, STAND_IN)
}

/// The same with `script` for the daemon's programs.
fn updated_by(it: Updating, script: &str) -> Res<Updating> {
    let install = Install::begin(&it.places)?;
    let with = it.scene.root.join("with");
    fs::write(with.join("bazhen-daemon"), script)?;
    install.put(&with, "0.1.0")?;
    fs::write(it.of("0.2.0").join("bazhen-daemon"), script)?;
    install.turn("0.2.0")?;
    drop(install);
    it.has("0.1.0", "fits", &fits(&json!({ "version": "0.1.0" })))?;
    it.has("0.1.0", "start", "bazhen is running at a page\n")?;
    it.has("0.1.0", "put-back", r#"{"aside": null}"#)?;
    answers(&it.scene.daemon, "0.2.0");
    Ok(it)
}

/// The same after 0.2.0 changed the database: since the copy a task was made and `opened` was opened.
struct Changed {
    it: Updating,
    copy: PathBuf,
    second: PathBuf,
    #[cfg(target_os = "linux")]
    untouched: PathBuf,
}

fn since(opened: &[Value]) -> String {
    since_with(&[("T-12", "A title")], 0, opened)
}

fn since_with(tasks: &[(&str, &str)], messages: u32, opened: &[Value]) -> String {
    let task = |(id, title): &(&str, &str)| json!({ "id": id, "title": title });
    json!({
        "tasks": tasks.iter().map(task).collect::<Vec<_>>(),
        "core": { "agents": 1, "messages": messages, "devices": 2, "opened": opened },
    })
    .to_string()
}

fn logs() -> Value {
    json!({ "id": LOGS, "agent": null, "name": "logs", "pid": "4712" })
}

fn changed(opened: &[Value]) -> Res<Changed> {
    let it = Updating::new()?;
    let data = it.scene.home.join("data");
    fs::create_dir_all(&data)?;
    let copy = data.join("bazhen-before-upgrade-20270214T091200000Z.db");
    let [second, untouched] =
        ["bazhen-tried-1-2.db", "bazhen-untouched-1.db"].map(|name| data.join(name));
    // It says something else the nth time where there is a file for that, and makes the second copy,
    // which leaves no room for what it carries.
    let script = STAND_IN.replace(
        "[ -f \"$1\" ] && cat",
        &format!(
            "[ \"$1\" = try-carry ] && : > '{0}'\n\
             [ \"$1\" = carry ] && [ -e '{0}' ] && {{ echo 'no room' >&2; exit 1; }}\n\
             said=\"$1.$(grep -c \"^$1 \" calls)\"\n\
             [ -f \"$said\" ] && {{ cat \"$said\"; exit 0; }}\n\
             [ -f \"$1\" ] && cat",
            second.display()
        ),
    );
    let it = updated_by(
        it,
        &script.replace(
            "exit 9\n",
            "exit 9\n[ -z \"$2\" ] || echo \"$1 $2\" >> given\n",
        ),
    )?;
    fs::write(&untouched, "a copy")?;
    let too_new = json!({ "version": "0.1.0", "database": "tooNew", "copy": copy });
    it.has("0.1.0", "fits", &fits(&too_new))?;
    it.has("0.1.0", "put-back", r#"{"aside": "/data/aside.db"}"#)?;
    it.has("0.2.0", "since", &since(opened))?;
    it.has(
        "0.2.0",
        "try-carry",
        &json!({ "second": second }).to_string(),
    )?;
    it.has(
        "0.2.0",
        "carry",
        &json!({ "untouched": untouched }).to_string(),
    )?;
    let shells = [LOGS, OTHER].map(|id| shell(id, json!({ "generation": 1 })));
    it.scene
        .daemon
        .answer::<agents::StateSnapshot>("GET /v1/state", snapshot(json!({ "shells": shells })))?;
    for id in [LOGS, OTHER] {
        it.scene.daemon.answer::<shells::ShellCommandResponse>(
            &close(id),
            json!({ "terminalId": id, "eventIds": [5] }),
        )?;
    }
    Ok(Changed {
        it,
        copy,
        second,
        #[cfg(target_os = "linux")]
        untouched,
    })
}

#[cfg(target_os = "linux")]
fn writer(id: &str) -> Value {
    json!({ "id": id, "agent": AGENT, "name": "writer", "pid": "4711" })
}

#[cfg(target_os = "linux")]
fn names(folder: &Path) -> Res<Vec<String>> {
    let entries = fs::read_dir(folder)?;
    let names = entries.map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()));
    let mut names = names.collect::<Res<Vec<_>>>()?;
    names.sort();
    Ok(names)
}

fn close(id: &str) -> String {
    format!("POST /v1/shells/{id}/close")
}

impl Changed {
    /// Runs it at a terminal until it asks `question`.
    #[cfg(target_os = "linux")]
    fn asks(&self, question: &str) -> Res<Running> {
        let cli = self.it.places.in_use("bazhen");
        let env = self.it.env(&[]);
        let run = self
            .it
            .scene
            .start_of_at_terminal(&cli, &["rollback"], &env)?;
        run.printed(question)?;
        Ok(run)
    }

    /// What the second process and those before it were told to do of 0.2.0, but for looks at the config.
    fn told(&self) -> Vec<String> {
        let calls = self.it.calls("0.2.0").into_iter();
        calls.filter(|call| call != "check").collect()
    }

    /// Has nothing be open that was opened since, once the second process closed it and after the stop.
    #[cfg(target_os = "linux")]
    fn is_closed_by_the_second(&self) -> Res<()> {
        for nth in [4, 5] {
            self.it.has("0.2.0", &format!("since.{nth}"), &since(&[]))?;
        }
        Ok(())
    }

    fn closed(&self, id: &str) -> usize {
        self.it.scene.daemon.calls(&close(id)).len()
    }

    /// The version in use, and that it wasn't stopped.
    fn runs_on(&self) {
        assert_eq!(self.it.scene.daemon.calls(STOP).len(), 0);
        let (in_use, before, _) = self.it.stands();
        assert_eq!(
            (in_use.as_deref(), before.as_deref()),
            (Some("0.2.0"), Some("0.1.0"))
        );
        let calls = self.it.calls("0.1.0");
        assert!(
            calls.iter().all(|call| call == "check" || call == "fits"),
            "{calls:?}"
        );
    }
}

fn has(said: &str, part: &str) {
    let said = said.replace('\r', "");
    assert!(said.contains(part), "{part}\nisn't in\n{said}");
}

#[test]
fn starts_the_version_before_and_then_there_is_none_before_that() -> Res<()> {
    let mut it = updated()?;
    let cli = it.places.in_use("bazhen");
    let mut run = it
        .scene
        .start_of(&cli, &["rollback", "--yes"], &it.env(&[]))?;
    it.is_stopped(&mut run)?;
    it.runs(&mut run, "0.1.0")?;
    assert_eq!(
        run.ended()?,
        done(&format!(
            "This goes back from 0.2.0 to 0.1.0. Nothing is lost.\n{ITSELF}Bazhen 0.1.0 runs, at {PAGE}. \
             Nothing was lost.\n{WAS_LEFT}"
        ))
    );
    let went_back = (Some("0.1.0".to_owned()), None, Some(Ended::WentBack));
    assert_eq!(it.stands(), went_back);
    let calls = ["check", "fits", "fits", "put-back", "start"];
    assert_eq!(it.calls("0.1.0"), calls);
    let status = it.run(&["status"])?.stdout;
    let line = "\nwent back from: 0.2.0. To have it again: bazhen update\n";
    assert!(status.contains(line), "{status}");
    let cli = it.places.in_use("bazhen");
    let status = it.run_of(&cli, &["status"], &[("BAZHEN_AGENT_ID", AGENT)])?;
    let line = "\nwent back from: 0.2.0. Only the person can have it again: ask them.\n";
    has(&status.stdout, line);
    it.scene.daemon.takes(None)?;
    it.started(&it.places.in_use("bazhen-daemon"));
    assert_eq!(
        it.run(&["rollback", "--yes"])?,
        failed(&format!(
            "There is no version before 0.1.0 here. {WAS_LEFT}"
        ))
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn says_what_is_lost_and_closes_what_was_opened_since_before_it_goes_back() -> Res<()> {
    let mut old = changed(&[logs()])?;
    // Agents write on while the question waits.
    let wrote = since_with(&[("T-12", "A title")], 5, &[logs()]);
    old.it.has("0.2.0", "since.2", &wrote)?;
    old.is_closed_by_the_second()?;
    let data = old.it.scene.home.join("data");
    let before = names(&data)?;
    // What ways back that were cut short left, and what an earlier one set aside.
    for left in [
        "untouched-0.db",
        "tried-0-1.db",
        "tried-0-1.db-journal",
        "carrying.db",
        "set-aside-0.db",
    ] {
        fs::write(data.join(format!("bazhen-{left}")), "")?;
    }
    let mut run = old.asks("Close these and go back? [y/N] ")?;
    assert_eq!(old.closed(LOGS), 0);
    run.feed("y\n")?;
    old.it.is_stopped(&mut run)?;
    assert_eq!((old.closed(LOGS), old.closed(OTHER)), (1, 0));
    old.it.runs(&mut run, "0.1.0")?;
    let ran = run.ended()?;
    has(
        &ran.stdout,
        "This goes back from 0.2.0 to 0.1.0, with the database as it was on 2027-02-14 at ",
    );
    has(
        &ran.stdout,
        &format!(
            "What Bazhen recorded since is lost:\n  1 task: T-12 \"A title\". What is in the notebook \
             stays\n  1 agent, 2 paired devices\n  every change since to older tasks, to names and in \
             Settings\nThese were opened or restarted since, and are closed first, with what runs in \
             them:\n  the shell \"logs\"\n{STAYS_SO}"
        ),
    );
    has(
        &ran.stdout,
        &format!(
            "Bazhen 0.1.0 runs, at {PAGE}. The newer database is /data/aside.db\n{WAS_LEFT_WITH_ALL}"
        ),
    );
    assert_eq!(ran.code, 0);
    let looks = [
        "since",
        "try-carry",
        "since",
        "since",
        "since",
        "since",
        "carry",
    ];
    assert_eq!(old.told(), looks);
    let given = |version: &str| fs::read_to_string(old.it.of(version).join("given"));
    has(
        &given("0.2.0")?,
        &format!("\ncarry {}\n", old.copy.display()),
    );
    has(
        &given("0.1.0")?,
        &format!("put-back {}\n", old.copy.display()),
    );
    let kept = before
        .into_iter()
        .filter(|name| *name != "bazhen-untouched-1.db");
    let mut kept: Vec<_> = kept.chain(["bazhen-set-aside-0.db".to_owned()]).collect();
    kept.sort();
    assert_eq!(names(&data)?, kept, "0.1.0 runs without the others");
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn an_empty_line_is_a_no_and_leaves_no_second_copy() -> Res<()> {
    let old = changed(&[])?;
    let mut run = old.asks("Go back? [y/N] ")?;
    assert_eq!(old.told(), ["since", "try-carry"]);
    assert!(!old.second.exists(), "it stays where the terminal closes");
    run.feed("\n")?;
    let ran = run.ended()?;
    has(&ran.stdout, "Nothing was changed.");
    assert_eq!(ran.code, 0);
    old.runs_on();
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn asks_again_where_more_would_go_than_it_said_as_the_question_waited() -> Res<()> {
    let old = changed(&[logs()])?;
    let other = json!({ "id": OTHER, "agent": null, "name": null, "pid": null });
    old.it.has("0.2.0", "since.2", &since(&[logs(), other]))?;
    let mut run = old.asks("Close these and go back? [y/N] ")?;
    run.feed("y\n")?;
    run.printed(&format!("the shell {OTHER}"))?;
    run.printed("Close these and go back? [y/N] ")?;
    run.feed("n\n")?;
    has(&run.ended()?.stdout, "Meanwhile something changed here.");
    assert_eq!(old.closed(LOGS), 0);
    old.runs_on();

    // Or a task was made that it hadn't named.
    let old = changed(&[])?;
    let made = since_with(&[("T-12", "A title"), ("T-13", "A second")], 0, &[]);
    old.it.has("0.2.0", "since.2", &made)?;
    let mut run = old.asks("Go back? [y/N] ")?;
    run.feed("y\n")?;
    run.printed("2 tasks: T-12 \"A title\", T-13 \"A second\"")?;
    run.printed("Go back? [y/N] ")?;
    run.feed("n\n")?;
    run.ended()?;
    old.runs_on();
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn closes_nothing_a_person_wasnt_shown_and_stops_nothing_where_one_stays_open() -> Res<()> {
    let old = changed(&[logs()])?;
    let other = json!({ "id": OTHER, "agent": null, "name": "new", "pid": null });
    old.it.has("0.2.0", "since.3", &since(&[logs(), other]))?;
    let mut run = old.asks("Close these and go back? [y/N] ")?;
    run.feed("y\n")?;
    let on = "Nothing was changed; 0.2.0 runs on.";
    let ran = run.ended()?;
    has(
        &(ran.stdout + &ran.stderr),
        &format!("Meanwhile the shell \"new\" was opened.\n{on}"),
    );
    assert_eq!((old.closed(LOGS), ran.code), (0, 1));
    old.runs_on();

    let old = changed(&[logs()])?;
    old.it.scene.daemon.raw(
        &close(LOGS),
        409,
        r#"{"error":{"code":"conflict","message":"it holds on"}}"#,
    );
    let mut run = old.asks("Close these and go back? [y/N] ")?;
    run.feed("y\n")?;
    let ran = run.ended()?;
    let said = ran.stdout + &ran.stderr;
    has(&said, "the shell \"logs\" couldn't be closed: ");
    has(&said, on);
    old.runs_on();
    assert_eq!(old.it.stands(), stand("0.2.0", "0.1.0", None));
    assert!(!old.second.exists());
    Ok(())
}

#[test]
fn does_nothing_where_bazhen_was_started_or_ended_while_the_question_waited() -> Res<()> {
    let mut old = changed(&[logs()])?;
    let copy = old.copy.display().to_string();
    let meanwhile = failed("Bazhen was started or ended meanwhile.\nNothing was changed.\n");
    let on = ["rollback", "run", "0.1.0", &copy];
    assert_eq!(old.it.run(&on)?, meanwhile, "it runs");
    old.it.scene.daemon.stop();
    let closing = [&on[..], &[LOGS]].concat();
    assert_eq!(old.it.run(&closing)?, meanwhile, "it doesn't");
    assert_eq!((old.closed(LOGS), old.told().len()), (0, 0));
    old.runs_on();
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn starts_the_newer_one_again_where_what_was_taken_away_cant_be_carried_after_the_stop() -> Res<()>
{
    let mut old = changed(&[logs()])?;
    old.is_closed_by_the_second()?;
    old.it.has("0.2.0", "fail-carry", "the disk is full\n")?;
    let mut run = old.asks("Close these and go back? [y/N] ")?;
    run.feed("y\n")?;
    old.it.is_stopped(&mut run)?;
    old.it.runs(&mut run, "0.2.0")?;
    let ran = run.ended()?;
    has(
        &(ran.stdout + &ran.stderr),
        "the disk is full\nClosed already: the shell \"logs\". Nothing else was lost; 0.2.0 runs again.",
    );
    assert_eq!(ran.code, 1);
    assert_eq!(old.it.stands(), stand("0.2.0", "0.1.0", None));
    assert!(!old.it.calls("0.1.0").contains(&"put-back".to_owned()));
    Ok(())
}

/// An agent works until the stop, as one that is woken by the closing of another.
#[cfg(target_os = "linux")]
#[test]
fn starts_the_newer_one_again_where_another_was_opened_before_it_was_stopped() -> Res<()> {
    let mut old = changed(&[logs()])?;
    old.is_closed_by_the_second()?;
    old.it.has("0.2.0", "since.5", &since(&[writer(OTHER)]))?;
    let mut run = old.asks("Close these and go back? [y/N] ")?;
    run.feed("y\n")?;
    old.it.is_stopped(&mut run)?;
    old.it.runs(&mut run, "0.2.0")?;
    let ran = run.ended()?;
    has(
        &(ran.stdout + &ran.stderr),
        "Meanwhile @writer was opened.\nClosed already: the shell \"logs\". Nothing else was lost; 0.2.0 \
         runs again.",
    );
    assert_eq!(ran.code, 1);
    assert_eq!(old.it.stands(), stand("0.2.0", "0.1.0", None));
    assert!(!old.told().contains(&"carry".to_owned()));
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn names_a_task_that_was_made_before_it_was_stopped_as_lost_too() -> Res<()> {
    let mut old = changed(&[])?;
    let made = since_with(&[("T-12", "A title"), ("T-13", "A second")], 0, &[]);
    old.it.has("0.2.0", "since.5", &made)?;
    let mut run = old.asks("Go back? [y/N] ")?;
    run.feed("y\n")?;
    old.it.is_stopped(&mut run)?;
    old.it.runs(&mut run, "0.1.0")?;
    has(
        &run.ended()?.stdout,
        &format!(
            "The newer database is /data/aside.db\nMade meanwhile, so lost too, and still in the newer \
             database: T-13 \"A second\"\n{WAS_LEFT_WITH_ALL}"
        ),
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn says_what_becomes_of_each_where_no_bazhen_runs_to_close_it() -> Res<()> {
    let mut old = changed(&[logs(), writer(OTHER)])?;
    old.it.scene.daemon.stop();
    let mut run = old.asks("Go back all the same? [y/N] ")?;
    run.feed("y\n")?;
    old.it.runs(&mut run, "0.1.0")?;
    let ran = run.ended()?;
    has(
        &ran.stdout,
        &format!(
            "These were opened or restarted since, and Bazhen isn't running to close them.\n0.1.0 ends \
             these as it starts, with what runs in them:\n  @writer (pid 4711)\nThese run on where 0.1.0 \
             can't see them:\n  the shell \"logs\" (pid 4712)\nIf 0.2.0 still starts, do that first: \
             bazhen start\n{STAYS_SO}"
        ),
    );
    has(&ran.stdout, "Bazhen 0.1.0 runs, at ");
    assert_eq!(old.it.stands().0.as_deref(), Some("0.1.0"));
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn names_the_untouched_copy_only_where_the_older_one_doesnt_start() -> Res<()> {
    let mut old = changed(&[logs()])?;
    old.is_closed_by_the_second()?;
    old.it.has("0.1.0", "fail-start", "it has no legs\n")?;
    // With the copy in its place.
    old.it
        .has("0.1.0", "fits.3", &fits(&json!({ "version": "0.1.0" })))?;
    let mut run = old.asks("Close these and go back? [y/N] ")?;
    run.feed("y\n")?;
    old.it.is_stopped(&mut run)?;
    let ran = run.ended()?;
    has(
        &(ran.stdout + &ran.stderr),
        &format!(
            "it has no legs\n0.2.0 was left, and 0.1.0 didn't start. The newer database is \
             /data/aside.db\nClosed already: the shell \"logs\". Bazhen isn't running. Agents and shells \
             run on. bazhen start tries again.\n{WAS_LEFT_WITH_ALL}The copy as it was is {}. A device you revoked since still gets in with \
             that.\n",
            old.untouched.display()
        ),
    );
    assert!(old.untouched.exists());
    Ok(())
}

#[test]
fn finishes_one_that_was_cut_short_as_a_wish_and_not_as_a_failure() -> Res<()> {
    let (mut it, copy) = cut_short_on_the_way_back(true)?;
    let data = it.scene.home.join("data");
    fs::create_dir_all(&data)?;
    let untouched = data.join("bazhen-untouched-1.db");
    fs::write(&untouched, "a copy")?;
    let last = Update {
        from: "0.1.0".to_owned(),
        to: "0.2.0".to_owned(),
        ended: Ended::GoesBack,
        copy: Some(copy),
        answered: true,
        asked: true,
        untouched: Some(untouched.display().to_string()),
    };
    Install::begin(&it.places)?.note(Some(&last))?;
    it.has("0.1.0", "put-back", r#"{"aside": "/data/aside.db"}"#)?;
    has(
        &it.run(&["status"])?.stderr,
        "The way back from 0.2.0 to 0.1.0 was cut short. To finish it: bazhen rollback\n",
    );
    let cli = it.places.in_use("bazhen");
    let mut run = it
        .scene
        .start_of(&cli, &["rollback", "--yes"], &it.env(&[]))?;
    it.runs(&mut run, "0.1.0")?;
    assert_eq!(
        run.ended()?,
        done(&format!(
            "The way back from 0.2.0 to 0.1.0 was cut short.\nBazhen 0.1.0 runs, at {PAGE}. The newer \
             database is /data/aside.db\nTo have 0.2.0 again, without what was recorded since: bazhen \
             update\nWith that: bazhen docs upgrades\n"
        ))
    );
    assert!(!untouched.exists());
    Ok(())
}

#[test]
fn stops_nothing_where_it_cant_go_back_or_isnt_asked_by_who_may() -> Res<()> {
    let old = changed(&[logs()])?;
    let refused = |more: &[(&str, &str)], why: &str| -> Res<()> {
        let cli = old.it.places.in_use("bazhen");
        let ran = old.it.run_of(&cli, &["rollback", "--yes"], more)?;
        assert_eq!(ran.code, 1, "{ran:?}");
        has(&ran.stderr, why);
        assert!(!old.second.exists(), "{why}");
        old.runs_on();
        Ok(())
    };
    let on = "Nothing was changed; 0.2.0 runs on.\n";
    refused(
        &[],
        &format!(
            "Going back to 0.1.0 loses what Bazhen recorded since the update. --yes doesn't answer that. {on}"
        ),
    )?;
    let too_new = json!({ "version": "0.1.0", "database": "tooNew" });
    old.it.has("0.1.0", "fits", &fits(&too_new))?;
    refused(
        &[],
        &format!("there is no copy from before that 0.1.0 can open. {on}"),
    )?;
    old.it.has(
        "0.1.0",
        "fits",
        &fits(&json!({ "version": "0.1.0", "holder": ["2.0"] })),
    )?;
    refused(
        &[],
        "0.1.0 can't go on with these terminals. Close them first:\n  term_1\n",
    )?;
    old.it
        .has("0.1.0", "fail-check", "config.toml: no such key\n")?;
    refused(
        &[],
        "0.1.0 can't start with that. Nothing was changed; 0.2.0 runs on.\n",
    )?;
    let may = old.it.run_of(
        &old.it.places.in_use("bazhen"),
        &["rollback", "--yes"],
        &[("BAZHEN_AGENT_ID", AGENT)],
    )?;
    has(&may.stderr, "Only the person can do that: ask them.");
    let asks = old.it.run(&["rollback"])?;
    has(&asks.stderr, "there is no terminal to ask in");
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn isnt_asked_in_a_shell_it_would_close_nor_where_it_couldnt_carry() -> Res<()> {
    let ended = |old: &Changed, more: &[(&str, &str)]| -> Res<String> {
        let cli = old.it.places.in_use("bazhen");
        let env = old.it.env(more);
        let mut run = old
            .it
            .scene
            .start_of_at_terminal(&cli, &["rollback"], &env)?;
        let ran = run.ended()?;
        assert_eq!((ran.code, old.second.exists()), (1, false));
        old.runs_on();
        Ok(ran.stdout + &ran.stderr)
    };
    let old = changed(&[logs()])?;
    let said = ended(&old, &[("BAZHEN_TERMINAL_ID", LOGS)])?;
    has(
        &said,
        "This shell was opened since the update, and would be closed.",
    );
    old.it
        .has("0.2.0", "fail-try-carry", "it can't be carried\n")?;
    has(
        &ended(&old, &[])?,
        "it can't be carried Nothing was changed; 0.2.0 runs on.",
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn stops_nothing_where_the_database_or_a_terminal_isnt_as_it_was_before_the_yes() -> Res<()> {
    let opens = |over: Value| -> Res<Changed> {
        let old = changed(&[])?;
        let is = fits(&json!({ "version": "0.1.0" }));
        old.it.has("0.1.0", "fits", &is)?;
        old.it.has("0.1.0", "fits.2", &fits(&over))?;
        Ok(old)
    };
    let too_new = json!({ "version": "0.1.0", "database": "tooNew" });
    let holds_another = json!({ "version": "0.1.0", "holder": ["2.0"] });
    for (now, why) in [
        (
            too_new,
            "Meanwhile the database was changed. Run bazhen rollback again. Nothing was changed; 0.2.0 runs \
             on.\n",
        ),
        (
            holds_another,
            "0.1.0 can't go on with these terminals. Close them first:\n  term_1\n",
        ),
    ] {
        let old = opens(now)?;
        let mut run = old.asks("Restart now? [Y/n] ")?;
        run.feed("y\n")?;
        let ran = run.ended()?;
        has(&(ran.stdout + &ran.stderr), why);
        assert_eq!(ran.code, 1);
        old.runs_on();
    }

    // Where it is asked about what is lost, too.
    let old = changed(&[])?;
    let other = json!({ "version": "0.1.0", "database": "tooNew", "copy": "/data/other.db" });
    old.it.has("0.1.0", "fits.2", &fits(&other))?;
    let mut run = old.asks("Go back? [y/N] ")?;
    run.feed("y\n")?;
    let ran = run.ended()?;
    has(
        &(ran.stdout + &ran.stderr),
        "Meanwhile the database was changed.",
    );
    old.runs_on();
    Ok(())
}

#[test]
fn stops_nothing_for_a_version_that_cant_open_the_database_where_no_copy_was_agreed_to() -> Res<()>
{
    let old = changed(&[])?;
    assert_eq!(
        old.it.run(&["rollback", "run", "0.1.0"])?,
        failed("0.1.0 can't open the database as it is now.\nNothing was changed.\n")
    );
    old.runs_on();
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn names_the_older_shells_beside_an_agent_it_closes_and_isnt_asked_in_one() -> Res<()> {
    let agent = "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c73";
    let old = changed(&[writer(agent), logs()])?;
    let beside = |id, name, state| {
        shell(
            id,
            json!({ "linkedAgentId": AGENT, "name": name, "state": state }),
        )
    };
    let shells = [
        beside(OTHER, "build", "running"),
        beside(LOGS, "logs", "running"),
        beside("term_0190c3b2a1d47a3b8c1d2e3f4a5b6c74", "old", "closed"),
    ];
    old.it
        .scene
        .daemon
        .answer::<agents::StateSnapshot>("GET /v1/state", snapshot(json!({ "shells": shells })))?;
    let mut run = old.asks("Close these and go back? [y/N] ")?;
    run.feed("n\n")?;
    has(
        &run.ended()?.stdout,
        "with what runs in them:\n  @writer\n    the shell \"build\" beside it\n  the shell \"logs\"\nWhat",
    );
    let cli = old.it.places.in_use("bazhen");
    let env = old.it.env(&[("BAZHEN_TERMINAL_ID", OTHER)]);
    let mut run = old
        .it
        .scene
        .start_of_at_terminal(&cli, &["rollback"], &env)?;
    let ran = run.ended()?;
    has(
        &(ran.stdout + &ran.stderr),
        "This shell is beside @writer, and would be closed with it. Run bazhen rollback in another terminal.",
    );
    assert_eq!(ran.code, 1);
    old.runs_on();
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn starts_the_newer_one_again_where_the_older_one_cant_have_its_database() -> Res<()> {
    let mut old = changed(&[logs()])?;
    old.is_closed_by_the_second()?;
    old.it
        .has("0.1.0", "fail-put-back", "it can't be moved\n")?;
    let mut run = old.asks("Close these and go back? [y/N] ")?;
    run.feed("y\n")?;
    old.it.is_stopped(&mut run)?;
    old.it.runs(&mut run, "0.2.0")?;
    let ran = run.ended()?;
    let said = ran.stdout + &ran.stderr;
    has(
        &said,
        "it can't be moved\nClosed already: the shell \"logs\". Nothing else was lost; 0.2.0 runs again.\n",
    );
    assert!(!said.contains("The copy as it was"), "{said}");
    assert_eq!((ran.code, old.untouched.exists()), (1, false));
    assert_eq!(
        old.it.stands(),
        stand("0.2.0", "0.1.0", Some(Ended::Updated))
    );
    assert!(!old.it.calls("0.1.0").contains(&"start".to_owned()));
    Ok(())
}

#[test]
fn keeps_nothing_of_a_way_back_once_a_bazhen_runs_that_needs_none_of_it() -> Res<()> {
    let left = |it: &Updating| -> Res<[PathBuf; 2]> {
        let data = it.scene.home.join("data");
        fs::create_dir_all(&data)?;
        let left = ["bazhen-untouched-1.db", "bazhen-set-aside-1.db"].map(|name| data.join(name));
        for file in &left {
            fs::write(file, "")?;
        }
        Ok(left)
    };
    let mut it = Updating::new()?;
    let [untouched, aside] = left(&it)?;
    let mut run = it.begin()?;
    it.is_stopped(&mut run)?;
    it.runs(&mut run, "0.2.0")?;
    assert_eq!(run.ended()?.code, 0);
    assert_eq!((untouched.exists(), aside.exists()), (false, true));

    // The older one runs, as a start by hand brought it, and none is before it.
    let mut it = Updating::new()?;
    Install::begin(&it.places)?.turn_back("0.1.0", None)?;
    let [untouched, aside] = left(&it)?;
    let none = failed("There is no version before 0.1.0 here.\n");
    assert_eq!(it.run(&["rollback", "--yes"])?, none);
    assert_eq!((untouched.exists(), aside.exists()), (false, true));
    left(&it)?;
    it.scene.daemon.stop();
    assert_eq!(it.run(&["rollback", "--yes"])?, none);
    assert!(untouched.exists(), "whether it can start isn't known");
    Ok(())
}
