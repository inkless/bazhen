import { describe, expect, it } from "vitest";
import { askedBy, asking, escaped, isOwn, ownPage } from "./own-page.ts";

const htmlOf = (url: string) => decodeURIComponent(url.slice(url.indexOf(",") + 1));
const rule = (html: string) => /default-src 'none'; .*?form-action [^"]*/.exec(html)?.[0];

describe("a page of the app's own", () => {
  it("runs no script, and sends a form to the app alone, where it has one", () => {
    expect([
      rule(htmlOf(ownPage("", ""))),
      rule(htmlOf(ownPage("", "", { hasForm: true }))),
    ]).toEqual([
      "default-src 'none'; style-src 'unsafe-inline'; font-src data:; form-action 'none'",
      "default-src 'none'; style-src 'unsafe-inline'; font-src data:; form-action bazhen-app:",
    ]);
  });

  it("is told from every other", () => {
    expect([ownPage("", ""), "data:text/plain,x", "http://127.0.0.1:7900/", ""].map(isOwn)).toEqual(
      [true, false, false, false],
    );
  });

  it("holds a text from outside as text", () => {
    expect(escaped(`<img src=x onerror='a("b")'>&`)).toBe(
      "&#60;img src=x onerror=&#39;a(&#34;b&#34;)&#39;&#62;&#38;",
    );
  });
});

describe("what a link asks the app for", () => {
  it("is what it was made for, about the one it names", () => {
    const asked = askedBy(asking("show", "a&b=c"));
    expect([asked?.what, asked?.fields.get("whom")]).toEqual(["show", "a&b=c"]);
    expect(askedBy(asking("add"))?.what).toBe("add");
  });

  it("is nothing for another address", () => {
    expect(["https://example.com/", "bazhen:add", "/add", ""].map(askedBy)).toEqual([
      null,
      null,
      null,
      null,
    ]);
  });
});
