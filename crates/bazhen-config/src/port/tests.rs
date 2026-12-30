use std::net::TcpListener as Held;

use super::*;
use crate::testing::{TempDir, runtime};

/// A home whose usual port and choices are free ones of this test's own, in place of 6226 and those
/// from 6229 on.
struct Home {
    dir: TempDir,
    usual: u16,
    choices: RangeInclusive<u16>,
}

impl Home {
    fn new(name: &str) -> Self {
        let (choices, usual) = free();
        let dir = TempDir::new(name);
        Self {
            dir,
            usual,
            choices,
        }
    }

    fn first(&self) -> u16 {
        *self.choices.start()
    }

    fn file(&self) -> PathBuf {
        self.dir.path().join(KEPT)
    }

    fn database(&self) -> PathBuf {
        self.dir.path().join("bazhen.db")
    }

    /// Leaves what a start leaves once it has its port.
    fn served(&self) {
        std::fs::write(self.database(), "").unwrap();
    }

    fn kept(&self) -> Option<String> {
        std::fs::read_to_string(self.file()).ok()
    }

    /// The port a start with `named` takes, let go again.
    fn take_with(&self, named: Option<u16>, web: Option<u16>) -> Result<u16, NoPort> {
        let database = self.database();
        let wanted = Wanted {
            named,
            state: self.dir.path(),
            database: &database,
            web,
        };
        runtime().block_on(async {
            let taken = take_from(&wanted, self.usual, self.choices.clone()).await?;
            assert_eq!(taken.http.local_addr().unwrap().port(), taken.port);
            Ok(taken.port)
        })
    }

    fn take(&self) -> Result<u16, NoPort> {
        self.take_with(None, None)
    }
}

/// Three free ports in a row, and a usual one. From under the ports the system gives out, so no
/// other test is given one, and by this process's id, so no other test looks here first.
fn free() -> (RangeInclusive<u16>, u16) {
    let first = 10_000 + u16::try_from(std::process::id() % 5_000).unwrap() * 4;
    (first..30_000)
        .step_by(4)
        .find(|&at| (at..at + 4).all(|port| Held::bind((LOOPBACK, port)).is_ok()))
        .map(|at| (at..=at + 2, at + 3))
        .unwrap()
}

fn hold(port: u16) -> Held {
    Held::bind((LOOPBACK, port)).unwrap()
}

fn why_in_use() -> String {
    std::io::Error::from(rustix::io::Errno::ADDRINUSE).to_string()
}

fn in_use(port: u16) -> NoPort {
    let why = why_in_use();
    NoPort::Untaken { port, why }
}

fn usual_in_use(port: u16) -> NoPort {
    let why = why_in_use();
    NoPort::UsualUntaken { port, why }
}

#[test]
fn a_first_start_that_finds_the_usual_port_in_use_keeps_another_for_every_later_start() {
    let home = Home::new("port-kept");
    let held = hold(home.usual);
    let first = home.take();
    home.served();
    let again = home.take();
    drop(held);
    let once_free = home.take();
    let port = home.first();
    assert_eq!([first, again, once_free], [Ok(port), Ok(port), Ok(port)]);
    assert_eq!(home.kept(), Some(format!("{port}\n")));
}

#[test]
fn a_first_start_passes_over_choices_in_use_and_the_dev_servers() {
    let home = Home::new("port-passes");
    let _held = [hold(home.usual), hold(home.first())];
    let web = Some(home.first() + 1);
    assert_eq!(home.take_with(None, web), Ok(home.first() + 2));
}

#[test]
fn a_first_start_with_every_choice_in_use_refuses_for_the_usual_port_and_keeps_none() {
    let home = Home::new("port-none-free");
    let _held: Vec<_> = home.choices.clone().map(hold).collect();
    let _usual = hold(home.usual);
    assert_eq!(home.take(), Err(usual_in_use(home.usual)));
    assert_eq!(home.kept(), None);
}

#[test]
fn keeps_no_port_where_the_usual_one_is_free() {
    let home = Home::new("port-usual");
    assert_eq!(home.take(), Ok(home.usual));
    assert_eq!(home.kept(), None);
}

#[test]
fn a_bazhen_that_served_before_and_kept_no_port_refuses_while_the_usual_one_is_in_use() {
    let home = Home::new("port-old");
    home.served();
    let held = hold(home.usual);
    assert_eq!(home.take(), Err(usual_in_use(home.usual)));
    assert_eq!(home.kept(), None);
    drop(held);
    assert_eq!(home.take(), Ok(home.usual));
}

#[test]
fn a_named_port_in_use_refuses_even_a_first_start_and_is_taken_over_a_kept_one() {
    let home = Home::new("port-named");
    let named = home.first();
    let held = hold(named);
    assert_eq!(home.take_with(Some(named), None), Err(in_use(named)));
    assert_eq!(home.kept(), None);
    drop(held);
    std::fs::write(home.file(), "no port").unwrap();
    assert_eq!(home.take_with(Some(named), None), Ok(named));
}

