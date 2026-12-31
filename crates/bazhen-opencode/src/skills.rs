//! The person's skills, for an opencode server of one agent's own: a folder of them beside those its
//! settings name.

use serde_json::{Map, Value};

/// The variable opencode takes settings from beside its files', which the person may set too.
pub(crate) const SETTINGS: &str = "OPENCODE_CONFIG_CONTENT";

/// The list of folders opencode looks for skills in.
const SKILLS: &str = "skills";

/// What [`SETTINGS`] says for a server that looks in `folder` too, or none, where the person's own
/// value stays as it is: see [`beside`].
pub(crate) fn settings(folder: &str) -> Option<String> {
    beside(std::env::var_os(SETTINGS).as_deref(), folder)
}

/// `own`, the person's value, with `folder` added to the folders it names. None where it can't be
/// added to: it isn't JSON, which opencode may read all the same, or names its skills another way.
fn beside(own: Option<&std::ffi::OsStr>, folder: &str) -> Option<String> {
    let mut settings = match own {
        None => Map::new(),
        Some(own) if own.is_empty() => Map::new(),
        Some(own) => match serde_json::from_str(own.to_str()?) {
            Ok(Value::Object(settings)) => settings,
            _ => return None,
        },
    };
    let folders = settings
        .entry(SKILLS)
        .or_insert_with(|| Value::Array(Vec::new()));
    folders.as_array_mut()?.push(folder.into());
    Some(Value::Object(settings).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_the_folder_to_what_the_person_set_and_leaves_alone_what_it_cant_add_to() {
        let given = |own: Option<&str>| beside(own.map(AsRef::as_ref), "/state/named");
        let ours = Some(r#"{"skills":["/state/named"]}"#.to_owned());
        assert_eq!([given(None), given(Some(""))], [ours.clone(), ours]);
        let kept = given(Some(r#"{"share":"disabled","skills":["/own"]}"#)).unwrap();
        let kept: Value = serde_json::from_str(&kept).unwrap();
        assert_eq!(
            kept,
            serde_json::json!({ "share": "disabled", "skills": ["/own", "/state/named"] })
        );
        for own in ["// mine\n{}", "[]", r#"{"skills":"/own"}"#] {
            assert_eq!(given(Some(own)), None, "{own}");
        }
    }
}
