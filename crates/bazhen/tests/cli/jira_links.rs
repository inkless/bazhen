//! The example plugin jira-links, run by itself as `bazhen plugins example` writes it: a `curl` that
//! stands in for the real one writes down what it was given and answers from a file, so nothing
//! reaches the network. HOME is the scene's, and the site is one of the tests' own, as the script asks
//! nothing of the one it comes with.

use std::collections::BTreeSet;
use std::fs::{self, File, Permissions};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::support::{Ran, Res, Scene};

const SITE: &str = "https://tickets.example.com";
const SHIPPED: &str = "https://example.atlassian.net";
const SECRET: &str = "made-up-token";
const KEY_LINE: &str = "user = \"me@example.com:made-up-token\"\n";

/// Writes down its words, one a line, and its stdin, then answers as the files beside it say.
const CURL: &str = "#!/bin/sh\nPATH=/usr/bin:/bin\nhere=${0%/*}\nprintf '%s\\n' \"$@\" >\"$here/words\"\n\
                    cat >\"$here/asked\"\ncat \"$here/answer\"\ncat \"$here/said\" >&2\n\
                    exit \"$(cat \"$here/code\")\"\n";

fn put(path: &Path, text: &str, mode: u32) -> Res<()> {
    fs::write(path, text)?;
    Ok(fs::set_permissions(path, Permissions::from_mode(mode))?)
}

/// A home with a good key file, and a Jira that knows no ticket.
struct Jira {
    scene: Scene,
    script: PathBuf,
    bin: PathBuf,
    key: PathBuf,
}

impl Jira {
    fn new() -> Res<Self> {
        Self::at(SITE)
    }

    /// The script has `site` in the place of the address it comes with.
    fn at(site: &str) -> Res<Self> {
        let scene = Scene::new()?;
        let wrote = scene.bazhen(&["plugins", "example", "jira-links"])?;
        assert_eq!(wrote.code, 0, "{}", wrote.stderr);
        let script = scene.home.join("config/plugins/jira-links/links.sh");
        let text = fs::read_to_string(&script)?;
        let shipped = format!("\nsite={SHIPPED}\n");
        assert_eq!(text.matches(&shipped).count(), 1);
        let text = text.replace(&shipped, &format!("\nsite={site}\n"));
        put(&script, &text, 0o755)?;
        let bin = scene.root.join("bin");
        fs::create_dir(&bin)?;
        fs::create_dir(scene.root.join(".config"))?;
        put(&bin.join("curl"), CURL, 0o755)?;
        let key = scene.root.join(".config/jira-links");
        put(&key, KEY_LINE, 0o600)?;
        let jira = Self {
            scene,
            script,
            bin,
            key,
        };
        jira.has(&[])?;
        Ok(jira)
    }

    /// Jira answers `answer`, and curl says `said` and ends with `code`.
    fn answers(&self, answer: &str, said: &str, code: i32) -> Res<()> {
        fs::write(self.bin.join("answer"), answer)?;
        fs::write(self.bin.join("said"), said)?;
        Ok(fs::write(self.bin.join("code"), code.to_string())?)
    }

    /// Jira has `tickets`: each its key, the name of its status and the key of that one's category.
    fn has(&self, tickets: &[(&str, &str, &str)]) -> Res<()> {
        let issues: Vec<_> = tickets
            .iter()
            .map(|(key, name, category)| {
                let status = json!({"name": name, "statusCategory": {"key": category}});
                json!({"key": key, "fields": {"status": status}})
            })
            .collect();
        let answer = json!({"issues": issues, "issueErrors": []});
        self.answers(&answer.to_string(), "", 0)
    }

    /// Runs the script on `links`, each its id and address.
    fn run(&self, links: &[(&str, &str)]) -> Res<Ran> {
        let links: Vec<_> = links
            .iter()
            .map(|(id, address)| json!({"id": id, "address": address}))
            .collect();
        self.run_on(&links)
    }

    fn run_on(&self, links: &[Value]) -> Res<Ran> {
        let path = std::env::var("PATH")?;
        self.run_with(links, &format!("{}:{path}", self.bin.display()))
    }

