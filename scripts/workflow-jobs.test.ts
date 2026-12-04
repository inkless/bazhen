import { describe, expect, it } from "vitest";
import { workflowJobs } from "./workflow-jobs.ts";

describe("workflowJobs", () => {
  it("gives each job under jobs: its own lines, and nothing from outside jobs:", () => {
    const workflow = [
      "name: CI",
      "env:",
      "  setup:",
      "    not-a-job: true",
      "jobs:",
      "  build:",
      "    runs-on: ubuntu-latest",
      "  # a comment between jobs",
      "  test-all:",
      "    needs: build",
      "permissions:",
      "  contents: read",
    ].join("\n");

    expect(Object.fromEntries(workflowJobs(workflow))).toEqual({
      build: ["    runs-on: ubuntu-latest", "  # a comment between jobs"],
      "test-all": ["    needs: build"],
    });
  });
});
