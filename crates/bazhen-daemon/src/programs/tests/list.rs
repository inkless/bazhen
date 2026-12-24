//! `answers.toml`, confirmed as a program is: who is asked while a device's confirmation stands.

use super::*;

const LIST: &str = "[permissions]\nask = [\"me for 45m\", \"no\"]\n";
const NO_LIMIT: &str = "[permissions]\nask = [\"me\"]\n";

fn minutes(minutes: u64) -> Asks {
    Asks {
        no_after: Some(Duration::from_mins(minutes)),
    }
}

impl Fixture {
    fn list(&self) -> PathBuf {
        self.dir.path().join("home/config").join(ANSWERS_FILE)
    }

    fn write_list(&self, text: &str) {
        std::fs::create_dir_all(self.list().parent().unwrap()).unwrap();
        std::fs::write(self.list(), text).unwrap();
    }

    fn offer_list(&self) -> Result<ProgramOffer, ProgramError> {
        self.rt
            .block_on(self.programs.offer(&self.store, ANSWERS_FILE.to_owned()))
    }

    fn confirm_list(&self) {
        let digest = self.offer_list().unwrap().digest;
        let (name, phone) = (ANSWERS_FILE.to_owned(), self.phone.clone());
        self.rt
            .block_on(self.programs.confirm(&self.store, name, digest, phone))
            .unwrap();
    }

    /// Changes the list's row in the database by `set`, given `values`.
    fn damage(&self, set: &str, values: [String; 2]) {
        let sql = format!("UPDATE program_confirmations SET {set}");
        self.rt
            .block_on(self.store.run(move |store| {
                store.write(|w| {
                    w.connection()
                        .execute(&sql, values)
                        .map_err(bazhen_store::AppendError::from)
                })
            }))
            .unwrap()
            .unwrap();
    }

    fn asks(&self) -> Asks {
        self.rt.block_on(asks(&self.store, self.programs.asked()))
    }
}

#[test]
fn a_list_holds_from_its_confirmation_to_its_stop_whatever_becomes_of_the_file() {
    let w = Fixture::plain("list-in-force");
    let mut held = vec![w.asks()];
    w.write_list(LIST);
    held.push(w.asks());
    w.confirm_list();
    held.push(w.asks());
    for text in [NO_LIMIT, "ask"] {
        w.write_list(text);
        held.push(w.asks());
    }
    std::fs::remove_file(w.list()).unwrap();
    held.push(w.asks());
    let (name, phone) = (ANSWERS_FILE.to_owned(), w.phone.clone());
    w.rt.block_on(w.programs.stop(&w.store, name, phone))
        .unwrap();
    held.push(w.asks());
    assert_eq!(held, [30, 30, 45, 45, 45, 45, 30].map(minutes));
}

#[test]
fn a_list_is_offered_with_what_it_means_beside_what_was_confirmed() {
    let w = Fixture::plain("list-offer");
    w.write_list(LIST);
    w.confirm_list();
    w.write_list(NO_LIMIT);
    let offer = w.offer_list().unwrap();
    let text = |text: &str, means: &str| ProgramText {
        file: "~/config/answers.toml".to_owned(),
        time_limit_seconds: 0,
        text: text.to_owned(),
        means: Some(format!(
            "{means} Questions go to whoever gave the task for 15 minutes, then come to you."
        )),
    };
    assert_eq!(
        (offer.now, offer.confirmed),
        (
            text(
                NO_LIMIT,
                "A permission request is asked of you until you answer."
            ),
            Some(text(
                LIST,
                "A permission request is asked of you. After 45 minutes the answer is no."
            ))
        )
    );
}

#[test]
fn a_list_that_cant_be_carried_out_is_refused_by_its_key_and_a_projects_own_by_its_path() {
    let w = Fixture::plain("list-refused");
    let refused = || w.offer_list().unwrap_err().to_string();
    let none = refused();
    w.write_list("[permissions]\nask = [\"lead\"]\n");
    let wrong = refused();
    w.write_list("[permissions]\n# \u{202e}\n");
    let hidden = refused();
    w.write_list(LIST);
    let project = w.dir.path().join("home/config/projects/shop");
    std::fs::create_dir_all(&project).unwrap();
    let without_its_own = w.offer_list().is_ok();
    std::fs::write(project.join(ANSWERS_FILE), LIST).unwrap();
    assert_eq!(
        (without_its_own, [none, wrong, hidden, refused()]),
        (
            true,
            [
                "there is no answers.toml",
                "answers.toml can't be confirmed: permissions.ask[0]: only \"me\", \"me for 30m\" \
                 and \"no\" can be listed yet",
                "answers.toml can't be confirmed: line 2 holds a character that doesn't show: \
                 U+202E",
                "answers.toml can't be confirmed: projects/shop/answers.toml: a project can't \
                 have its own yet",
            ]
            .map(str::to_owned)
        )
    );
}

#[test]
fn a_confirmed_list_is_neither_copied_to_be_run_nor_tried() {
    let w = Fixture::plain("list-not-run");
    w.write_list(LIST);
    w.confirm_list();
    let tried =
        w.rt.block_on(w.programs.try_now(&w.store, ANSWERS_FILE.to_owned()));
    assert!(matches!(tried, Err(ProgramError::NotAProgram(_))));
    assert!(!w.dir.path().join("programs").exists());
}

#[test]
fn a_confirmed_list_changed_in_the_database_no_longer_holds() {
    let w = Fixture::plain("list-altered");
    w.write_list(LIST);
    w.confirm_list();
    let before = w.asks();
    w.damage(
        "text = ?, name = ?",
        [NO_LIMIT, ANSWERS_FILE].map(str::to_owned),
    );
    assert_eq!((before, w.asks()), (minutes(45), minutes(30)));
}

#[test]
fn a_confirmed_list_that_cant_be_read_or_understood_leaves_the_default() {
    let w = Fixture::plain("list-unread");
    w.write_list(NO_LIMIT);
    w.confirm_list();
    let before = w.asks();
    let later = "[permissions]\nask = [\"lead\"]\n".to_owned();
    w.damage("sha256 = ?, text = ?", [sha256_hex(&later), later]);
    let not_understood = w.asks();
    let text = NO_LIMIT.to_owned();
    w.damage(
        "sha256 = ?, text = ?, time_limit_seconds = -1",
        [sha256_hex(&text), text],
    );
    assert_eq!(
        [before, not_understood, w.asks()],
        [Asks { no_after: None }, minutes(30), minutes(30)]
    );
}

#[test]
fn a_list_for_what_agents_ask_leaves_the_permission_requests_to_theirs() {
    let w = Fixture::plain("list-layers");
    w.write_list(&format!("{LIST}[questions]\nask = [\"lead\"]\n"));
    w.confirm_list();
    let means = w.offer_list().unwrap().now.means.unwrap();
    assert_eq!(w.asks(), minutes(45));
    assert!(
        means.contains("After 45 minutes the answer is no. Questions go to whoever gave the task"),
        "{means}"
    );
}
