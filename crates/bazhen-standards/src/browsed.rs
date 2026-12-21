//! xtask's selection runs no browser suite, e2e or the gallery, for a change to an app none of
//! them builds, serves or drives yet (`UNBROWSED`). So nothing that builds, serves or drives them
//! may name one: the Makefile, the e2e suite, the crates, or the POC outside its source, which
//! lint holds to its imports. Once one does, the app leaves `UNBROWSED`, here and in xtask.

use crate::finding::Finding;
use crate::tree::Tree;

/// The apps no browser suite reads yet. xtask's test of its selection holds this list to its own.
pub const UNBROWSED: [&str; 1] = ["apps/web/"];

/// What builds, serves and drives the browser suites.
const READ: [&str; 4] = ["Makefile", "tests/e2e/", "crates/", "apps/poc/"];

/// What of `READ` is the POC's own source.
const SOURCE: &str = "apps/poc/src/";

/// Where a file of `READ` may name an `UNBROWSED` app: `(file, what the line holds, why)`, an
/// empty hold standing for every line. None builds, serves or drives it.
const LISTS: [(&str, &str, &str); 5] = [
    ("crates/bazhen-standards/src/browsed.rs", "", "this check"),
    (
        "crates/bazhen-standards/src/context.rs",
        "@bazhen/web",
        "a package's name in fixtures of docs and pnpm commands",
    ),
    (
        "crates/bazhen-standards/src/web_tools.rs",
        "",
        "the paths pins skips",
    ),
    (
        "crates/bazhen-xtask/src/affected.rs",
        "",
        "the selection, which places each path",
    ),
    (
        "crates/bazhen-xtask/tests/pins.rs",
        "",
        "the paths pins skips",
    ),
];

pub fn failures(tree: &dyn Tree) -> Vec<Finding> {
    let mut out = Vec::new();
    for path in tree.paths() {
        let read = READ
            .iter()
            .any(|p| path == p || (p.ends_with('/') && path.starts_with(p)));
        if !read || path.starts_with(SOURCE) {
            continue;
        }
        let Ok(bytes) = tree.read(path) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        for (n, line) in text.lines().enumerate() {
            if LISTS
                .iter()
                .any(|(file, holds, _)| file == path && line.contains(holds))
            {
                continue;
            }
            for app in names(line) {
                out.push(
                    Finding::new(
                        "browsed.named",
                        path.as_str(),
                        format!(
                            "names `{}`, which xtask's selection sends to no browser suite: once a \
                             suite builds, serves or drives it, take it out of `UNBROWSED`, here \
                             and in crates/bazhen-xtask/src/affected.rs",
                            app.trim_end_matches('/')
                        ),
                    )
                    .at_line(n + 1),
                );
            }
        }
    }
    out
}

/// The `UNBROWSED` apps `text` names: as a path, as its package (`@bazhen/` and its folder), as
/// a path from a sibling app, or as its folder joined onto the apps folder.
pub fn names(text: &str) -> Vec<&'static str> {
    let ends = |at: usize| {
        !text
            .get(at..)
            .unwrap_or_default()
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    UNBROWSED
        .iter()
        .copied()
        .filter(|p| {
            let dir = p.trim_end_matches('/');
            let folder = dir.rsplit('/').next().unwrap_or(dir);
            let package = format!("@bazhen/{folder}");
            [dir, package.as_str()].iter().any(|name| {
                text.match_indices(name)
                    .any(|(at, _)| ends(at + name.len()))
            }) || text.contains(&format!("../{folder}/"))
                || text.contains(&format!("join(\"apps\").join(\"{folder}\")"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::MemTree;

    // The paths and the app's names are built from `READ`, `SOURCE` and `UNBROWSED`, so that no
    // line here names one of them to xtask's census of what crates read.
    fn app() -> &'static str {
        UNBROWSED[0].trim_end_matches('/')
    }

    fn folder() -> &'static str {
        app().rsplit('/').next().unwrap()
    }

    fn found(files: &[(String, String)]) -> Vec<(String, Option<usize>)> {
        let tree: MemTree = files
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect();
        failures(&tree)
            .into_iter()
            .map(|f| (f.file, f.line))
            .collect()
    }

    #[test]
    fn refuses_a_suite_that_builds_serves_or_drives_an_unbrowsed_app() {
        let (app, folder) = (app(), folder());
        let [make, e2e, crates, poc] = READ;
        let (serve, config, crate_source) = (
            format!("{e2e}serve.ts"),
            format!("{poc}vite.config.ts"),
            format!("{crates}a/src/a.rs"),
        );
        assert_eq!(
            found(&[
                (
                    make.to_owned(),
                    format!("x:\n\tpnpm --filter @bazhen/{folder} build\n")
                ),
                (serve.clone(), format!("const dist = \"{app}/dist\";\n")),
                (
                    config.clone(),
                    format!("alias: {{ \"@app\": \"../{folder}/src\" }},\n"),
                ),
                (
                    crate_source.clone(),
                    format!("let _ = root.join(\"apps\").join(\"{folder}\");\n"),
                ),
            ]),
            [
                (make.to_owned(), Some(2)),
                (config, Some(1)),
                (crate_source, Some(1)),
                (serve, Some(1)),
            ]
        );
        // Controls: the same lines in the POC's source, in what no suite reads, and in a list
        // that only places the app; and names that only start alike.
        assert_eq!(
            found(&[
                (
                    format!("{SOURCE}a.ts"),
                    format!("import \"@bazhen/{folder}\";\n")
                ),
                (
                    "scripts/a.ts".to_owned(),
                    format!("const dist = \"{app}/dist\";\n")
                ),
                (
                    LISTS[3].0.to_owned(),
                    format!("const A: [&str; 1] = [\"{app}/\"];\n"),
                ),
                (
                    make.to_owned(),
                    format!("# {app}x {app}-ui @bazhen/{folder}-ui ../{folder}x/\n"),
                ),
            ]),
            [] as [(String, Option<usize>); 0]
        );
    }

    #[test]
    fn holds_only_the_line_a_list_names() {
        let folder = folder();
        let fixtures = LISTS[1].0.to_owned();
        assert_eq!(
            found(&[(
                fixtures.clone(),
                format!("(\"a.md\", \"`@bazhen/{folder}`\"),\nlet _ = \"../{folder}/src\";\n"),
            )]),
            [(fixtures, Some(2))]
        );
    }
}