    /// As `run_on`, with the programs of `path` alone.
    fn run_with(&self, links: &[Value], path: &str) -> Res<Ran> {
        let given: String = links.iter().map(|link| link.to_string() + "\n").collect();
        let file = self.scene.dir.join("given");
        fs::write(&file, given)?;
        let output = Command::new(&self.script)
            .env_clear()
            .env("HOME", &self.scene.root)
            .env("PATH", path)
            .stdin(File::open(file)?)
            .output()?;
        Ok(Ran {
            code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8(output.stdout)?,
            stderr: String::from_utf8(output.stderr)?,
        })
    }

    /// The words curl was given and what it was asked on its stdin, if it was started.
    fn asked(&self) -> Res<Option<(Vec<String>, Value)>> {
        let words = self.bin.join("words");
        if !words.exists() {
            return Ok(None);
        }
        let words = fs::read_to_string(words)?;
        let asked = fs::read_to_string(self.bin.join("asked"))?;
        let words = words.lines().map(str::to_owned).collect();
        Ok(Some((words, serde_json::from_str(&asked)?)))
    }

    /// The keys of the tickets Jira was asked for.
    fn tickets_asked(&self) -> Res<Value> {
        let (_, asked) = self.asked()?.ok_or("curl wasn't started")?;
        Ok(asked.get("issueIdsOrKeys").ok_or("no tickets")?.clone())
    }
}

fn ticket(key: &str) -> String {
    format!("{SITE}/browse/{key}")
}

/// Each line `ran` printed.
fn lines(ran: &Ran) -> Res<Vec<Value>> {
    let lines = ran.stdout.lines().map(serde_json::from_str);
    Ok(lines.collect::<Result<_, _>>()?)
}

fn labelled(id: &str, name: &str, text: &str, tone: &str) -> Value {
    json!({"id": id, "name": name, "labels": [{"text": text, "tone": tone}]})
}

#[test]
fn labels_each_ticket_with_its_status_in_the_tone_of_its_category() -> Res<()> {
    let jira = Jira::new()?;
    jira.has(&[
        ("LK-4", "Odd one", "undefined"),
        ("LK-3", "Shipped", "done"),
        ("LK-2", "In progress", "indeterminate"),
        ("LK-1", "Someday", "new"),
    ])?;
    let ran = jira.run(&[
        ("a", &ticket("LK-1")),
        ("b", &ticket("LK-2")),
        ("c", &ticket("LK-3")),
        ("d", &ticket("LK-4")),
    ])?;
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    assert_eq!(
        lines(&ran)?,
        [
            labelled("a", "LK-1", "Someday", "neutral"),
            labelled("b", "LK-2", "In progress", "accent"),
            labelled("c", "LK-3", "Shipped", "positive"),
            labelled("d", "LK-4", "Odd one", "neutral"),
        ]
    );
    Ok(())
}

#[test]
fn answers_both_links_to_one_ticket_asks_for_it_once_and_keeps_a_links_name() -> Res<()> {
    let jira = Jira::new()?;
    jira.has(&[("LK-1", "Open", "new")])?;
    let other = format!("{}?focusedId=7#c", ticket("lk-1"));
    let ran = jira.run_on(&[
        json!({"id": "a", "address": ticket("LK-1"), "name": null}),
        json!({"id": "b", "address": other, "name": "the bug"}),
    ])?;
    assert_eq!(
        lines(&ran)?,
        [
            labelled("a", "LK-1", "Open", "neutral"),
            labelled("b", "the bug", "Open", "neutral"),
        ]
    );
    assert_eq!(jira.tickets_asked()?, json!(["LK-1"]));
    Ok(())
}

#[test]
fn gives_no_answer_for_a_ticket_jira_leaves_out() -> Res<()> {
    let jira = Jira::new()?;
    jira.has(&[("LK-1", "Open", "new")])?;
    let ran = jira.run(&[("a", &ticket("LK-1")), ("b", &ticket("LK-2"))])?;
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    assert_eq!(lines(&ran)?, [labelled("a", "LK-1", "Open", "neutral")]);
    assert_eq!(jira.tickets_asked()?, json!(["LK-1", "LK-2"]));
    Ok(())
}

