//! Who may reach the daemon over HTTP: the Host and Origin allowlists, and when a request must
//! come from a paired device. Pure: the HTTP layers apply them.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};

use bazhen_protocol::text::{is_js_space, trim};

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

/// What a request asks for, and whether it brings a proof with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wants {
    /// The page or a file of it, which hold no secret.
    Page,
    /// The API, with a pass or a ticket, or on a route whose request is itself the proof.
    Proven,
    /// The API, with neither.
    Api,
}

/// Why the guard refused a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    HostNotAllowed,
    OriginNotAllowed,
    /// It came by another local port, as a tunnel's end is, and brings no proof.
    Unpaired,
}

/// Why a request is refused, or `None` to admit it. A browser always sends Origin when it acts,
/// so a page elsewhere can't act through the user's browser; a request without one comes from a
/// local process, which the Host check and pairing govern.
///
/// A tunnel may end at any local port, so one that isn't the daemon's own serves the page, and the
/// API to a request that proves itself. Its Origin must be that very address: a name that only
/// resolves here is never `127.0.0.1` or `localhost`, and a page of another port has another Origin.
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
        Wants::Page | Wants::Proven => None,
        Wants::Api => Some(Refusal::Unpaired),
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

/// The headers a proxy adds on its way through; a browser on this computer sends none of them.
pub(crate) const FORWARDING: [&str; 6] = [
    "x-forwarded-for",
    "forwarded",
    "via",
    "x-real-ip",
    "x-forwarded-host",
    "x-forwarded-proto",
];

/// Whether a proxy's headers say that the request came from this computer: they name at least one
/// address, and each is `ours`. One that can't be read is another computer's, as is no address.
pub(crate) fn from_this_computer(
    x_forwarded_for: Option<&str>,
    forwarded: Option<&str>,
    x_real_ip: Option<&str>,
    ours: impl Fn(IpAddr) -> bool,
) -> bool {
    let mut named = x_forwarded_for
        .into_iter()
        .chain(x_real_ip)
        .flat_map(|list| list.split(','))
        .chain(forwarded_for(forwarded.unwrap_or_default()))
        .map(bare_address)
        .filter(|address| !address.is_empty())
        .peekable();
    named.peek().is_some()
        && named.all(|address| {
            address == "localhost"
                || address
                    .parse::<IpAddr>()
                    .is_ok_and(|address| ours(address.to_canonical()))
        })
}

/// Whether `address` is one of this computer's: a loopback one, or one a socket can be bound to.
pub(crate) fn is_ours(address: IpAddr) -> bool {
    let family = if address.is_ipv4() { "ipv4" } else { "ipv6" };
    let any = std::fs::read_to_string(format!("/proc/sys/net/{family}/ip_nonlocal_bind"))
        .is_ok_and(|on| on.trim() == "1");
    is_ours_where(address, any)
}

/// The same, where `any` says whether the system binds a socket to an address of any computer:
/// that it could be bound says nothing then.
fn is_ours_where(address: IpAddr, any: bool) -> bool {
    if address.is_loopback() {
        return true;
    }
    let is_a_computers = !address.is_unspecified()
        && !address.is_multicast()
        && address != IpAddr::V4(Ipv4Addr::BROADCAST);
    !any && is_a_computers && UdpSocket::bind((address, 0)).is_ok()
}

/// Each `for=` value in a `Forwarded` header, as `/for=("[^"]*"|[^;,\s]*)/gi` finds them: a
/// quoted string whole, or what runs up to the next `;`, `,` or white space as JavaScript's `\s`
/// takes it, which isn't U+0085.
fn forwarded_for(header: &str) -> impl Iterator<Item = &str> {
    let lower = header.to_ascii_lowercase();
    let mut values = Vec::new();
    let mut from = 0;
    while let Some(at) = lower.get(from..).and_then(|rest| rest.find("for=")) {
        let start = from + at + "for=".len();
        let rest = header.get(start..).unwrap_or_default();
        let quoted = rest
            .strip_prefix('"')
            .and_then(|inner| inner.find('"'))
            .map(|close| close + 2);
        let len = quoted.unwrap_or_else(|| {
            rest.find(|c: char| c == ';' || c == ',' || is_js_space(c))
                .unwrap_or(rest.len())
        });
        values.push(rest.get(..len).unwrap_or_default());
        from = start + len;
    }
    values.into_iter()
}

/// An address without the white space JavaScript's `trim` takes off, and the quotes, brackets and
/// port a header may wrap it in.
fn bare_address(raw: &str) -> String {
    let trimmed = trim(raw);
    let unquoted = trimmed.strip_prefix('"').unwrap_or(trimmed);
    let unquoted = unquoted.strip_suffix('"').unwrap_or(unquoted);
    if let Some(inner) = bracketed(unquoted) {
        return inner.to_ascii_lowercase();
    }
    v4_without_port(unquoted)
        .unwrap_or(unquoted)
        .to_ascii_lowercase()
}

