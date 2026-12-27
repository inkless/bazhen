// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import { framed } from "./framed.ts";

afterEach(() => vi.restoreAllMocks());

/** What a frame draws of `text`, read as it reads it, and what stands in front of it. */
function drawn(text: string) {
  const html = framed(text) ?? "";
  const page = new DOMParser().parseFromString(html, "text/html");
  const [policy] = page.querySelectorAll("meta");
  return { html, page, policy: policy?.getAttribute("content") };
}

const isDrawnWith = (length: number) =>
  framed(`<img src="data:image/png,${"x".repeat(length)}">`) !== undefined;

// What a real browser asks for and opens is tests/e2e/task-files.spec.ts's to say.
describe("a page to be framed", () => {
  it("has our policy in front of its own, and keeps its words, styles and written-in pictures", () => {
    const { html, page, policy } = drawn(
      `<!doctype html><html lang="nl"><head><meta http-equiv="Content-Security-Policy" content="img-src *">` +
        `<style>p { color: red }</style></head><body class="b"><p>Hi <img src="data:image/png,x"></p>` +
        `<svg><image href="data:image/png,y"/></svg></body></html>`,
    );
    expect(html.startsWith('<!doctype html><meta http-equiv="Content-Security-Policy"')).toBe(true);
    expect(policy).toBe("default-src 'none'; style-src 'unsafe-inline'; img-src data:");
    expect(page.querySelector("style")?.textContent).toBe("p { color: red }");
    expect(page.querySelector("p")?.innerHTML).toBe('Hi <img src="data:image/png,x">');
    expect(page.querySelector("image")?.getAttribute("href")).toBe("data:image/png,y");
  });

  it("may hold 10 MB of pictures written into it, and no more", () => {
    // It also stops at a time, which a busy computer would reach first.
    vi.spyOn(performance, "now").mockReturnValue(0);
    const most = 10 * 1024 * 1024;
    expect([isDrawnWith(most - 1000), isDrawnWith(most)]).toEqual([true, false]);
  });

  it("has nothing left that loads or opens an address, but keeps links to places in it", () => {
    const { page } = drawn(
      `<base href="//e.example"><link rel="prerender" href="//e.example"><script>x</script>` +
        `<iframe srcdoc="x"></iframe><object data="x"></object><embed src="x">` +
        `<a href="https://e.example">out</a><a href="#in">in</a><a href=" #x">odd</a>` +
        `<a href="data:image/svg+xml,x">data</a><a href="javascript:x">js</a>`,
    );
    const left = [...page.querySelectorAll("base, link, script, iframe, object, embed")];
    // The one base is ours.
    expect(left.map((e) => e.getAttribute("href"))).toEqual(["about:srcdoc"]);
    expect([...page.querySelectorAll("a")].map((a) => a.getAttribute("href"))).toEqual([
      null,
      "#in",
      null,
      null,
      null,
    ]);
  });
});
