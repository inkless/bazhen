//! Who may reach the daemon over HTTP: the Host and Origin allowlists, and where a pass counts.
//! Pure: the HTTP layers apply them.

/// The daemon's own loopback name; it never listens anywhere else.
pub(crate) const LOOPBACK: &str = "127.0.0.1";

/// What a request may name as its Host, and the origins a browser may act from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Allowlists {
    /// Host header values accepted; anything else is refused as a DNS-rebinding defence.
    pub(crate) hosts: Vec<String>,
    pub(crate) origins: Vec<String>,
}

fn loopback(port: &str) -> [String; 2] {
    [format!("{LOOPBACK}:{port}"), format!("localhost:{port}")]
}

/// Who may reach the daemon: its own loopback address; the pages of each web dev server in
/// `dev_servers`, which keep their origin through its proxy, as origins only; and each external
/// origin the user configured, as a host and as an origin.
pub(crate) fn allowlists(port: u16, dev_servers: &[u16], external: &[String]) -> Allowlists {
    let own = loopback(&port.to_string());
    let web: Vec<String> = dev_servers
        .iter()
        .flat_map(|p| loopback(&p.to_string()))
        .collect();
    // An external origin is canonical (the config checks it), so its host is what follows the
    // scheme, its port included where it isn't the scheme's own.
    let external_hosts = external.iter().map(|origin| {
        origin
            .split_once("://")
            .map_or(origin.as_str(), |(_, host)| host)
            .to_owned()
    });
    Allowlists {
        hosts: own.iter().cloned().chain(external_hosts).collect(),
        origins: own
            .iter()
            .chain(web.iter())
            .map(|host| format!("http://{host}"))
            .chain(external.iter().cloned())
            .collect(),
    }
}

/// A request as the guard sees it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Arrival<'a> {
    pub(crate) host: Option<&'a str>,
    pub(crate) origin: Option<&'a str>,
    /// It changes state or opens a socket, rather than only reading.
    pub(crate) acting: bool,
    /// What it asks for, which matters at a local port that isn't the daemon's own.
    pub(crate) wants: Wants,
}

/// What a request asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wants {
    /// The page or a file of it, which hold no secret.
    Page,
    /// The API, which the pairing gate stands in front of.
    Api,
}

/// Why the guard refused a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    HostNotAllowed,
    OriginNotAllowed,
}

/// Why a request is refused, or `None` to admit it. A browser always sends Origin when it acts,
/// so a page elsewhere can't act through the user's browser; a request without one comes from a
/// local process, which the Host check and pairing govern.
///
/// A tunnel may end at any local port, so one that isn't the daemon's own serves the page and the
/// API too. Its Origin must be that very address: a name that only resolves here is never
/// `127.0.0.1` or `localhost`, and a page of another port has another Origin.
pub(crate) fn refusal(allow: &Allowlists, arrival: Arrival<'_>) -> Option<Refusal> {
    let host = arrival.host.unwrap_or_default();
    if allow.hosts.iter().any(|h| h == host) {
        return match arrival.origin {
            Some(origin) if arrival.acting && !allow.origins.iter().any(|o| o == origin) => {
                Some(Refusal::OriginNotAllowed)
            }
            _ => None,
        };
    }
    if !is_local(host) {
        return Some(Refusal::HostNotAllowed);
    }
    if arrival
        .origin
        .is_some_and(|origin| origin.strip_prefix("http://") != Some(host))
    {
        return Some(Refusal::OriginNotAllowed);
    }
    match arrival.wants {
        Wants::Page if arrival.acting => Some(Refusal::HostNotAllowed),
        Wants::Page | Wants::Api => None,
    }
}

/// Whether `host` is this computer by its loopback name, at any port.
fn is_local(host: &str) -> bool {
    let (name, port) = host.split_once(':').unwrap_or((host, "0"));
    (name == LOOPBACK || name == "localhost") && port.parse::<u16>().is_ok()
}

