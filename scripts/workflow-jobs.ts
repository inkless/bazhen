/** A workflow's jobs, by name: each `jobs:` entry's lines, up to the next. */
export function workflowJobs(text: string): Map<string, string[]> {
  const jobs = new Map<string, string[]>();
  let inJobs = false;
  let current: string[] | undefined;
  for (const line of text.split("\n")) {
    if (/^[^\s#]/.test(line)) {
      inJobs = line.trimEnd() === "jobs:";
      current = undefined;
      continue;
    }
    const job = inJobs ? /^ {2}([\w-]+):\s*$/.exec(line) : null;
    if (job?.[1] !== undefined) {
      current = [];
      jobs.set(job[1], current);
    } else current?.push(line);
  }
  return jobs;
}
