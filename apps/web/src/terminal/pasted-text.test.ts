// @vitest-environment happy-dom
import { expect, it } from "vitest";
import { pastedText } from "./pasted-text.ts";

const LINK = "https://example.com/issues/7";

/** A paste of `texts`, by their type, and of `files`. */
function pasteOf(texts: Record<string, string>, files: File[] = []): ClipboardEvent {
  const clipboardData = new DataTransfer();
  for (const [type, text] of Object.entries(texts)) clipboardData.setData(type, text);
  for (const file of files) clipboardData.items.add(file);
  return new ClipboardEvent("paste", { clipboardData });
}

const PICTURE = new File(["x"], "image.png", { type: "image/png" });
const PAGE = new File(["x"], "page.pdf", { type: "application/pdf" });

it.each([
  ["a text", pasteOf({ "text/plain": "one\ntwo" }), "one\ntwo"],
  ["a link alone", pasteOf({ "text/uri-list": LINK }), LINK],
  ["a text with a link", pasteOf({ "text/uri-list": LINK, "text/plain": "Issue 7" }), "Issue 7"],
  ["a link with an empty text", pasteOf({ "text/uri-list": LINK, "text/plain": "" }), LINK],
  [
    "a list of links, less its comments and empty lines",
    pasteOf({ "text/uri-list": `# Two\r\n${LINK}\r\n\r\n#${LINK}\r\n${LINK}#note\r\n` }),
    `${LINK}\n${LINK}#note`,
  ],
  ["a picture", pasteOf({}, [PICTURE]), ""],
  ["a picture with its address", pasteOf({ "text/uri-list": LINK }, [PICTURE]), ""],
  ["a picture with a text", pasteOf({ "text/plain": "A cat" }, [PICTURE]), "A cat"],
  ["another file with its address", pasteOf({ "text/uri-list": LINK }, [PAGE]), LINK],
  ["what holds neither text nor link", pasteOf({ "text/html": "<hr>" }), ""],
  ["an event without a clipboard", new ClipboardEvent("paste"), ""],
])("gives what is pasted of %s", (_, event, text) => {
  expect(pastedText(event)).toBe(text);
});