/// `[address]` or `[address]:port`: the address.
fn bracketed(text: &str) -> Option<&str> {
    let (inner, after) = text.strip_prefix('[')?.split_once(']')?;
    let port_ok = after.is_empty()
        || after
            .strip_prefix(':')
            .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    (!inner.is_empty() && port_ok).then_some(inner)
}

/// `a.b.c.d:port`, each part digits: the address.
fn v4_without_port(text: &str) -> Option<&str> {
    let (address, port) = text.rsplit_once(':')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (digits(port) && is_dotted_digits(address)).then_some(address)
}

/// Four dot-separated runs of digits, of any length, as `\d+\.\d+\.\d+\.\d+` matches.
fn is_dotted_digits(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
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
    fn serves_the_page_at_any_local_port_and_the_api_there_only_to_what_proves_itself() {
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
                at("127.0.0.1:17955", Some(own), true, Wants::Proven),
                at("127.0.0.1:17955", None, false, Wants::Api),
                at("127.0.0.1:17955", Some(own), true, Wants::Api),
                at("127.0.0.1:17955", None, true, Wants::Page),
            ],
            [
                None,
                None,
                None,
                Some(Refusal::Unpaired),
                Some(Refusal::Unpaired),
                Some(Refusal::HostNotAllowed),
            ]
        );
        // Another page, by its Origin, or by a name that only leads here.
        for (host, origin) in [
            ("127.0.0.1:17955", "http://127.0.0.1:5173"),
            ("127.0.0.1:17955", "http://localhost:17955"),
            ("127.0.0.1:17955", "https://127.0.0.1:17955"),
            ("127.0.0.1:7900", own),
        ] {
            assert_eq!(
                at(host, Some(origin), true, Wants::Proven),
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

    /// Whether these headers say this computer sent the request, 192.168.1.5 being its own address.
    fn via(xff: Option<&str>, forwarded: Option<&str>) -> bool {
        from_this_computer(xff, forwarded, None, |address| {
            address.is_loopback() || address == IpAddr::from([192, 168, 1, 5])
        })
    }

    #[test]
    fn knows_a_proxys_request_for_this_computers_when_every_address_named_is_its_own() {
        assert_eq!(
            [
                via(Some("127.0.0.1"), None),
                via(Some("127.0.0.1, ::1"), None),
                via(Some("192.168.1.5"), None),
                via(Some("localhost"), Some("for=127.0.0.1")),
                via(None, Some("for=\"[::1]:80\"")),
                via(Some("::ffff:127.0.0.1"), None),
                via(Some("127.0.0.1:8080"), None),
            ],
            [true; 7]
        );
        let real_ip = |ip| from_this_computer(None, None, Some(ip), |ip| ip.is_loopback());
        assert_eq!(
            [real_ip("127.0.0.1"), real_ip("192.168.1.30")],
            [true, false]
        );
    }

    #[test]
    fn takes_a_proxys_request_for_another_computers_once_any_address_is_or_none_can_be_read() {
        assert_eq!(
            [
                via(Some("192.168.1.30"), None),
                via(Some("192.168.1.30, 127.0.0.1"), None),
                via(Some("127.0.0.1, 2001:db8::5"), None),
                via(None, Some("for=\"[2001:db8::5]:4711\";proto=https")),
                via(None, Some("for=192.168.1.30:51000, for=127.0.0.1")),
                via(None, Some("For=10.0.0.1")),
                via(None, Some("for=unknown")),
                via(None, Some("proto=https")),
                via(Some(""), None),
                via(None, None),
            ],
            [false; 10]
        );
    }

    #[test]
    fn knows_its_own_addresses_from_others_and_from_those_no_computer_has() {
        let is = |address: &str| is_ours(address.parse().unwrap());
        assert_eq!([is("127.0.0.1"), is("127.8.8.8"), is("::1")], [true; 3]);
        // 192.0.2.1 and 2001:db8::1 are kept for documents, so no computer has them.
        for other in [
            "192.0.2.1",
            "2001:db8::1",
            "0.0.0.0",
            "::",
            "224.0.0.1",
            "255.255.255.255",
        ] {
            assert!(!is(other), "{other}");
        }
    }

    #[test]
    fn takes_no_address_for_its_own_by_binding_it_where_the_system_binds_any() {
        // Which address it would send from: nothing is sent.
        let routed = |to: &str| {
            let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
            socket.connect(to).ok()?;
            Some(socket.local_addr().ok()?.ip())
        };
        // A computer on no network has none but its loopback ones, which are its own regardless.
        if let Some(own) = routed("192.0.2.1:9").filter(|own| !own.is_loopback()) {
            assert_eq!(
                [false, true].map(|any| is_ours_where(own, any)),
                [true, false]
            );
        }
        assert!(is_ours_where(IpAddr::V4(Ipv4Addr::LOCALHOST), true));
    }
}
