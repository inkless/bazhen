import { describe, expect, it } from "vitest";
import { addressSent, isNotice, noticePage } from "./notice.ts";

const shown = { says: "Bazhen isn't answering at 127.0.0.1:7900.", address: "127.0.0.1:7900" };
const htmlOf = (url: string) => decodeURIComponent(url.slice(url.indexOf(",") + 1));

describe("noticePage", () => {
  it("runs no script, loads nothing and sends its form to its own address alone", () => {
    const html = htmlOf(noticePage(shown));
    expect(html).toContain(
      `content="default-src 'none'; style-src 'unsafe-inline'; form-action http://notice.invalid"`,
    );
    expect(html).not.toContain("<script");
  });

  it("writes what was typed as text, whatever it holds", () => {
    const html = htmlOf(noticePage({ ...shown, address: `"><img src=x>&'` }));
    expect(html).toContain(`value="&quot;&gt;&lt;img src=x&gt;&amp;&#39;"`);
    expect(html).not.toContain("<img");
  });

  it("says why an address was refused only when one was", () => {
    const why = "Only an address on this computer works.";
    expect([
      htmlOf(noticePage(shown)).includes(why),
      htmlOf(noticePage({ ...shown, refused: why })).includes(why),
    ]).toEqual([false, true]);
  });
});

describe("isNotice", () => {
  it("knows a notice from Bazhen's page and from any other", () => {
    expect([
      isNotice(noticePage(shown)),
      isNotice("http://127.0.0.1:7900/"),
      isNotice("http://notice.invalid/?address=x"),
      isNotice(""),
    ]).toEqual([true, false, false, false]);
  });
});

describe("addressSent", () => {
  it("reads the address the notice's form sends", () => {
    expect(addressSent("http://notice.invalid/?address=127.0.0.1%3A7901")).toBe("127.0.0.1:7901");
  });

  it.each([
    "http://notice.invalid/",
    "http://127.0.0.1:7900/?address=127.0.0.1%3A7901",
    "https://notice.invalid/?address=127.0.0.1%3A7901",
    "not an address",
  ])("reads none from %s", (url) => {
    expect(addressSent(url)).toBeNull();
  });
});
