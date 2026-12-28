//! What the holder owes the program in its terminal: its spec's environment, and answers to
//! what it asks the terminal, with no view attached and never inside the writer's input.

use std::os::unix::fs::PermissionsExt as _;

use bazhen_holder_proto::body::{SetThemeRequest, Theme};
use bazhen_holder_proto::{Reply, Request};

use super::{Client, exited_hello, exited_in, is_ok, serving};
use crate::{Result, Start, Started, home, spawn, spec, sweep};

/// A program found only on the `bin` its spec's PATH names, which prints its environment.
const ONLY_ON_ITS_PATH: &str = "bz-only-here";

/// What the shell that runs it sets of its own, as `bash` and `dash` do.
const THE_SHELLS_OWN: [&str; 3] = ["PWD", "SHLVL", "_"];

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_child_runs_from_its_specs_path_with_its_specs_env_and_nothing_of_the_holders() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("env").unwrap();
    let bin = home.join("bin");
    std::fs::create_dir(&bin).unwrap();
    let program = bin.join(ONLY_ON_ITS_PATH);
    std::fs::write(&program, "#!/bin/sh\nexec /usr/bin/env\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let path = bin.display().to_string();
    let spec = spec(&home, &[ONLY_ON_ITS_PATH], |spec| {
        spec["env"]["PATH"] = path.clone().into();
    });
    let how = Start {
        env: Some(&[("BZ_THE_HOLDERS_OWN", "1")]),
        ..Start::default()
    };
    let mut holder = spawn(&spec, &how).unwrap();
    assert_eq!(holder.first_line().unwrap(), "ready\n");
    let socket = home.join("t1.sock");
    exited_hello(&socket).unwrap();
    let mut client = Client::connect(&socket).unwrap();
    client.hello(false).unwrap();
    assert!(is_ok(&client.subscribe(Some((0, 0))).unwrap()));
    let printed = String::from_utf8(client.stream_to_exit_keeping(true).unwrap().bytes).unwrap();
    let env: std::collections::BTreeSet<&str> = printed
        .lines()
        .map(str::trim_end)
        .filter(|line| {
            let name = line.split_once('=').map_or(*line, |(name, _)| name);
            !THE_SHELLS_OWN.contains(&name)
        })
        .collect();
    let home = home.display();
    let expected = [
        format!("PATH={path}"),
        format!("HOME={home}"),
        format!("TMUX_TMPDIR={home}"),
        "TERM=xterm-256color".to_owned(),
    ];
    assert_eq!(env, expected.iter().map(String::as_str).collect());
}

/// Shell that defines `probe <name> <query>`, which writes `query`, reads the answer, and prints
/// `{<name>=<answer as hex>}`, then puts the terminal in raw mode, reading what has come within
/// 1 s: an answer later than that is as good as none to a program at its start, and prints an
/// empty one.
const PROBE: &str = r#"probe() { printf "$2"; a=$(dd bs=256 count=1 2>/dev/null | od -An -tx1 -v | tr -d ' \n'); printf '{%s=%s}\r\n' "$1" "$a"; }
stty raw -echo min 0 time 10"#;

/// Waits for one byte of input, then reads again as `PROBE` does.
const NEXT: &str = "stty min 1 time 0; dd bs=1 count=1 >/dev/null 2>&1; stty min 0 time 10";

const COLOURS: &str = r"probe text '\033]10;?\007'; probe background '\033]11;?\007'";

/// The answers `PROBE` printed in `output`, in order.
fn answers(output: &[u8]) -> Result<Vec<(String, String)>> {
    let text = String::from_utf8_lossy(output);
    text.split('{')
        .skip(1)
        .map(|part| {
            let (name, rest) = part.split_once('=').ok_or("no answer")?;
            let hex = rest.split_once('}').ok_or("an answer cut short")?.0;
            let bytes = (0..hex.len())
                .step_by(2)
                .map(|at| u8::from_str_radix(hex.get(at..at + 2).unwrap_or_default(), 16))
                .collect::<std::result::Result<Vec<u8>, _>>()?;
            Ok((name.to_owned(), String::from_utf8(bytes)?))
        })
        .collect()
}

/// OSC 10 and 11's answers in `theme`, BEL-terminated, as they were asked.
fn colours(theme: Theme) -> [(String, String); 2] {
    let osc = |code: u8, [r, g, b]: [u8; 3]| {
        format!("\x1b]{code};rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}\x07")
    };
    let colours = theme.colours();
    [
        ("text".to_owned(), osc(10, colours.text)),
        ("background".to_owned(), osc(11, colours.background)),
    ]
}

/// A holder serving `argv` in `theme`, once it has said `ready`, and its socket's path.
fn serving_in(
    home: &crate::Home,
    argv: &[&str],
    theme: Theme,
) -> Result<(Started, std::path::PathBuf)> {
    let spec = spec(home, argv, |spec| spec["theme"] = theme.as_str().into());
    let mut holder = spawn(&spec, &Start::default())?;
    let line = holder.first_line()?;
    if line != "ready\n" {
        return Err(format!("the holder said {line:?}").into());
    }
    Ok((holder, home.join("t1.sock")))
}

