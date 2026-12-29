import { describe, expect, it } from "vitest";
import { isNotice, noticePage } from "./notice.ts";

const htmlOf = (url: string) => decodeURIComponent(url.slice(url.indexOf(",") + 1));

describe("noticePage", () => {
  it("runs no script, loads nothing and sends nothing", () => {
    expect(htmlOf(noticePage("absent"))).toContain(
      `content="default-src 'none'; style-src 'unsafe-inline'; font-src data:; form-action 'none'"`,
    );
  });

  it("says how to start Bazhen, and names no address", () => {
    const html = htmlOf(noticePage("absent"));
    expect(html).toContain("<h1>Bazhen isn't running on this computer.</h1>");
    expect(html).toContain("<pre>bazhen start</pre>");
    expect(html).not.toMatch(/127\.0\.0\.1|localhost|7900|<input|<button/);
  });

  it("tells a Bazhen that is too old from one that isn't running", () => {
    expect(htmlOf(noticePage("older"))).toContain("<pre>bazhen stop\nbazhen start</pre>");
  });
});

describe("the notice in place of the dialog for a computer", () => {
  it("says where computers are added and edited, to who asked for that alone", () => {
    const says = "<p>Computers are added and edited in its Settings.</p>";
    expect([
      htmlOf(noticePage("absent")).includes(says),
      htmlOf(noticePage("absent", true)).includes(says),
    ]).toEqual([false, true]);
  });
});

describe("the notices of two versions apart", () => {
  it("say which is older, in the words for another computer, and to update that", () => {
    expect(htmlOf(noticePage("older"))).toContain(
      "<h1>Bazhen on this computer is older than this app.</h1>\n<p>Update it, then restart it",
    );
    expect(htmlOf(noticePage("newer"))).toContain(
      "<h1>This app is older than Bazhen on this computer.</h1>\n<p>Update the app.</p>",
    );
  });
});

describe("isNotice", () => {
  it("knows a notice from Bazhen's page and from any other", () => {
    expect([
      isNotice(noticePage("stopped")),
      isNotice("http://127.0.0.1:7900/"),
      isNotice("data:text/plain,x"),
      isNotice(""),
    ]).toEqual([true, false, false, false]);
  });
});
