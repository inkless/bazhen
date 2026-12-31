//! What the work layer ships that the daemon's tests stand in for: the core's own tests can't
//! build the work layer.

/// What an agent launched with no prompt of its own is told, short, as a daemon the work layer
/// words it for tells it: the core's own tests can't build the work layer.
pub(crate) fn told() -> crate::promised::Told {
    crate::promised::Told::new(|labels| {
        let role = labels.iter().find(|(key, _)| key.as_str() == "role");
        role.map_or_else(
            || "fleet".to_owned(),
            |(_, role)| format!("fleet, then {}", role.as_str()),
        )
    })
}

/// The wording of one agent's message to another that the work layer ships, as a daemon given it
/// by the work layer words it: the core's own tests can't build the work layer.
pub(crate) fn mail() -> crate::promised::WordMail {
    crate::promised::WordMail::new(|| crate::promised::MailWording::new(word))
}

/// The shipped wording of one agent's message to another, as `mail` gives it.
fn word(mail: &crate::promised::PeerMail<'_>) -> String {
    use bazhen_protocol::text::{literal, quote_note};

    use crate::promised::PeerPlace;
    let from = mail.from;
    let (place, to) = match mail.place {
        PeerPlace::Here { harness, cwd } => {
            (format!("{harness}, {}", literal(cwd)), from.to_string())
        }
        PeerPlace::Away { on } => (format!("on the computer {on}"), format!("{from} --on {on}")),
    };
    let sender = if mail.name.is_empty() {
        format!("agent {from} ({place})")
    } else {
        format!("{} ({from}, {place})", mail.name)
    };
    format!(
        "From {sender}. If it needs an answer: bazhen agents send {to} \"<answer>\"\n\n\
         Its message, each line quoted:\n{}",
        quote_note(mail.body)
    )
}