/// Whether what was given for a page of `bound` counts for a request to `host` from `origin`: at
/// that address itself, or at the daemon's own where a proxy in front of it names that instead.
pub(crate) fn counts_at(
    allow: &Allowlists,
    bound: &str,
    host: Option<&str>,
    origin: Option<&str>,
) -> bool {
    let host = host.unwrap_or_default();
    let itself = bound.split_once("://").is_some_and(|(_, at)| at == host);
    let behind_a_proxy = is_local(host)
        && allow.hosts.iter().any(|h| h == host)
        && allow.origins.iter().any(|o| o == bound);
    (itself || behind_a_proxy) && origin.is_none_or(|origin| origin == bound)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allow() -> Allowlists {
        Allowlists {
            hosts: vec!["127.0.0.1:7900".into()],
            origins: vec!["http://127.0.0.1:7900".into()],
        }
    }

    const HOST: Option<&str> = Some("127.0.0.1:7900");

    fn arrival<'a>(host: Option<&'a str>, origin: Option<&'a str>, acting: bool) -> Arrival<'a> {
        Arrival {
            host,
            origin,
            acting,
            wants: Wants::Api,
        }
    }

    #[test]
    fn admits_a_read_from_any_page_and_an_action_from_the_daemons_own_origin() {
        assert_eq!(
            [
                refusal(&allow(), arrival(HOST, Some("https://evil.example"), false)),
                refusal(&allow(), arrival(HOST, Some("http://127.0.0.1:7900"), true)),
            ],
            [None, None]
        );
    }

    #[test]
    fn refuses_an_action_from_another_origin_and_any_request_to_another_host() {
        assert_eq!(
            [
                refusal(&allow(), arrival(HOST, Some("https://evil.example"), true)),
                refusal(&allow(), arrival(Some("evil.example"), None, false)),
                refusal(&allow(), arrival(None, None, false)),
            ],
            [
                Some(Refusal::OriginNotAllowed),
                Some(Refusal::HostNotAllowed),
                Some(Refusal::HostNotAllowed)
            ]
        );
    }

    #[test]
    fn admits_an_action_from_a_local_process_that_sends_no_origin() {
        assert_eq!(refusal(&allow(), arrival(HOST, None, true)), None);
    }

    #[test]
    fn admits_the_daemons_own_loopback_address_and_nothing_else_by_default() {
        assert_eq!(
            allowlists(7900, &[], &[]),
            Allowlists {
                hosts: vec!["127.0.0.1:7900".into(), "localhost:7900".into()],
                origins: vec![
                    "http://127.0.0.1:7900".into(),
                    "http://localhost:7900".into()
                ],
            }
        );
    }

    #[test]
    fn lets_the_web_dev_servers_pages_act_through_its_proxy() {
        assert_eq!(
            allowlists(7900, &[7901], &[]).origins,
            [
                "http://127.0.0.1:7900",
                "http://localhost:7900",
                "http://127.0.0.1:7901",
                "http://localhost:7901"
            ]
        );
    }

    #[test]
    fn lets_each_dev_servers_pages_act_on_its_own_port_only_and_never_as_a_host() {
        let dev = allowlists(7900, &[7901, 7903], &[]);
        let acting =
            |host: Option<&str>, origin: &str| refusal(&dev, arrival(host, Some(origin), true));
        assert_eq!(
            [
                acting(HOST, "http://127.0.0.1:7903"),
                acting(HOST, "http://localhost:7903"),
                acting(HOST, "http://127.0.0.1:7901"),
                acting(HOST, "http://127.0.0.1:7904"),
                acting(HOST, "http://127.0.0.1:7902"),
                acting(HOST, "https://127.0.0.1:7903"),
                acting(HOST, "http://evil.example:7903"),
                acting(HOST, "http://127.0.0.1:79030"),
                acting(Some("127.0.0.1:7903"), "http://127.0.0.1:7901"),
            ],
            [
                None,
                None,
                None,
                Some(Refusal::OriginNotAllowed),
                Some(Refusal::OriginNotAllowed),
                Some(Refusal::OriginNotAllowed),
                Some(Refusal::OriginNotAllowed),
                Some(Refusal::OriginNotAllowed),
                Some(Refusal::OriginNotAllowed),
            ]
        );
    }

    #[test]
    fn admits_an_external_origin_as_a_host_and_as_an_origin_exactly_as_configured() {
        let external = allowlists(
            7900,
            &[],
            &[
                "https://bazhen.example.com".into(),
                "http://box.ts.net:8080".into(),
            ],
        );
        let host = Some("bazhen.example.com");
        assert_eq!(
            [
                refusal(
                    &external,
                    arrival(host, Some("https://bazhen.example.com"), true)
                ),
                refusal(
                    &external,
                    arrival(host, Some("http://bazhen.example.com"), true)
                ),
                refusal(&external, arrival(Some("other.example.com"), None, false)),
                refusal(&external, arrival(Some("box.ts.net:8080"), None, false)),
            ],
            [
                None,
                Some(Refusal::OriginNotAllowed),
                Some(Refusal::HostNotAllowed),
                None
            ]
        );
    }

    #[test]
    fn serves_the_page_and_the_api_at_any_local_port_to_that_page_alone() {
        let own = "http://127.0.0.1:17955";
        let at = |host: &str, origin: Option<&str>, acting, wants| {
            let arrival = Arrival {
                host: Some(host),
                origin,
                acting,
                wants,
            };
            refusal(&allow(), arrival)
        };
        assert_eq!(
            [
                at("127.0.0.1:17955", None, false, Wants::Page),
                at("localhost", None, false, Wants::Page),
                at("127.0.0.1:17955", Some(own), true, Wants::Api),
                at("127.0.0.1:17955", None, false, Wants::Api),
                at("127.0.0.1:17955", None, true, Wants::Page),
            ],
            [None, None, None, None, Some(Refusal::HostNotAllowed)]
        );
        // Another page, by its Origin, or by a name that only leads here.
        for (host, origin) in [
            ("127.0.0.1:17955", "http://127.0.0.1:5173"),
            ("127.0.0.1:17955", "http://localhost:17955"),
            ("127.0.0.1:17955", "https://127.0.0.1:17955"),
            ("127.0.0.1:7900", own),
        ] {
            assert_eq!(
                at(host, Some(origin), true, Wants::Api),
                Some(Refusal::OriginNotAllowed),
                "{host} {origin}"
            );
        }
        for host in [
            "evil.example:17955",
            "127.0.0.1.evil.example:17955",
            "127.0.0.1:x",
            "127.0.0.2:17955",
            "",
        ] {
            assert_eq!(
                at(host, None, false, Wants::Page),
                Some(Refusal::HostNotAllowed),
                "{host}"
            );
        }
    }

    #[test]
    fn counts_a_pass_only_at_its_own_address_or_behind_a_proxy_that_names_the_daemons() {
        let allow = allowlists(7900, &[7901], &["https://bazhen.example.com".into()]);
        let outside = "https://bazhen.example.com";
        let tunnel = "http://127.0.0.1:17955";
        let at = |bound: &str, host: &str, origin: Option<&str>| {
            counts_at(&allow, bound, Some(host), origin)
        };
        assert_eq!(
            [
                at(outside, "bazhen.example.com", None),
                at(outside, "bazhen.example.com", Some(outside)),
                at(outside, "127.0.0.1:7900", Some(outside)),
                at("http://127.0.0.1:7901", "127.0.0.1:7900", None),
                at(tunnel, "127.0.0.1:17955", Some(tunnel)),
            ],
            [true; 5]
        );
        assert_eq!(
            [
                at(tunnel, "127.0.0.1:7900", None),
                at(tunnel, "127.0.0.1:17956", None),
                at(tunnel, "bazhen.example.com", None),
                at(tunnel, "127.0.0.1:17955", Some("http://127.0.0.1:5173")),
                at(outside, "127.0.0.1:17955", None),
            ],
            [false; 5]
        );
    }
}
