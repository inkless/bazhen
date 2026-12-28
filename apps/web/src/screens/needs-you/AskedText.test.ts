// @vitest-environment happy-dom
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { AskedText } from "./AskedText.tsx";

/** What is drawn of `text`, of which `isCut` says it is only the start. */
const drawn = (text: string, isCut = false) =>
  renderToStaticMarkup(createElement(AskedText, { text, isCut }));

const linksIn = (markup: string) => [...markup.matchAll(/href="([^"]*)"/g)].map(([, to]) => to);

describe("what an agent asks", () => {
  it("is drawn as a heading, paragraphs and lists, each numbered from its own first number", () => {
    const markup = drawn("Which first?\n\nThey wait:\n2. two\n3. three\n\n- <b>one</b>");
    expect(markup).toBe(
      '<h2 class="need-summary">Which first?</h2><div class="need-text"><p>They wait:</p>' +
        '<ol start="2"><li>two</li><li>three</li></ol><ul><li>&lt;b&gt;one&lt;/b&gt;</li></ul></div>',
    );
  });

  it("shows markup as it was typed, and links no address but one of a site or a page", () => {
    const [html, script] = ['<img src=x onerror="a()">', "[a](javascript:a())"];
    const element = drawn(`${html}\n\n**b** ${script}\n- data:text/html,x`);
    const asTyped = html.replaceAll("<", "&lt;").replaceAll(">", "&gt;").replaceAll('"', "&quot;");
    expect(element).toBe(
      `<h2 class="need-summary">${asTyped}</h2><div class="need-text"><p>**b** ${script}</p>` +
        "<ul><li>data:text/html,x</li></ul></div>",
    );
  });

  it("has no link only where it is cut within one", () => {
    const [one, two] = ["https://a.example/x", "https://b.example/y"];
    expect(linksIn(drawn(`Is ${one}\n\n- ${one}\n- ${two}`, true))).toEqual([one, one]);
    expect(linksIn(drawn(`Is ${one}`, true))).toEqual([]);
    expect(linksIn(drawn(`Is ${one}\n\n- ${one}\n- ${two}`))).toEqual([one, one, two]);
  });
});