#[test]
fn a_kept_port_in_use_refuses_naming_it_and_where_it_is_kept() {
    let home = Home::new("port-kept-held");
    let port = home.first();
    keep(&home.file(), port).unwrap();
    let _held = hold(port);
    let said = home.take().unwrap_err().to_string();
    let begins =
        format!("bazhen can't listen on http://127.0.0.1:{port}: Address already in use (os error");
    assert!(said.starts_with(&begins), "{said}");
    assert!(said.contains(&*home.file().to_string_lossy()), "{said}");
    assert_eq!(home.kept(), Some(format!("{port}\n")));
}

#[test]
fn the_usual_port_in_use_refuses_saying_how_to_name_another_and_what_that_costs() {
    let home = Home::new("port-usual-held");
    home.served();
    let port = home.usual;
    let _held = hold(port);
    let said = home.take().unwrap_err().to_string();
    let says = format!(
        "bazhen can't listen on http://127.0.0.1:{port}: {}. Bazhen uses this port unless another is \
         named: stop what uses it, or set daemon.port in config.toml. Each browser pairs again at a \
         new address.",
        why_in_use()
    );
    assert_eq!(said, says);
}

#[test]
fn refuses_a_kept_port_that_is_none_and_leaves_the_file_as_it_is() {
    let home = Home::new("port-damaged");
    for damaged in ["", "0", "65536", "7910 7911", "-1", "port"] {
        std::fs::write(home.file(), damaged).unwrap();
        let refused = NoPort::Damaged {
            file: home.file(),
            why: "holds none".to_owned(),
        };
        assert_eq!(home.take(), Err(refused), "{damaged:?}");
        assert_eq!(home.kept().as_deref(), Some(damaged));
    }
    std::fs::remove_file(home.file()).unwrap();
    std::fs::create_dir(home.file()).unwrap();
    let said = home.take().unwrap_err().to_string();
    assert!(said.contains("can't be read: not a regular file"), "{said}");
}

#[test]
fn a_first_start_that_cant_keep_its_choice_refuses() {
    let home = Home::new("port-unkept");
    let _held = hold(home.usual);
    // Where the file is written before it takes its name.
    std::fs::create_dir(home.file().with_extension("tmp")).unwrap();
    let refused = home.take();
    assert!(matches!(refused, Err(NoPort::Unkept { .. })), "{refused:?}");
    assert_eq!(home.kept(), None);
}

#[test]
fn a_port_let_go_a_moment_after_the_start_is_no_refusal() {
    let home = Home::new("port-let-go");
    home.served();
    let [usual, kept] = [home.usual, home.first()];
    for port in [usual, kept] {
        if port == kept {
            keep(&home.file(), kept).unwrap();
        }
        let held = hold(port);
        let letting_go = std::thread::spawn(move || {
            std::thread::sleep(LET_GO / 4);
            drop(held);
        });
        assert_eq!(home.take(), Ok(port));
        letting_go.join().unwrap();
    }
}

#[test]
fn two_first_starts_at_once_on_homes_of_their_own_get_a_port_each() {
    let one = Home::new("port-two-a");
    let other = Home {
        dir: TempDir::new("port-two-b"),
        usual: one.usual,
        choices: one.choices.clone(),
    };
    let _held = hold(one.usual);
    let databases = [one.database(), other.database()];
    let [a, b] = [(&one, &databases[0]), (&other, &databases[1])].map(|(home, database)| Wanted {
        named: None,
        state: home.dir.path(),
        database,
        web: None,
    });
    let taken = runtime().block_on(async {
        tokio::join!(
            take_from(&a, one.usual, one.choices.clone()),
            take_from(&b, one.usual, one.choices.clone())
        )
    });
    let mut ports = [taken.0, taken.1].map(|taken| taken.map(|taken| taken.port));
    // Either may be the first to try.
    ports.sort_by_key(|port| port.as_ref().ok().copied());
    assert_eq!(ports, [Ok(one.first()), Ok(one.first() + 1)]);
}

#[test]
fn reads_a_choice_from_no_line_but_one_the_daemon_could_have_written() {
    let chosen = Chosen(6229);
    // The gallery's.
    let outside = Chosen(6228);
    let log = |last: &str| format!("bazhen: starting: x\n{last}\nbazhen: starting: y\n");
    assert_eq!(
        [
            chosen.logged(),
            outside.logged(),
            chosen.text(),
            format!("{} more", chosen.logged()),
        ]
        .map(|line| Chosen::last_in(&log(&line))),
        [Some(chosen), None, None, None]
    );
}

#[test]
fn logs_the_port_it_chose_as_a_start_of_the_service_looks_for_it() {
    let chosen = Chosen(7901);
    assert_eq!(
        chosen
            .logged()
            .strip_prefix(bazhen_service::hand_over::CHOSE_PORT),
        Some(chosen.text().as_str())
    );
}
