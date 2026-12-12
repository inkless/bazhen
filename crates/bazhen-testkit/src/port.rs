//! Loopback ports for a process a test starts, which binds them itself. A port drawn by binding
//! port 0 and letting go is free only until another process binds it, and tests run side by side,
//! so a start that finds its port taken is tried again on others.

use std::io::{self, Write as _};
use std::net::{Ipv4Addr, TcpListener};

/// How many draws of ports a start is tried on before a taken port fails it.
pub const TRIES: usize = 3;

/// `N` loopback ports nothing listened on when drawn. All `N` listeners are held until every port
/// is read: a port drawn and let go may be drawn again at once.
///
/// # Errors
///
/// When a port can't be bound or read.
pub fn free<const N: usize>() -> io::Result<[u16; N]> {
    let listeners = (0..N)
        .map(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)))
        .collect::<io::Result<Vec<_>>>()?;
    let mut ports = [0; N];
    for (port, listener) in ports.iter_mut().zip(&listeners) {
        *port = listener.local_addr()?.port();
    }
    Ok(ports)
}

/// Whether `said`, what a daemon printed, says it couldn't listen on `port` because another
/// process holds it. A start refused for any other reason, or on another port, wasn't.
pub fn taken(said: &str, port: u16) -> bool {
    said.contains(&format!(
        "can't listen on http://127.0.0.1:{port}: Address already in use"
    ))
}

/// How one start on drawn ports ended, short of an error.
#[derive(Debug, PartialEq, Eq)]
pub enum Start<T> {
    Started(T),
    /// A port it was given was taken, with what it said.
    Taken(String),
}

/// `start` on `first`, then on ports drawn afresh each time it finds one taken, `TRIES` in all.
///
/// # Errors
///
/// `start`'s own error, at once; a port taken on every try, with what the last start said; or a
/// draw or a line to stderr that failed.
pub fn retrying<const N: usize, T, E: From<String>>(
    first: [u16; N],
    mut start: impl FnMut([u16; N]) -> Result<Start<T>, E>,
) -> Result<T, E> {
    let (mut ports, mut tried) = (first, 1);
    loop {
        match start(ports)? {
            Start::Started(started) => return Ok(started),
            Start::Taken(said) if tried == TRIES => {
                return Err(E::from(format!(
                    "a port was taken on each of {TRIES} tries; the last start said:\n{said}"
                )));
            }
            Start::Taken(_) => {
                writeln!(
                    io::stderr(),
                    "a port of {ports:?} was taken; starting on others"
                )
                .map_err(|e| E::from(format!("saying a port was taken: {e}")))?;
                ports = free().map_err(|e| E::from(format!("drawing free ports: {e}")))?;
                tried += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn draws_as_many_ports_as_asked_each_one_different() {
        let ports = free::<16>().unwrap();
        let different: BTreeSet<u16> = ports.into_iter().collect();
        assert_eq!((different.len(), different.contains(&0)), (16, false));
    }

    #[test]
    fn calls_a_port_taken_only_on_the_daemons_address_in_use_line_for_that_port() {
        let said = [
            "bazhen can't listen on http://127.0.0.1:4100: Address already in use (os error 98)",
            "bazhen can't listen on http://127.0.0.1:4101: Address already in use (os error 98)",
            "bazhen can't listen on http://127.0.0.1:41000: Address already in use (os error 98)",
            "bazhen can't listen on http://127.0.0.1:4100: Permission denied (os error 13)",
            "bazhen can't listen on /home/run/bazhen.sock: Address already in use (os error 98)",
            "Port 4100 is already in use",
        ];
        assert_eq!(
            said.map(|said| taken(said, 4100)),
            [true, false, false, false, false, false]
        );
    }

    #[test]
    fn starts_on_the_ports_given_first_and_draws_none() {
        let mut given = Vec::new();
        let started = retrying([1, 2], |ports| {
            given.push(ports);
            Ok::<_, String>(Start::Started("up"))
        });
        assert_eq!((started, given), (Ok("up"), vec![[1, 2]]));
    }

    #[test]
    fn starts_again_on_ports_drawn_afresh_once_a_port_was_taken() {
        let mut given = Vec::new();
        let started = retrying([1], |ports| {
            given.push(ports);
            Ok::<_, String>(if given.len() == 1 {
                Start::Taken("taken".to_owned())
            } else {
                Start::Started("up")
            })
        });
        assert_eq!(
            (started, given.len(), given[0], given[1] == [1]),
            (Ok("up"), 2, [1], false)
        );
    }

    #[test]
    fn fails_with_what_the_last_start_said_once_every_try_found_a_port_taken() {
        let mut tries = 0;
        let started = retrying([1], |_| {
            tries += 1;
            Ok::<Start<()>, String>(Start::Taken(format!("taken on try {tries}")))
        });
        let said = started.unwrap_err();
        assert_eq!(
            (tries, said.ends_with("said:\ntaken on try 3")),
            (TRIES, true),
            "{said}"
        );
    }

    #[test]
    fn fails_at_once_on_a_start_that_failed_another_way() {
        let mut tries = 0;
        let started = retrying([1], |_| {
            tries += 1;
            Err::<Start<()>, _>("no build".to_owned())
        });
        assert_eq!((started, tries), (Err("no build".to_owned()), 1));
    }
}