/// The output of `generation` from its start until it holds `marker`.
fn output_until(socket: &std::path::Path, generation: u64, marker: &str) -> Result<Vec<u8>> {
    let mut reader = Client::connect(socket)?;
    reader.hello(false)?;
    if !is_ok(&reader.subscribe(Some((generation, 0)))?) {
        return Err("the subscription was refused".into());
    }
    let mut seen = Vec::new();
    reader.output_until(&mut seen, marker)?;
    Ok(seen)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_program_is_answered_with_no_view_at_its_writers_size_in_its_terminals_theme() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("queries").unwrap();
    let program = format!(
        r"{PROBE}
probe cpr '\033[3;5H\033[6n'; probe da1 '\033[c'; probe xtversion '\033[>0q'; {COLOURS}
printf 'P1\r\n'; {NEXT}
probe cpr '\033[999;999H\033[6n'; {COLOURS}
printf 'P2\r\n'"
    );
    let (_holder, socket) = serving_in(&home, &["sh", "-c", &program], Theme::Light).unwrap();
    let mut writer = Client::connect(&socket).unwrap();
    assert!(writer.hello(true).unwrap().writer);
    let first = answers(&output_until(&socket, 0, "P1\r\n").unwrap()).unwrap();
    let theme = Request::SetTheme {
        id: writer.id(),
        body: SetThemeRequest {
            theme: None,
            palette: None,
        },
    };
    writer.ok_to(&theme, &mut Vec::new()).unwrap();
    let resize = writer.resize(100, 30).unwrap();
    writer.ok_to(&resize, &mut Vec::new()).unwrap();
    writer.input(b"g").unwrap();
    let all = answers(&output_until(&socket, 0, "P2\r\n").unwrap()).unwrap();
    let [cpr, da1, xtversion, light @ ..] = first.as_slice() else {
        panic!("answered {first:?}");
    };
    assert_eq!(
        [cpr, da1, xtversion].map(|(name, answer)| (name.as_str(), answer.as_str())),
        [
            ("cpr", "\x1b[3;5R"),
            ("da1", "\x1b[?6c"),
            ("xtversion", "\x1bP>|bazhen\x1b\\")
        ]
    );
    assert_eq!(light, colours(Theme::Light));
    let second = all.get(first.len()..).unwrap_or_default();
    let [(name, corner), dark @ ..] = second else {
        panic!("answered {second:?}");
    };
    assert_eq!((name.as_str(), corner.as_str()), ("cpr", "\x1b[30;100R"));
    assert_eq!(dark, colours(Theme::Dark));
    exited_in(&socket, Some(0)).unwrap();
    let mut asker = Client::connect(&socket).unwrap();
    asker.hello(false).unwrap();
    let respawned = format!("{PROBE}\n{COLOURS}; printf 'P3\\r\\n'");
    let mut respawn = asker.respawn(1, &["sh", "-c", &respawned]).unwrap();
    if let Request::Respawn { body, .. } = &mut respawn {
        body.theme = Some(Theme::Light);
    }
    asker.send(&respawn).unwrap();
    assert!(matches!(asker.reply().unwrap(), Reply::Respawned(_)));
    let third = answers(&output_until(&socket, 1, "P3\r\n").unwrap()).unwrap();
    assert_eq!(third, colours(Theme::Light));
}

/// Frames of input the writer sends, and the bytes in each, each frame one letter repeated.
const FRAMES: usize = 200;
const FRAME_BYTES: usize = 1000;

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_answer_lands_between_the_writers_input_frames_never_inside_one() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("between").unwrap();
    let read = home.join("read");
    // It asks once the first byte of input has come, the rest piling up in the holder. Its
    // cursor is at row 2, column 1 then, so the answer is 6 bytes.
    let rest = FRAMES * FRAME_BYTES + 6 - 1;
    let program = format!(
        "stty raw -echo; printf 'READY\\r\\n'; dd bs=1 count=1 of=\"$0\" 2>/dev/null; \
         printf '\\033[6n'; head -c {rest} >> \"$0\""
    );
    let argv = ["sh", "-c", &program, read.to_str().unwrap()];
    let (_holder, socket) = serving(&home, &argv).unwrap();
    let mut writer = Client::connect(&socket).unwrap();
    writer.writer_after("READY").unwrap();
    let frames: Vec<Vec<u8>> = (0..FRAMES)
        .map(|i| vec![b'a' + u8::try_from(i % 26).unwrap(); FRAME_BYTES])
        .collect();
    for frame in &frames {
        writer.input(frame).unwrap();
    }
    exited_in(&socket, Some(0)).unwrap();
    let got = std::fs::read(&read).unwrap();
    let at = got.iter().position(|&b| b == 0x1b).expect("no answer read");
    assert!(at > 0, "the answer came before the input it followed");
    assert_eq!(got.get(at..at + 6), Some(&b"\x1b[2;1R"[..]));
    assert_eq!(at % FRAME_BYTES, 0, "the answer split a frame at {at}");
    let letters = [got.get(..at).unwrap(), got.get(at + 6..).unwrap()].concat();
    assert_eq!(letters, frames.concat());
}
