//! Bazhen's messages to the agent, as the daemon hands them to the wait the starter holds: a JSON
//! list of the prompts opencode's server is asked to take.

use serde_json::Value;

use crate::api::{Api, ApiError};

/// opencode keeps one prompt of an id, and says so of one it was given in another session.
const HAS_IT: u16 = 409;

/// Gives opencode each prompt of `handed` for `session`, in order, and answers the ids of those it
/// has now. The daemon hands one that is left out over again, by the same id.
pub(crate) fn hand(api: &Api, session: &str, handed: &[u8]) -> Vec<String> {
    let Ok(Value::Array(prompts)) = bazhen_json::from_slice(handed) else {
        return Vec::new();
    };
    let path = format!("/api/session/{session}/prompt");
    prompts
        .iter()
        .filter_map(|prompt| {
            let id = prompt.get("id")?.as_str()?;
            match api.post(&path, prompt) {
                Ok(_) | Err(ApiError::Status { status: HAS_IT, .. }) => Some(id.to_owned()),
                Err(_) => None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    use std::thread;

    use bazhen_client::framing::split_head;
    use serde_json::json;

    use super::*;

    /// Answers one request for each of `statuses`, in turn, with none where it is empty: what each
    /// asked for, and its body.
    fn asked_of(statuses: &'static [&str], ask: impl FnOnce(&Api)) -> Vec<(String, Value)> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::new(listener.local_addr().unwrap(), "secret");
        let server = thread::spawn(move || {
            let one = |status: &&str| {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = Vec::new();
                let mut chunk = [0; 4096];
                loop {
                    let n = stream.read(&mut chunk).unwrap();
                    request.extend_from_slice(&chunk[..n]);
                    let Some((head, body)) = split_head(&request) else {
                        continue;
                    };
                    let Ok(body) = serde_json::from_slice(body) else {
                        continue;
                    };
                    if !status.is_empty() {
                        write!(stream, "HTTP/1.1 {status}\r\nContent-Length: 2\r\n\r\n{{}}")
                            .unwrap();
                    }
                    let line = head.lines().next().unwrap().to_owned();
                    return (line, body);
                }
            };
            statuses.iter().map(one).collect()
        });
        ask(&api);
        server.join().unwrap()
    }

    fn prompt(id: &str) -> Value {
        json!({ "id": id, "text": format!("text of {id}"), "delivery": "steer" })
    }

    #[test]
    fn gives_opencode_each_prompt_as_it_was_handed_and_tells_which_it_has() {
        let prompts = ["msg_1", "msg_2", "msg_3", "msg_4", "msg_5"].map(prompt);
        let statuses = &["200 OK", "404 Not Found", "409 Conflict", "", "200 OK"];
        let mut took = Vec::new();
        let asked = asked_of(statuses, |api| {
            took = hand(api, "ses_one", json!(prompts).to_string().as_bytes());
        });
        let line = "POST /api/session/ses_one/prompt HTTP/1.1";
        assert_eq!(asked, prompts.map(|prompt| (line.to_owned(), prompt)));
        assert_eq!(took, ["msg_1", "msg_3", "msg_5"]);
    }

    #[test]
    fn asks_nothing_for_what_is_no_list_of_prompts() {
        let asked = asked_of(&[], |api| {
            for handed in ["", "hello", "{}", r#"[1, {}, {"id": 2}]"#] {
                assert!(
                    hand(api, "ses_one", handed.as_bytes()).is_empty(),
                    "{handed}"
                );
            }
        });
        assert_eq!(asked, []);
    }
}