#[test]
fn asks_only_for_what_looks_like_a_ticket_of_its_own_site() -> Res<()> {
    let jira = Jira::new()?;
    jira.has(&[("LK-1", "Open", "new")])?;
    let ran = jira.run(&[
        ("a", "https://example.com/browse/LK-2"),
        ("b", "https://tickets.example.com.example.com/browse/LK-3"),
        ("c", &ticket("LK")),
        ("d", &ticket("LK-4/../../x")),
        ("e", &ticket("LK-1")),
    ])?;
    assert_eq!(lines(&ran)?, [labelled("e", "LK-1", "Open", "neutral")]);
    assert_eq!(jira.tickets_asked()?, json!(["LK-1"]));
    Ok(())
}

#[test]
fn without_a_ticket_among_the_links_asks_nothing_and_prints_nothing() -> Res<()> {
    let jira = Jira::new()?;
    let none = Ran {
        code: 0,
        stdout: String::new(),
        stderr: String::new(),
    };
    assert_eq!(jira.run(&[])?, none);
    assert_eq!(jira.run(&[("a", "https://example.com/1")])?, none);
    assert_eq!(jira.asked()?, None);
    Ok(())
}

#[test]
fn asks_nothing_while_the_script_has_the_address_it_comes_with() -> Res<()> {
    for site in [SHIPPED, "https://example.atlassian.net/"] {
        let jira = Jira::at(site)?;
        let ran = jira.run(&[("a", "https://example.atlassian.net/browse/LK-1")])?;
        assert_eq!((ran.code, ran.stdout.as_str()), (1, ""), "{site}: {ran:?}");
        let why = "put your Jira site's address in links.sh";
        assert!(ran.stderr.contains(why), "{site}: {}", ran.stderr);
        assert_eq!(jira.asked()?, None, "{site}");
    }
    Ok(())
}

#[test]
fn takes_an_address_with_a_slash_at_its_end_for_the_same_without() -> Res<()> {
    let jira = Jira::at("https://tickets.example.com/")?;
    jira.has(&[("LK-1", "Open", "new")])?;
    let ran = jira.run(&[("a", &ticket("LK-1"))])?;
    assert_eq!(lines(&ran)?, [labelled("a", "LK-1", "Open", "neutral")]);
    let (words, _) = jira.asked()?.ok_or("curl wasn't started")?;
    let bulk = format!("{SITE}/rest/api/3/issue/bulkfetch");
    assert_eq!(words.last(), Some(&bulk));
    Ok(())
}

/// That a run on a ticket printed nothing, started no curl and said `why`, and not the key.
fn refused(jira: &Jira, why: &str, what: &str) -> Res<()> {
    let ran = jira.run(&[("a", &ticket("LK-1"))])?;
    assert_eq!((ran.code, ran.stdout.as_str()), (1, ""), "{what}: {ran:?}");
    assert!(ran.stderr.contains(why), "{what}: {}", ran.stderr);
    assert!(!ran.stderr.contains(SECRET), "{what}: {}", ran.stderr);
    assert_eq!(jira.asked()?, None, "{what}");
    Ok(())
}

#[test]
fn asks_nothing_while_the_key_file_is_missing_and_says_what_to_do() -> Res<()> {
    let jira = Jira::new()?;
    fs::remove_file(&jira.key)?;
    refused(&jira, "there is no ", "missing")?;
    refused(
        &jira,
        "user = \"you@example.com:your-api-token\"",
        "missing",
    )?;
    refused(&jira, "chmod 600 ", "missing")
}

#[test]
fn asks_nothing_while_anybody_else_may_read_or_write_the_key_file() -> Res<()> {
    let jira = Jira::new()?;
    for mode in [0o640, 0o604, 0o620, 0o602, 0o644] {
        put(&jira.key, KEY_LINE, mode)?;
        refused(&jira, "chmod 600 ", &format!("{mode:o}"))?;
    }
    for mode in [0o600, 0o400] {
        put(&jira.key, KEY_LINE, mode)?;
        let ran = jira.run(&[("a", &ticket("LK-1"))])?;
        assert_eq!((ran.code, ran.stderr.as_str()), (0, ""), "{mode:o}");
    }
    Ok(())
}

