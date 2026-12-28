//! How one agent's message to another is worded, from the config folder's `prompts/agent-mail.md`
//! or else Bazhen's own, read again as the file changes.

use std::path::Path;

use bazhen_daemon::layer::{MailWording, PeerPlace, WordMail};
use bazhen_work_config::{AgentMail, MailPlace};

/// What words agents' mail to each other from the config folder `config`: each wording reads the
/// folder once, as it is taken, and words from that copy.
pub(crate) fn word(config: &Path) -> WordMail {
    let config = crate::config::at(config);
    WordMail::new(move || {
        let now = config.current();
        MailWording::new(move |mail| {
            now.agent_mail(&AgentMail {
                from: mail.from.as_str(),
                name: mail.name,
                place: match mail.place {
                    PeerPlace::Here { harness, cwd } => MailPlace::Here { harness, cwd },
                    PeerPlace::Away { on } => MailPlace::Away { on },
                },
                body: mail.body,
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use bazhen_daemon::layer::{AgentId, ComputerName, PeerMail};

    use super::*;

    /// A folder of the test's own, removed when it is dropped, whether the test passed or not.
    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn words_agents_mail_from_the_folder_s_file_as_it_was_when_taken_or_else_bazhen_s_own() {
        let folder =
            Folder(std::env::temp_dir().join(format!("bz-work-mail-{}", std::process::id())));
        let config = &folder.0;
        let word = word(config);
        let from = AgentId::parse("agent_0190a1b2c3d47abc8def0123456789a1").unwrap();
        let mail = PeerMail {
            from: &from,
            name: "ada",
            place: PeerPlace::Here {
                harness: "codex",
                cwd: "/w",
            },
            body: "hi",
        };
        let own = word.now().word(&mail);
        let mac = ComputerName::parse("mac").unwrap();
        let away = word.now().word(&PeerMail {
            place: PeerPlace::Away { on: &mac },
            ..mail
        });
        assert!(away.contains("on the computer mac)"), "{away}");
        std::fs::create_dir_all(config.join("prompts")).unwrap();
        std::fs::write(
            config.join("prompts/agent-mail.md"),
            "{{sender}}: {{message}}\n",
        )
        .unwrap();
        let taken = word.now();
        let first = taken.word(&mail);
        std::fs::write(
            config.join("prompts/agent-mail.md"),
            "{{message}}, said {{sender}}\n",
        )
        .unwrap();
        assert_eq!(
            (
                own.starts_with("From ada ("),
                first,
                word.now().word(&mail),
                taken.word(&mail),
            ),
            (
                true,
                format!("ada ({from}, codex, \"/w\"): > hi"),
                format!("> hi, said ada ({from}, codex, \"/w\")"),
                format!("ada ({from}, codex, \"/w\"): > hi"),
            )
        );
    }
}
