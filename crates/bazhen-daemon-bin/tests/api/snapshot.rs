//! What a view shows when it opens: the terminal as it stands, read from the snapshot the daemon
//! sends, as a browser reads it.

use bazhen_protocol::stream::{AttachmentMode, HISTORY_LINES, StreamServerFrame};

use crate::support::{Daemon, Res, Shown, Size, View, replay, replay_resized, wait_until};

use AttachmentMode::{Interactive, Observe};

const SIZE: Size = Size {
    cols: 100,
    rows: 30,
};

fn lines(text: &str) -> Vec<String> {
    text.lines().map(str::to_owned).collect()
}

/// What `view`, opened at `size`, has shown: all it has had replayed, at the sizes it was told.
fn shown(view: &View, size: Size) -> Res<Shown> {
    let seen = view.seen()?;
    replay_resized(&seen.output, size, &seen.resizes)
}

/// What `view` showed as it opened: its snapshot replayed, with `then` after it.
fn opened_on(view: &View, size: Size, then: &[u8]) -> Res<Shown> {
    let seen = view.wait_for("the snapshot", |seen| seen.snapshot_end.is_some())?;
    let mut bytes = seen.snapshot().unwrap_or_default().to_vec();
    bytes.extend_from_slice(then);
    replay(&bytes, size)
}

/// Waits until `view` shows what the terminal has on screen: a view that opens before the program
/// has drawn gets the screen as it stood, still empty.
fn drawn(daemon: &Daemon, view: &View, terminal: &str, size: Size) -> Res<()> {
    wait_until("the view to show the terminal's screen", || {
        Ok(shown(view, size)?.screen() == lines(&daemon.screen(terminal)?))
    })
}

