use super::*;

/// The parts of these tests: the core's own `alerts`, and `links` with two keys of its own: `good`,
/// which must be `true`, and `wants`, of which two that are the same want the same. It makes pages too,
/// each of which leads where it says, but for one in `gone`.
pub(crate) const KNOWN: [PluginPart; 2] = [
    crate::ALERTS,
    PluginPart {
        name: "links",
        keys: &["good", "wants"],
        check: |table| match table.get("good") {
            None | Some(Value::Boolean(true)) => Ok(()),
            Some(_) => Err("its good is true".to_owned()),
        },
        both_want: |one, other| {
            let wants = one.get("wants");
            wants.is_some() && wants == other.get("wants")
        },
        leads_to: Some(|_, _, page| {
            if page.starts_with("gone/") {
                Err(format!("{page} leads nowhere"))
            } else {
                Ok(page.to_owned())
            }
        }),
    },
];

/// Whether `text` is taken, or why it isn't.
fn taken(text: &str) -> Result<(), String> {
    parse(text, &KNOWN).map(drop)
}

/// A `plugin.toml` right but for `lines`, in its `[alerts]`.
fn alerts(lines: &str) -> Result<Contents, String> {
    let text = format!("api = \"0.1\"\ntitle = \"T\"\n[alerts]\n{lines}\n");
    parse(&text, &KNOWN)
}

fn titled(title: &str) -> Result<String, String> {
    let text = format!("api = \"0.1\"\ntitle = {title}\n[alerts]\nrun = \"a\"\n");
    parse(&text, &KNOWN).map(|contents| contents.title)
}

#[test]
fn reads_the_title_and_each_part_with_its_program_and_limit() {
    let text = "api = \"0.1\"\ntitle = \"Both\"\n[links]\nrun = \"bin/l\"\ngood = true\n\
                time_limit_seconds = 60\n[alerts]\nrun = \"a.sh\"\n";
    let part = |name, run: &str, time_limit_seconds| Part {
        name,
        run: run.to_owned(),
        time_limit_seconds,
    };
    assert_eq!(
        parse(text, &KNOWN),
        Ok(Contents {
            title: "Both".to_owned(),
            parts: vec![part("alerts", "a.sh", 10), part("links", "bin/l", 60)],
        })
    );
}

#[test]
fn looks_at_the_api_before_all_else() {
    for (api, said) in [
        ("", "it has no api: write api = \"0.1\""),
        (
            "api = \"0.2\"",
            "its plugin.toml is for api 0.2 and this Bazhen takes 0.1: see bazhen docs plugins",
        ),
        (
            "api = 0.1",
            "its api has no quotes, so 0.10 would be read as 0.1: write api = \"0.1\"",
        ),
        (
            "api = \"alpha\"",
            "its api is a number in quotes: write api = \"0.1\"",
        ),
        (
            "api = \"11111111111111111\"",
            "its api is a number in quotes: write api = \"0.1\"",
        ),
        (
            "api = true",
            "its api is a number in quotes: write api = \"0.1\"",
        ),
    ] {
        assert_eq!(
            taken(&format!("{api}\ntitle = 7\ngone = 1\n")),
            Err(said.to_owned()),
            "{api}"
        );
    }
}

#[test]
fn takes_a_title_of_32_characters_and_not_one_more_or_none() {
    let longest = "é".repeat(32);
    assert_eq!(titled(&format!("\"{longest}\"")), Ok(longest.clone()));
    let rule = Err("its title is 1 to 32 characters in quotes".to_owned());
    for wrong in [
        format!("\"{longest}é\""),
        "\"\"".into(),
        "\" \"".into(),
        "7".into(),
    ] {
        assert_eq!(titled(&wrong), rule, "{wrong}");
    }
    assert_eq!(
        taken("api = \"0.1\"\n[alerts]\nrun = \"a\"\n"),
        Err("it has no title".to_owned())
    );
}

/// TOML writes a character that doesn't show as an escape, and the file's own text looks clean.
#[test]
fn refuses_what_an_escape_hides_in_a_title_a_run_and_a_key() {
    let hides = |c: &str| format!("holds a character that doesn't show: U+{c}");
    assert_eq!(
        titled(r#""a\u202eb""#),
        Err(format!("its title {}", hides("202E")))
    );
    assert_eq!(
        titled(r#""a\nb""#),
        Err(format!("its title {}", hides("000A")))
    );
    assert_eq!(
        alerts(r#"run = "a\u200bb""#),
        Err(format!("the run of [alerts] {}", hides("200B")))
    );
    assert_eq!(
        alerts("run = \"a\"\n\"b\\u3164\" = 1"),
        Err(format!("[alerts] has a key that {}", hides("3164")))
    );
    assert_eq!(
        taken("api = \"0.1\"\ntitle = \"T\"\n\"b\\u2028\" = 1\n"),
        Err(format!("it has a key that {}", hides("2028")))
    );
}

#[test]
fn a_time_limit_is_10_seconds_unless_given_and_1_to_120() {
    let limit = |lines: &str| {
        let contents = alerts(&format!("run = \"a\"\n{lines}"))?;
        Ok::<_, String>(contents.parts[0].time_limit_seconds)
    };
    assert_eq!(limit(""), Ok(10));
    assert_eq!(limit("time_limit_seconds = 1"), Ok(1));
    assert_eq!(limit("time_limit_seconds = 120"), Ok(120));
    for wrong in ["0", "121", "-1", "10.0", "\"10\"", "4294967297"] {
        let rule = "the time_limit_seconds of [alerts] is a whole number from 1 to 120";
        assert_eq!(
            limit(&format!("time_limit_seconds = {wrong}")),
            Err(rule.to_owned()),
            "{wrong}"
        );
    }
}

#[test]
fn refuses_a_part_or_a_key_it_doesnt_know_by_its_name() {
    let head = "api = \"0.1\"\ntitle = \"T\"\n";
    for (rest, said) in [
        (
            "[pages]\nrun = \"a\"",
            "it has \"pages\", which this Bazhen doesn't know",
        ),
        (
            "version = \"3\"",
            "it has \"version\", which this Bazhen doesn't know",
        ),
        (
            "[alerts]\nrun = \"a\"\ngood = true",
            "[alerts] has \"good\", which this Bazhen doesn't know",
        ),
        ("", "it has no part: it needs one of [alerts], [links]"),
        ("alerts = \"a\"", "alerts is a table: write [alerts]"),
        (
            "[alerts]\nrun = 7",
            "[alerts] has no run: write run = \"\", with a file of the folder in the quotes",
        ),
    ] {
        assert_eq!(
            taken(&format!("{head}{rest}\n")),
            Err(said.to_owned()),
            "{rest}"
        );
    }
}

#[test]
fn a_parts_own_keys_are_judged_by_who_brought_the_part() {
    let links = |good: &str| {
        let text = format!("api = \"0.1\"\ntitle = \"T\"\n[links]\nrun = \"a\"\ngood = {good}\n");
        parse(&text, &KNOWN).map(|contents| contents.parts.len())
    };
    assert_eq!(links("true"), Ok(1));
    assert_eq!(links("false"), Err("[links]: its good is true".to_owned()));
}

#[test]
fn names_the_line_that_isnt_toml() {
    let said = taken("api = \"0.1\"\ntitle = \"T\n").unwrap_err();
    assert!(said.starts_with("line 2 isn't TOML: "), "{said}");
}
