//! The roles in force and the prompts agents are told, read from the config folder by
//! bazhen-work-config and handed to the core, which launches agents and runs the task commands by
//! them until the work layer runs those itself.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use bazhen_daemon::{ReadNow, RolesNow};
use bazhen_work_config::{Config, Snapshot};

/// What reads the roles in force from the config folder `config`: read again as its files change,
/// and composed again only then.
pub(crate) fn read(config: &Path) -> ReadNow {
    let config = Config::new(Some(config.to_owned()));
    let last: Mutex<Option<(Arc<Snapshot>, Arc<RolesNow>)>> = Mutex::new(None);
    Arc::new(move || {
        let snapshot = config.current();
        let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((seen, now)) = last.as_ref()
            && Arc::ptr_eq(seen, &snapshot)
        {
            return Arc::clone(now);
        }
        let now = Arc::new(now_of(&snapshot));
        *last = Some((snapshot, Arc::clone(&now)));
        now
    })
}

/// The core's view of `snapshot`: its roles and problems, and its prompts composed.
fn now_of(snapshot: &Arc<Snapshot>) -> RolesNow {
    let book = snapshot.book().clone();
    let launch = book
        .roles()
        .iter()
        .map(|role| (role.key.clone(), snapshot.launch_prompt(Some(&role.key))))
        .collect();
    let mailing = Arc::clone(snapshot);
    RolesNow {
        book,
        problems: snapshot.problems().to_vec(),
        notices: snapshot.notices().to_vec(),
        alone: snapshot.launch_prompt(None),
        launch,
        mail: Box::new(move |task, role| mailing.role_mail(task, role)),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A folder of the test's own, removed when it is dropped, whether the test passed or not.
    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn gives_the_core_the_roles_problems_notices_and_prompts_of_the_config_folder_as_read() {
        let folder =
            Folder(std::env::temp_dir().join(format!("bz-work-roles-{}", std::process::id())));
        let config = &folder.0;
        std::fs::create_dir_all(config.join("prompts")).unwrap();
        std::fs::write(config.join("prompts/role.md"), "{{fleet}} as {{title}}\n").unwrap();
        std::fs::write(config.join("prompts/role-mail.md"), "{{task}}: {{title}}\n").unwrap();
        let read = read(config);
        let now = read();
        let role = |key: &str| {
            now.book
                .roles()
                .iter()
                .find(|role| role.key.as_str() == key)
                .unwrap()
        };
        let lead = &now.launch[&role("lead").key];
        let told = (
            now.notices
                .iter()
                .map(|n| format!("{}: {}", n.file, n.problem))
                .collect::<Vec<_>>(),
            lead.starts_with(&now.alone) && lead.ends_with(" as Lead"),
            (now.mail)("t1", role("worker")),
        );
        let again = Arc::ptr_eq(&now, &read());
        assert_eq!(
            (told, again),
            (
                (
                    vec![
                        "prompts/role.md: it leaves out {{prompt}}, which Bazhen's own fills in; \
                         it is used as written"
                            .to_owned(),
                        "prompts/role-mail.md: it leaves out {{prompt}}, which Bazhen's own fills \
                         in; it is used as written"
                            .to_owned(),
                    ],
                    true,
                    "t1: Worker".to_owned(),
                ),
                true
            )
        );
    }
}
