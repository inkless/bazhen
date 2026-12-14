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
        alone: snapshot.launch_prompt(None),
        launch,
        mail: Box::new(move |task, role| mailing.role_mail(task, role)),
    }
}
