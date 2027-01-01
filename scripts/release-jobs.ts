/** A version's tag, and never one that a trial of the signing is started on. */
const ON_A_VERSION = "    if: github.ref_type == 'tag' && !startsWith(github.ref_name, 'vet-')";

/** The jobs of a `workflow` that may write to the repository, each with whether only a version lets it. */
export function writers(workflow: string): [job: string, isHeld: boolean][] {
  const [, jobs = ""] = workflow.split("\njobs:\n");
  return jobs
    .split(/\n(?= {2}[\w-]+:\n)/)
    .map((job) => job.split("\n"))
    .filter((lines) => lines.includes("      contents: write"))
    .map((lines) => [lines[0]?.trim() ?? "", lines.includes(ON_A_VERSION)]);
}
