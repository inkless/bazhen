//! How a task that ended without an answer is told. A panic's message can hold whatever the task
//! held, a person's typed text among it, and tokio's `JoinError` formats the whole message in its
//! `Display` and its `Debug`, which `bazhen-panic`'s hook never sees. A join error is told by
//! kind alone, and never formatted.

use tokio::task::JoinError;

/// What a task did, from its join error: it `panicked` or `was cancelled`.
pub(crate) fn ended(err: &JoinError) -> &'static str {
    if err.is_panic() {
        "panicked"
    } else {
        "was cancelled"
    }
}

/// What a task did as a sentence of its own, where the caller has no more to say of it.
pub(crate) fn said(err: &JoinError) -> String {
    format!("a task {}", ended(err))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::runtime;

    fn tasks() -> tokio_util::task::TaskTracker {
        tokio_util::task::TaskTracker::new()
    }

    const SECRET: &str = "typed-secret-4417";

    #[test]
    fn tells_a_panic_by_its_kind_and_never_by_its_message() {
        runtime().block_on(async {
            let err = tasks()
                .spawn(async { panic!("typed {SECRET}") })
                .await
                .unwrap_err();
            assert!(
                format!("{err}").contains(SECRET),
                "the control: tokio tells it"
            );
            assert_eq!(ended(&err), "panicked");
            assert_eq!(said(&err), "a task panicked");
        });
    }

    #[test]
    fn tells_an_aborted_task_as_cancelled() {
        runtime().block_on(async {
            let task = tasks().spawn(std::future::pending::<()>());
            task.abort();
            assert_eq!(ended(&task.await.unwrap_err()), "was cancelled");
        });
    }
}