#[test]
fn looks_at_the_file_a_link_in_the_key_files_place_leads_to() -> Res<()> {
    let jira = Jira::new()?;
    let kept = jira.scene.root.join("kept");
    fs::rename(&jira.key, &kept)?;
    std::os::unix::fs::symlink(&kept, &jira.key)?;
    let ran = jira.run(&[("a", &ticket("LK-1"))])?;
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    fs::remove_file(jira.bin.join("words"))?;
    put(&kept, KEY_LINE, 0o644)?;
    refused(&jira, "chmod 600 ", "a link to a file others can read")
}

/// `ls` marks what the mode doesn't say with a character after it, and no runner shows them all.
#[test]
fn takes_the_marks_ls_puts_after_a_mode_but_not_that_of_an_access_list() -> Res<()> {
    let jira = Jira::new()?;
    let shows = |mark: &str| {
        let ls = format!("#!/bin/sh\necho '-rw-------{mark} 1 me me 40 Dec 28 21:18 jira-links'\n");
        put(&jira.bin.join("ls"), &ls, 0o755)
    };
    shows("+")?;
    refused(&jira, "an access list", "+")?;
    for mark in ["", ".", "@"] {
        shows(mark)?;
        let ran = jira.run(&[("a", &ticket("LK-1"))])?;
        assert_eq!((ran.code, ran.stderr.as_str()), (0, ""), "{mark:?}");
    }
    Ok(())
}

#[test]
fn asks_nothing_while_the_key_file_is_other_than_one_line_with_the_user() -> Res<()> {
    let jira = Jira::new()?;
    for text in [
        "",
        "me@example.com:made-up-token\n",
        "user = me@example.com:made-up-token\n",
        "user = \"made-up-token\"\n",
        "usr = \"me@example.com:made-up-token\"\n",
        "user = \"me@example.com:made-up-token\n",
        "user = \"me@example.com:made-up-token\"\nurl = \"https://example.com\"\n",
        "location\nuser = \"me@example.com:made-up-token\"\n",
        "user = \"me@example.com:made-up-token\"\n\n",
        "user = \"me@example.com:made-up-token\"\r\n",
    ] {
        put(&jira.key, text, 0o600)?;
        refused(&jira, "must be one line, with nothing after it", text)?;
    }
    Ok(())
}

/// curl follows a redirect only when told to, here or in the `~/.curlrc` that `--disable` leaves out.
#[test]
fn asks_the_site_in_the_script_alone_with_words_that_hold_no_key_and_follow_no_redirect() -> Res<()>
{
    let jira = Jira::new()?;
    jira.run(&[
        ("a", "https://example.com/browse/LK-2"),
        ("b", &ticket("LK-1")),
    ])?;
    let (words, asked) = jira.asked()?.ok_or("curl wasn't started")?;
    let key = jira.key.display().to_string();
    let bulk = format!("{SITE}/rest/api/3/issue/bulkfetch");
    assert_eq!(
        words,
        [
            "--disable",
            "--silent",
            "--show-error",
            "--fail",
            "--proto",
            "=https",
            "--max-time",
            "20",
            "--config",
            &key,
            "--header",
            "Content-Type: application/json",
            "--data",
            "@-",
            &bulk,
        ]
    );
    let only = json!({"issueIdsOrKeys": ["LK-1"], "fields": ["status"]});
    assert_eq!(asked, only);
    Ok(())
}

/// Each file under `dir` but those the stand-ins write.
fn files(jira: &Jira, dir: &Path) -> Res<BTreeSet<PathBuf>> {
    let mut found = BTreeSet::new();
    let mut dirs = vec![dir.to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir)? {
            let at = entry?.path();
            if at.is_dir() && at != jira.bin {
                dirs.push(at.clone());
            }
            found.insert(at);
        }
    }
    Ok(found)
}