/// The numbers of every `n <number>` line `shown` holds, history included.
fn numbers(shown: &Shown) -> Vec<u32> {
    shown
        .lines
        .iter()
        .filter_map(|line| line.strip_prefix("n ")?.parse().ok())
        .collect()
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn redraws_a_scroll_region_whole_or_partial_after_a_taller_view_takes_over_as_the_holder_has_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let small = Size { cols: 40, rows: 5 };
    let taller = Size { cols: 40, rows: 10 };
    for region in ["", r"\033[2;4r"] {
        let terminal = daemon
            .shell_program(&[
                "sh",
                "-c",
                &format!(
                    r#"while [ "$(stty size)" != "5 40" ]; do sleep 0.05; done; stty -echo; seq 20; printf '{region}\033[5;1Hready'; read -r line; printf '\033[1A\rredraw\033[2B\r\ninput\033[4;1H\r\nfinished'; sleep 600"#
                ),
            ])
            .unwrap();
        let first = daemon.attached_view(&terminal, Interactive, small).unwrap();
        wait_until("the program", || {
            Ok(daemon.screen(&terminal)?.contains("ready"))
        })
        .unwrap();
        let driver = daemon
            .attached_view(&terminal, Interactive, taller)
            .unwrap();
        driver.drive().unwrap();
        // The driver's snapshot is from before it made the terminal taller, this one's from after.
        let late = daemon.attached_view(&terminal, Observe, taller).unwrap();
        late.wait_for("the snapshot", |seen| seen.snapshot_end.is_some())
            .unwrap();
        driver.type_text("\r").unwrap();
        for (name, view) in [("the driver", &driver), ("the late view", &late)] {
            view.wait_for("the redraw", |seen| seen.text().contains("finished"))
                .unwrap();
            let view = shown(view, taller).unwrap();
            assert_eq!(
                (view.screen().to_vec(), view.cursor),
                (
                    lines(&daemon.screen(&terminal).unwrap()),
                    daemon.holder_shows(&terminal).unwrap().cursor
                ),
                "{name}, region {region:?}"
            );
        }
        drop((first, driver, late));
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn shows_all_the_history_the_terminal_holds_above_the_screen_with_the_cursor_where_it_is() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let program = format!(
        r#"seq -f "line %.0f" 1 {}; printf "prompt> "; sleep 600"#,
        HISTORY_LINES + 1000
    );
    let terminal = daemon.shell_program(&["sh", "-c", &program]).unwrap();
    wait_until("the program's output", || {
        Ok(daemon.screen(&terminal)?.contains("prompt>"))
    })
    .unwrap();
    let first = daemon.attached_view(&terminal, Interactive, SIZE).unwrap();
    drawn(&daemon, &first, &terminal, SIZE).unwrap();
    let late = daemon.attached_view(&terminal, Observe, SIZE).unwrap();
    let opened = opened_on(&late, SIZE, b"").unwrap();
    let prompt = opened.screen().iter().position(|line| line == "prompt>");
    assert_eq!(
        (&opened.lines, Some(opened.cursor)),
        (
            &lines(&daemon.screen_after(&terminal, HISTORY_LINES).unwrap()),
            prompt.map(|row| (
                "prompt> ".len().try_into().unwrap(),
                row.try_into().unwrap()
            ))
        )
    );
    // The whole history, not a part: the terminal holds HISTORY_LINES, less any lines it moved
    // back onto the screen as the view made it taller.
    assert!(
        opened.history > usize::try_from(HISTORY_LINES).unwrap() - usize::from(SIZE.rows),
        "{} rows of history",
        opened.history
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn puts_the_cursor_where_a_view_open_all_along_has_it_after_a_full_line() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = daemon
        .shell_program(&[
            "sh",
            "-c",
            "stty -echo; read go; printf '%0100d' 0; sleep 600",
        ])
        .unwrap();
    // The program draws once this view has opened, so it reads the line as it is written, not
    // from a snapshot.
    let first = daemon.attached_view(&terminal, Interactive, SIZE).unwrap();
    first.drive().unwrap();
    first.type_text("\r").unwrap();
    let full = "0".repeat(usize::from(SIZE.cols));
    wait_until("the line", || Ok(daemon.screen(&terminal)?.contains(&full))).unwrap();
    drawn(&daemon, &first, &terminal, SIZE).unwrap();
    let late = daemon.attached_view(&terminal, Observe, SIZE).unwrap();
    // The line filled the row, so the cursor waits to wrap: it is on the row's last cell, and the
    // next character lands on the row below, in a view open all along and in one that opened
    // late alike.
    let along = first.seen().unwrap().output;
    let mut along_then = along.clone();
    along_then.push(b'x');
    let waits = |at: Shown, then: Shown| (at.cursor, then.screen().to_vec());
    let want = ((SIZE.cols - 1, 0), vec![full.clone(), "x".to_owned()]);
    assert_eq!(
        [
            waits(
                opened_on(&late, SIZE, b"").unwrap(),
                opened_on(&late, SIZE, b"x").unwrap()
            ),
            waits(
                replay(&along, SIZE).unwrap(),
                replay(&along_then, SIZE).unwrap()
            ),
        ],
        [want.clone(), want]
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn lays_out_rows_holding_emoji_and_wide_characters_exactly_as_a_view_open_all_along_does() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = daemon
        .shell_program(&[
            "sh",
            "-c",
            r"stty -echo; read go; printf 'a😀b  c\n日本語x\nflag 🇯🇵 end\n\033[4;10Hmoved'; sleep 600",
        ])
        .unwrap();
    // The program draws once this view has opened: what it shows is the output itself, which the
    // terminal's screen and a later view's snapshot must both match.
    let first = daemon.attached_view(&terminal, Interactive, SIZE).unwrap();
    first.drive().unwrap();
    first.type_text("\r").unwrap();
    wait_until("the output", || {
        Ok(daemon.screen(&terminal)?.contains("moved"))
    })
    .unwrap();
    drawn(&daemon, &first, &terminal, SIZE).unwrap();
    let late = daemon.attached_view(&terminal, Observe, SIZE).unwrap();
    assert_eq!(
        opened_on(&late, SIZE, b"").unwrap().screen(),
        shown(&first, SIZE).unwrap().screen()
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn shows_a_view_that_opens_on_a_busy_terminal_everything_the_first_view_shows_once() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = daemon
        .shell_program(&[
            "sh",
            "-c",
            // Paced in bursts, not a `sleep` a line: starting 1500 processes takes past the wait
            // for the end on a loaded macOS.
            r#"i=0; while [ $i -lt 1500 ]; do i=$((i+1)); echo "n $i"; [ $((i % 25)) -ne 0 ] || sleep 0.05; done; echo done; sleep 600"#,
        ])
        .unwrap();
    let first = daemon.attached_view(&terminal, Interactive, SIZE).unwrap();
    // The history, not the screen: "n 300" scrolls off within a burst or two, under a poll.
    wait_until("the program to be busy", || {
        Ok(daemon.screen_after(&terminal, 2000)?.contains("n 300\n"))
    })
    .unwrap();
    let late = daemon.attached_view(&terminal, Observe, SIZE).unwrap();
    wait_until("the program to finish", || {
        Ok(daemon.screen(&terminal)?.contains("done"))
    })
    .unwrap();
    let ended = |view: &View| -> Res<Vec<u32>> {
        wait_until("the view to show the end", || {
            Ok(shown(view, SIZE)?
                .screen()
                .iter()
                .any(|line| line == "done"))
        })?;
        Ok(numbers(&shown(view, SIZE)?))
    };
    let (early, joined) = (ended(&first).unwrap(), ended(&late).unwrap());
    let distinct: std::collections::BTreeSet<_> = joined.iter().collect();
    assert_eq!((&joined, distinct.len()), (&early, joined.len()));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_the_mouse_protocol_the_program_set_for_a_view_that_opens_later() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = daemon
        .shell_program(&[
            "sh",
            "-c",
            r"printf '\033[?1000h\033[?1006hmouse on'; sleep 600",
        ])
        .unwrap();
    wait_until("the program", || {
        Ok(daemon.screen(&terminal)?.contains("mouse on"))
    })
    .unwrap();
    let first = daemon.attached_view(&terminal, Interactive, SIZE).unwrap();
    first
        .wait_for("the mouse protocol", |seen| {
            seen.text().contains("\x1b[?1006h")
        })
        .unwrap();
    let late = daemon.attached_view(&terminal, Observe, SIZE).unwrap();
    let seen = late
        .wait_for("the snapshot", |seen| seen.snapshot_end.is_some())
        .unwrap();
    let snapshot = String::from_utf8_lossy(seen.snapshot().unwrap_or_default()).into_owned();
    assert!(snapshot.contains("\x1b[?1006h"), "{snapshot:?}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn shows_the_screen_at_the_driver_s_size_after_the_driver_resizes_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    // The trap only marks the size moved. A `draw` run from the trap would run between the size
    // a `draw` it interrupts has read and its print, which then paints the old size over it.
    let terminal = daemon
        .shell_program(&[
            "sh",
            "-c",
            r#"draw() { set -- $(stty size); printf "\033[2J\033[$1;70Hbottom of $1 rows"; }; trap 'moved=1' WINCH; moved=1; while :; do if [ -n "$moved" ]; then moved=; draw; fi; sleep 1; done"#,
        ])
        .unwrap();
    let phone = Size { cols: 60, rows: 20 };
    let _phone = daemon.attached_view(&terminal, Interactive, phone).unwrap();
    let laptop = daemon.attached_view(&terminal, Interactive, SIZE).unwrap();
    laptop.drive().unwrap();
    wait_until("the redraw", || {
        Ok(daemon.screen(&terminal)?.contains("bottom of 30 rows"))
    })
    .unwrap();
    drawn(&daemon, &laptop, &terminal, SIZE).unwrap();
    let late = daemon.attached_view(&terminal, Observe, SIZE).unwrap();
    assert_eq!(
        opened_on(&late, SIZE, b"").unwrap().screen(),
        lines(&daemon.screen(&terminal).unwrap())
    );
}

/// The sizes a view was told its terminal has, in order.
fn told(view: &View) -> Res<Vec<(u16, u16)>> {
    let frames = view.seen()?.frames.into_iter();
    Ok(frames
        .filter_map(|frame| match frame {
            StreamServerFrame::Geometry { cols, rows } => Some((cols, rows)),
            _ => None,
        })
        .collect())
}

/// One first view is as wide as a terminal starts, 120x40, which still counts as sizing it.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_the_size_of_the_first_view_to_open_it_until_another_drives_across_a_restart() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::start().unwrap();
    let firsts = [
        Size {
            cols: 132,
            rows: 43,
        },
        Size {
            cols: 120,
            rows: 40,
        },
    ];
    let terminals = firsts.map(|size| {
        let terminal = daemon.shell_program(&["sleep", "600"]).unwrap();
        let first = daemon.attached_view(&terminal, Interactive, size).unwrap();
        let sizes = told(&first).unwrap();
        first.close();
        first.ended().unwrap();
        (terminal, sizes)
    });
    daemon.crash().unwrap();
    daemon.restart().unwrap();
    let phone = Size { cols: 50, rows: 60 };
    let seen = terminals.map(|(terminal, first)| {
        let view = daemon.attached_view(&terminal, Interactive, phone).unwrap();
        let joined = told(&view).unwrap();
        view.drive().unwrap();
        view.wait_for("the driver's size", |seen| {
            seen.frames
                .contains(&StreamServerFrame::Geometry { cols: 50, rows: 60 })
        })
        .unwrap();
        (first, joined)
    });
    assert_eq!(
        seen,
        [
            (vec![(132, 43)], vec![(132, 43)]),
            (vec![(120, 40)], vec![(120, 40)])
        ]
    );
}

/// The size a creator gives is what its program first reads, and still a guess: watching leaves
/// it, the first view to open the terminal corrects it, and one that joins after changes nothing.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn starts_a_program_at_the_size_its_creator_gave_which_the_first_view_to_open_it_corrects() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let given = Size {
        cols: 132,
        rows: 43,
    };
    let terminal = daemon
        .shell_program_at(&["sh", "-c", "stty size; exec sleep 600"], given)
        .unwrap();
    wait_until("the program to say its size", || {
        Ok(!daemon.screen(&terminal)?.trim().is_empty())
    })
    .unwrap();
    let said = lines(&daemon.screen(&terminal).unwrap());
    let phone = Size { cols: 50, rows: 60 };
    let watching = daemon.attached_view(&terminal, Observe, phone).unwrap();
    let watched = told(&watching).unwrap();
    let first = daemon.attached_view(&terminal, Interactive, SIZE).unwrap();
    let opened = told(&first).unwrap();
    let second = daemon.attached_view(&terminal, Interactive, phone).unwrap();
    assert_eq!(
        (said, watched, opened, told(&second).unwrap()),
        (
            vec!["43 132".to_owned()],
            vec![(132, 43)],
            vec![(100, 30)],
            vec![(100, 30)]
        )
    );
}
