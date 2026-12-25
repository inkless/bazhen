import { describe, expect, it } from "vitest";
import { kindOf, mainFiles, outsideLink, pathFrom, sizeOf } from "./files.ts";
import { fileAt } from "./task-files.fixture.ts";

describe("a task's file", () => {
  it("is of the kind its name ends in, and only Markdown and HTML are drawn", () => {
    const names = [
      "plan.md",
      "a.b/README.MARKDOWN",
      "a.htm",
      "b.HTML",
      "c.xhtml",
      "run.log",
      "Makefile",
      ".env",
      "a.b/c",
      "x.numbers",
    ];
    expect(names.map((name) => Object.values(kindOf(name)))).toEqual([
      ["MD", "markdown"],
      ["MD", "markdown"],
      ["HTML", "html"],
      ["HTML", "html"],
      ["FILE", "text"],
      ["LOG", "text"],
      ["FILE", "text"],
      ["FILE", "text"],
      ["FILE", "text"],
      ["FILE", "text"],
    ]);
  });

  it("has its size in the largest unit it fills, never 1024 of one", () => {
    const sizes = [0, 1023, 1024, 10_188, 10_190, 1_048_063, 1_048_064, 1_468_006, 5 * 1024 ** 4];
    expect(sizes.map(sizeOf)).toEqual([
      "0 B",
      "1023 B",
      "1.0 KB",
      "9.9 KB",
      "10 KB",
      "1023 KB",
      "1.0 MB",
      "1.4 MB",
      "5.0 TB",
    ]);
  });

  it("is offered first when agents are told to write it, but not one of its name further down", () => {
    const files = ["plan.md", "handoff.md", "a.txt", "old/plan.md"].map((path) => fileAt(path));
    expect(mainFiles(files).map(({ path }) => path)).toEqual(["plan.md", "handoff.md"]);
  });
});

const from = (href: string) => pathFrom("a/b/c.md", href);

describe("a link in a file", () => {
  it("leads to a file beside it, below it or above it, never out of the folder", () => {
    expect(
      ["d.md", "./e/f%20g.md#h", "../x.md?raw", "../../y.md", "%2e%2e/z.md", "100%.md"].map(from),
    ).toEqual(["a/b/d.md", "a/b/e/f g.md", "a/x.md", "y.md", "a/z.md", "a/b/100%.md"]);
    expect(
      ["../../../out.md", "/etc/passwd", "//host/x", "file:///etc/passwd", "#h", ""].map(from),
    ).toEqual(Array.from({ length: 6 }, () => undefined));
  });

  it("opens outside the app only over http or https, whatever its scheme is written like", () => {
    expect(["http://a.b", "HTTPS://A.b/c d"].map(outsideLink)).toEqual([
      "http://a.b/",
      "https://a.b/c%20d",
    ]);
    expect(
      [
        "javascript:alert(1)",
        " JaVaScRiPt:alert(1)",
        "java\nscript:alert(1)",
        "data:text/html,<script>alert(1)</script>",
        "vbscript:x",
        "file:///etc/passwd",
        "blob:http://a.b/c",
        "mailto:a@b.c",
        "//a.b/c",
        "a.b/c",
      ].map(outsideLink),
    ).toEqual(Array.from({ length: 10 }, () => undefined));
  });
});