/// Each program it runs beside curl writes down its words, then does its work. There is no other in
/// its PATH, so one that isn't watched can't be started.
#[test]
fn no_program_it_runs_has_the_key_among_its_words_and_a_good_run_leaves_it_nowhere() -> Res<()> {
    let jira = Jira::new()?;
    jira.has(&[("LK-1", "Open", "new")])?;
    let path = std::env::var("PATH")?;
    for name in ["grep", "jq", "ls"] {
        let found = path.split(':').map(|dir| Path::new(dir).join(name));
        let real = found.into_iter().find(|at| at.is_file()).ok_or(name)?;
        let tells = format!(
            "#!/bin/sh\nprintf '%s\\n' {name} \"$@\" >>'{}'\nexec '{}' \"$@\"\n",
            jira.bin.join("all").display(),
            real.display()
        );
        put(&jira.bin.join(name), &tells, 0o755)?;
    }
    let plugin = jira.script.parent().ok_or("no folder")?;
    fs::write(jira.scene.dir.join("given"), "")?;
    let there = || -> Res<_> { Ok((files(&jira, plugin)?, files(&jira, &jira.scene.root)?)) };
    let before = there()?;
    let links = [json!({"id": "a", "address": ticket("LK-1")})];
    let ran = jira.run_with(&links, &jira.bin.display().to_string())?;
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    assert_eq!(lines(&ran)?, [labelled("a", "LK-1", "Open", "neutral")]);
    assert_eq!(there()?, before);
    let all = fs::read_to_string(jira.bin.join("all"))?;
    for name in ["grep", "jq", "ls"] {
        assert!(all.lines().any(|word| word == name), "no {name} in {all}");
    }
    let curl = fs::read_to_string(jira.bin.join("words"))?;
    for said in [&all, &curl, &ran.stdout, &ran.stderr] {
        assert!(!said.contains(SECRET), "{said}");
    }
    Ok(())
}

#[test]
fn says_what_to_do_when_jira_refuses_the_key_without_showing_it() -> Res<()> {
    let jira = Jira::new()?;
    let said = "curl: (22) The requested URL returned error: 401\n";
    jira.answers("", said, 22)?;
    let ran = jira.run(&[("a", &ticket("LK-1"))])?;
    assert_eq!((ran.code, ran.stdout.as_str()), (1, ""));
    assert!(ran.stderr.starts_with(said), "{}", ran.stderr);
    let key = jira.key.display();
    let new = format!("put a new one in {key}");
    assert!(ran.stderr.contains(&new), "{}", ran.stderr);
    assert!(!ran.stderr.contains(SECRET), "{}", ran.stderr);
    Ok(())
}

/// A redirect curl doesn't follow has no answer in it, and `--fail` takes it for a good one.
#[test]
fn an_answer_that_isnt_jiras_is_an_error_and_labels_nothing() -> Res<()> {
    let jira = Jira::new()?;
    let two = json!({"id": "b", "name": "another", "key": "LK-1"}).to_string()
        + &json!({"issues": [{"key": "LK-1", "fields": {"status": {"name": "Open"}}}]}).to_string();
    for answer in [
        "",
        "<html>Log in</html>",
        "{\"issues\": [",
        "[]",
        "{}",
        "7",
        &two,
    ] {
        jira.answers(answer, "", 0)?;
        let ran = jira.run(&[("a", &ticket("LK-1"))])?;
        assert_eq!((ran.code, ran.stdout.as_str()), (1, ""), "{answer}");
        let why = "jira-links: Jira's answer can't be read";
        assert!(ran.stderr.contains(why), "{answer}: {}", ran.stderr);
        assert!(!ran.stderr.contains(SECRET), "{answer}: {}", ran.stderr);
    }
    Ok(())
}

#[test]
fn links_it_cant_read_are_an_error() -> Res<()> {
    let jira = Jira::new()?;
    let ran = jira.run_on(&[json!("no link")])?;
    assert_eq!((ran.code, ran.stdout.as_str()), (1, ""), "{ran:?}");
    assert_eq!(jira.asked()?, None);
    Ok(())
}

#[test]
fn says_in_one_line_which_program_it_needs_isnt_installed() -> Res<()> {
    let jira = Jira::new()?;
    let links = [json!({"id": "a", "address": ticket("LK-1")})];
    for (has, needs) in [("jq", "curl"), ("curl", "jq")] {
        let bin = jira.scene.root.join(has);
        fs::create_dir(&bin)?;
        put(&bin.join(has), "#!/bin/sh\n", 0o755)?;
        let ran = jira.run_with(&links, &bin.display().to_string())?;
        let why = format!("jira-links: {needs} isn't installed, and this script needs it.\n");
        assert_eq!((ran.code, ran.stdout.as_str()), (1, ""));
        assert_eq!(ran.stderr, why);
    }
    Ok(())
}
