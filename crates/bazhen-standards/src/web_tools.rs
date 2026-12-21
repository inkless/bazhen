//! pins (`crates/bazhen-xtask/tests/pins.rs`) holds every cargo tool a tracked file names at a
//! version to its pin, but skips the web client, the design and the scripts that write its
//! tokens: a change to them runs no Rust test. So none of them may name a pinned tool, or a way
//! to install one, at all: a stale pin there would go unseen.

use crate::finding::Finding;
use crate::tree::Tree;

/// The prefixes of the paths pins skips. xtask's test of its selection holds this list to its
/// `WEB_PATHS` and to pins' `SKIPPED`.
pub const WEB_PATHS: [&str; 7] = [
    "apps/poc/",
    "apps/web/",
    "design/",
    "packages/web-ui/",
    "scripts/token-source.",
    "scripts/tokens.",
    "scripts/tokens-web.",
];

/// The cargo tools pinned, by name, as their keys.
pub const PINS: &str = "crates/bazhen-xtask/rust-tools.json";

/// The ways a file installs a cargo tool, beside naming one.
const INSTALLS: [&str; 2] = ["cargo install", "install-action"];

pub fn failures(tree: &dyn Tree) -> Vec<Finding> {
    let pinned = tree.read(PINS).ok().and_then(|bytes| {
        serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(&bytes).ok()
    });
    let Some(pinned) = pinned else {
        return vec![Finding::new(
            "web_tools.pins_unreadable",
            PINS,
            "can't be read as an object of each pinned tool's version, so no web file can be held \
             to naming none",
        )];
    };
    let named: Vec<&str> = pinned.keys().map(String::as_str).chain(INSTALLS).collect();
    let mut out = Vec::new();
    for path in tree.paths() {
        if !WEB_PATHS.iter().any(|p| path.starts_with(p)) {
            continue;
        }
        let Ok(bytes) = tree.read(path) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        for (n, line) in text.lines().enumerate() {
            if let Some(name) = named.iter().find(|name| line.contains(**name)) {
                out.push(
                    Finding::new(
                        "web_tools.named",
                        path.as_str(),
                        format!(
                            "names `{name}`, but pins doesn't scan the web client, the design or \
                             the token scripts: name the tool where pins reads it, as the README \
                             or docs/"
                        ),
                    )
                    .at_line(n + 1),
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::MemTree;

    const PINNED: &str = r#"{"cargo-nextest": "0.9.1", "cargo-deny": "0.18.0"}"#;

    // The paths are built from `WEB_PATHS`, so that no line here names one of them to xtask's
    // census of what crates read.
    fn found(files: &[(String, &str)]) -> Vec<(String, Option<usize>)> {
        let mut tree: MemTree = files.iter().map(|(p, t)| (p.as_str(), *t)).collect();
        tree.insert(PINS, PINNED);
        failures(&tree)
            .into_iter()
            .map(|f| (f.file, f.line))
            .collect()
    }

    #[test]
    fn refuses_a_pinned_tool_or_an_install_named_under_the_web() {
        let [web, app, design, kit, source, tokens, _] = WEB_PATHS;
        let readme = format!("{web}README.md");
        let module = format!("{app}src/a.ts");
        let notes = format!("{design}notes.md");
        let widget = format!("{kit}src/a.tsx");
        let script = format!("{tokens}ts");
        let test = format!("{source}test.ts");
        assert_eq!(
            found(&[
                (readme.clone(), "# Web\n\nRun cargo-nextest first.\n"),
                (module.clone(), "// cargo install x\n"),
                (notes.clone(), "uses: taiki-e/install-action@v2\n"),
                (widget.clone(), "// cargo-nextest\n"),
                (script.clone(), "// cargo install x\n"),
                (test.clone(), "cargo-deny\n"),
            ]),
            [
                (readme, Some(3)),
                (module, Some(1)),
                (notes, Some(1)),
                (widget, Some(1)),
                (test, Some(1)),
                (script, Some(1)),
            ]
        );
        // Controls: the same lines where pins reads them, and the web naming no tool.
        assert_eq!(
            found(&[
                ("docs/a.md".to_owned(), "Run cargo-nextest first.\n"),
                (
                    format!("{}x/README.md", web.trim_end_matches('/')),
                    "cargo install x\n"
                ),
                ("scripts/check.sh".to_owned(), "cargo-deny\n"),
                (format!("{web}src/a.ts"), "const cargo = 1;\n"),
                (format!("{design}tokens/a.json"), "{\"nextest\": 1}\n"),
            ]),
            [] as [(String, Option<usize>); 0]
        );
    }

    #[test]
    fn says_so_when_the_pins_cant_be_read() {
        let tree: MemTree = [(format!("{}a.ts", WEB_PATHS[0]), "x")]
            .into_iter()
            .collect();
        let found = failures(&tree);
        assert_eq!(
            found.iter().map(|f| f.rule).collect::<Vec<_>>(),
            ["web_tools.pins_unreadable"]
        );
    }
}
