import { describe, expect, it } from "vitest";
import { isPicture, kindOf, pathFrom, sizeOf } from "./files.ts";

describe("a task's file", () => {
  it("is a picture to open over a page by its name's end", () => {
    const names = ["a.png", "b/c.JPG", "d.jpeg", "e.gif", "f.webp", "g.svg", "png", "h.png.md"];
    expect(names.filter(isPicture)).toEqual(["a.png", "b/c.JPG", "d.jpeg", "e.gif", "f.webp"]);
  });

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
});
