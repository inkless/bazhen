//! The role parser and resolver against what the TypeScript daemon's packages/core decided, frozen
//! in packages/protocol/fixtures/core/roles.json when the Rust daemon took over, and against role
//! files as this crate's own example reads them (fixtures/roles/, which `make schema` writes):
//! every resolution of role files and every role file's text, each with the same answer in the
//! same words. The frozen fixtures are never edited: test a change of behaviour in Rust.

use std::fs;
use std::path::PathBuf;

use bazhen_protocol::roles::{RoleDefinition, RoleProblem, RoleSource};
use bazhen_work_config::role_file::{SYNTAX, parse_role};
use bazhen_work_config::roles::{UserRole, resolve_roles};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

type Result<T> = std::result::Result<T, String>;

fn dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/protocol/fixtures")
        .join(name)
}

fn read(name: &str, file: &str) -> Result<Value> {
    let text = fs::read_to_string(dir(name).join(file)).map_err(|e| format!("{file}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("{file}: {e}"))
}

fn decode<T: DeserializeOwned>(value: &Value) -> Result<T> {
    serde_json::from_value(value.clone()).map_err(|e| format!("{value}: {e}"))
}

fn rows<'a>(value: &'a Value, key: &str) -> Result<&'a Vec<Value>> {
    value[key]
        .as_array()
        .ok_or_else(|| format!("no {key} array"))
}

/// The definitions in a frozen fixture, from before a role said what it needs or how it is listed:
/// each needs nothing, and is listed as a role that says nothing of it is.
fn frozen(value: &Value) -> Result<RoleDefinition> {
    let mut role = value.clone();
    let fields = role
        .as_object_mut()
        .ok_or_else(|| format!("{value}: not a role"))?;
    for (key, unsaid) in [
        ("needs", json!([])),
        ("priority", json!(0)),
        ("icon", Value::Null),
        ("color", Value::Null),
    ] {
        fields.insert(key.to_owned(), unsaid);
    }
    decode(&role)
}

fn str_of<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .ok_or_else(|| format!("{value}: no {key}"))
}

#[test]
fn resolves_role_files_as_packages_core_does() -> Result<()> {
    let fixture = read("core", "roles.json")?;
    let builtins: Vec<RoleDefinition> = rows(&fixture, "builtins")?
        .iter()
        .map(frozen)
        .collect::<Result<_>>()?;
    for case in rows(&fixture, "cases")? {
        let user: Vec<UserRole> = rows(case, "user")?
            .iter()
            .map(|u| {
                Ok(UserRole {
                    file: str_of(u, "file")?.to_owned(),
                    role: frozen(&u["role"])?,
                })
            })
            .collect::<Result<_>>()?;
        let (book, skipped) = resolve_roles(&builtins, &user);
        let problems: Vec<RoleProblem> = skipped
            .into_iter()
            .map(|s| RoleProblem {
                file: s.file,
                problem: s.words,
            })
            .collect();
        let roles: Vec<RoleDefinition> = rows(case, "roles")?
            .iter()
            .map(frozen)
            .collect::<Result<_>>()?;
        let want: Vec<RoleProblem> = decode(&case["problems"])?;
        assert_eq!(
            (book.roles(), problems),
            (roles.as_slice(), want),
            "{}",
            case["name"]
        );
    }
    Ok(())
}

#[test]
fn reads_each_role_file_case_to_the_definition_or_the_problem_it_records() -> Result<()> {
    let cases = read("roles", "cases.json")?;
    let cases = cases.as_array().ok_or("cases.json isn't a list")?;
    assert!(cases.len() > 50, "{} cases", cases.len());
    let mut wrong = Vec::new();
    for case in cases {
        let name = str_of(case, "name")?;
        let got = parse_role(
            str_of(case, "key")?,
            str_of(case, "text")?.as_bytes(),
            RoleSource::User,
        )
        .map_err(|problem| problem.words);
        let same = match (&got, case["problem"].as_str(), case["syntax"].as_bool()) {
            (Ok(file), None, None) => {
                json!(file.role) == case["role"]
                    && json!(file.notices) == *case.get("notices").unwrap_or(&json!([]))
            }
            (Err(problem), Some(_), Some(true)) => problem.starts_with(SYNTAX),
            (Err(problem), Some(want), None) => problem == want,
            _ => false,
        };
        if !same {
            wrong.push(format!(
                "{name}: {got:?}, where cases.json has {}",
                case["problem"]
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

#[test]
fn reads_the_built_in_role_files_to_the_definitions_builtins_json_records() -> Result<()> {
    let want: Vec<RoleDefinition> = decode(&read("roles", "builtins.json")?)?;
    let roles = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("config/roles");
    for role in &want {
        let key = role.key.as_str();
        let bytes = fs::read(roles.join(format!("{key}.md"))).map_err(|e| format!("{key}: {e}"))?;
        assert_eq!(
            parse_role(key, &bytes, RoleSource::Builtin)
                .map(|file| file.role)
                .map_err(|problem| problem.words)
                .as_ref(),
            Ok(role),
            "{key}"
        );
    }
    Ok(())
}
