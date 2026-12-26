import type {
  AgentChangesResponse,
  ChangedFile,
  RepositoryChanges,
} from "../../../subjects/changes.ts";

type Line = readonly [kind: " " | "+" | "-", text: string];

/** A changed file with git's own diff of it, of `lines` from line `from`, or what `over` makes of it. */
export function changedFile(
  path: string,
  lines: readonly Line[] = [["+", "one"]],
  { from = 1, ...over }: Partial<Omit<ChangedFile, "from">> & { from?: number; was?: string } = {},
): ChangedFile {
  const { was, ...rest } = over;
  const added = lines.filter(([kind]) => kind === "+").length;
  const removed = lines.filter(([kind]) => kind === "-").length;
  const kept = lines.length - added - removed;
  const change = rest.change ?? "modified";
  const text = [
    `diff --git a/${was ?? path} b/${path}`,
    ...(change === "added" ? ["new file mode 100644"] : []),
    "index 1111111..2222222 100644",
    `--- ${change === "added" ? "/dev/null" : `a/${was ?? path}`}`,
    `+++ ${change === "deleted" ? "/dev/null" : `b/${path}`}`,
    `@@ -${change === "added" ? 0 : from},${kept + removed} +${from},${kept + added} @@`,
    ...lines.map(([kind, line]) => kind + line),
    "",
  ].join("\n");
  return { path, change, added, removed, text, ...(was !== undefined && { from: was }), ...rest };
}

/** The repository `name` with `files` changed, or what `over` makes of it. */
export const repositoryOf = (
  name: string,
  files: ChangedFile[],
  over: Partial<RepositoryChanges> = {},
): RepositoryChanges => ({ name, folder: `/home/ada/src/${name}`, files, ...over });

/** What the daemon tells of an agent in the first of `repositories`, or in no repository. */
export const changesOf = (...repositories: RepositoryChanges[]): AgentChangesResponse => ({
  folder: "/home/ada/src/lark",
  inRepository: repositories.length > 0,
  repositories,
});

const STEP: readonly Line[] = [
  [" ", "    /// Merges `theirs` into `ours`, and gives back what neither side could settle."],
  ["-", "    pub fn run(&mut self, ours: &Tree, theirs: &Tree) -> Vec<Conflict> {"],
  ["-", "        let base = self.base.clone();"],
  [
    "+",
    "    pub fn run(&mut self, ours: &Tree, theirs: &Tree) -> Result<Vec<Conflict>, StepError> {",
  ],
  ["+", "        let base = self.base.as_ref().ok_or(StepError::NoBase { ours: ours.id() })?;"],
  [" ", "        let mut conflicts = Vec::new();"],
  [" ", "        for path in base.paths().chain(ours.paths()).chain(theirs.paths()).unique() {"],
  ["-", "            match merge_file(base.get(path), ours.get(path), theirs.get(path)) {"],
  ["+", "            let sides = Sides { base: base.get(path), ours: ours.get(path) };"],
  ["+", "            match merge_file(path, &sides, self.options.whitespace) {"],
  [" ", "                Merged::Clean(file) => self.out.insert(path.clone(), file),"],
  [" ", "                Merged::Conflict(hunks) => conflicts.push(Conflict::new(path, hunks)),"],
  [" ", "            }"],
  [" ", "        }"],
  ["-", "        conflicts"],
  ["+", "        Ok(conflicts)"],
  [" ", "    }"],
];

const TEST: readonly Line[] = [
  ["+", "use merge::{MergeStep, Options, StepError, Tree};"],
  ["+", ""],
  ["+", "#[test]"],
  ["+", "fn a_step_without_a_base_says_which_tree_it_was_given() {"],
  ["+", '    let ours = Tree::of(&[("a.txt", "one")]);'],
  ["+", "    let error = MergeStep::new(None, Options::default()).run(&ours, &ours).unwrap_err();"],
  ["+", "    assert_eq!(error, StepError::NoBase { ours: ours.id() });"],
  ["+", "}"],
];

const DOCS: readonly Line[] = [
  [" ", "A step reads three trees: the base, ours and theirs."],
  ["-", "Without a base it treats every file as new."],
  ["+", "Without a base it stops, and names the tree it was given."],
  [" ", ""],
];

const CLIENT: readonly Line[] = [
  [" ", "export async function merge(ours: TreeId, theirs: TreeId): Promise<Merged> {"],
  [" ", '  const answer = await post("/merge", { ours, theirs });'],
  ["-", "  return answer.conflicts;"],
  ["+", '  if (answer.kind === "no-base") throw new NoBase(answer.ours);'],
  ["+", "  return { conflicts: answer.conflicts };"],
  [" ", "}"],
];

/** Three files of one repository, one of them new. */
export const LARK = repositoryOf("lark", [
  changedFile("crates/merge/src/step.rs", STEP, { from: 41 }),
  changedFile("crates/merge/tests/step.rs", TEST, { change: "added" }),
  changedFile("docs/merging.md", DOCS, { from: 12 }),
]);

/** One file of another. */
export const LARK_WEB = repositoryOf("lark-web", [
  changedFile("src/client/merge.ts", CLIENT, { from: 18 }),
]);

/** A file with a word of each colour changed, both ways. */
export const RECOLOURED = repositoryOf("lark", [
  changedFile("src/client/retry.ts", [
    ["-", "// Waits twice as long after each try, and gives up in the end."],
    ["+", "// Waits as long after every try, and never gives up in the end."],
    ["-", 'export const said = wait("the daemon is away", 3, false);'],
    ["+", 'export let told = pause("the host went away", 5, true);'],
    ["-", "return new Retry(url, { tries: 3 }).start();"],
    ["+", "throw new Refusal(path, { after: 5 }).toString();"],
  ]),
]);

/** Files whose lines don't show at first, or at all, one of each kind. */
export const UNSHOWN = repositoryOf("lark", [
  changedFile("Cargo.lock", [
    ["-", 'version = "0.4.1"'],
    ["+", 'version = "0.4.2"'],
  ]),
  { path: "crates/merge/fixtures/history.json", change: "added", added: 48_210, removed: 0 },
  { path: "docs/merge.png", change: "modified" },
  {
    path: "docs/merging.md",
    from: "docs/merge-steps.md",
    change: "renamed",
    added: 0,
    removed: 0,
    text: "diff --git a/docs/merge-steps.md b/docs/merging.md\nsimilarity index 100%\n",
  },
  changedFile("crates/merge/src/old.rs", [["-", "pub struct Old;"]], { change: "deleted" }),
]);
