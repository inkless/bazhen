//! What the work layer ships that the daemon's tests stand in for: the core's own tests can't
//! build the work layer.

/// What an agent launched with no prompt of its own is told, short, as a daemon the work layer
/// words it for tells it: the core's own tests can't build the work layer.
pub(crate) fn told() -> crate::layer::Told {
    crate::layer::Told::new(|labels| {
        let role = labels.iter().find(|(key, _)| key.as_str() == "role");
        role.map_or_else(
            || "fleet".to_owned(),
            |(_, role)| format!("fleet, then {}", role.as_str()),
        )
    })
}

/// The wording of one agent's message to another that the work layer ships, as a daemon given it
/// by the work layer words it: the core's own tests can't build the work layer.
pub(crate) fn mail() -> crate::layer::WordMail {
    crate::layer::WordMail::new(|| crate::layer::MailWording::new(word))
}

/// The shipped wording of one agent's message to another, as `mail` gives it.
fn word(mail: &crate::layer::PeerMail<'_>) -> String {
    use bazhen_protocol::text::{literal, quote_note};
    let (from, cwd) = (mail.from, literal(mail.cwd));
    let sender = if mail.name.is_empty() {
        format!("agent {from} ({}, {cwd})", mail.harness)
    } else {
        format!("{} ({from}, {}, {cwd})", mail.name, mail.harness)
    };
    let to = mail.to.map_or_else(String::new, |to| format!(" {to}"));
    format!(
        "From {sender}. If it needs an answer: bazhen agents send {from} \"<answer>\"\n\n\
         Its message{to}, each line quoted:\n{}",
        quote_note(mail.body)
    )
}
