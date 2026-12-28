import { describe, expect, it } from "vitest";
import { editBody } from "./edit-form.ts";

const EDITING = {
  called: "dev box",
  name: "dev box",
  destination: "my-dev-box",
  isTrying: false,
  problem: null,
};
const says = (body: string) => /role="status"[^>]*>([^<]*)/.exec(body)?.[1];

describe("the form to edit a computer", () => {
  it("holds what was typed beside what the computer is called", () => {
    const body = editBody({ ...EDITING, name: "basement", destination: "mac" });
    expect(/<h1[^>]*>([^<]*)/.exec(body)?.[1]).toBe("Edit dev box");
    expect([...body.matchAll(/name="(\w+)" value="([^"]*)"/g)].map(([, ...of]) => of)).toEqual([
      ["name", "basement"],
      ["destination", "mac"],
    ]);
  });

  it("takes an empty name, and nothing for what is typed after ssh", () => {
    const fields = [...editBody(EDITING).matchAll(/<input[^>]*>/g)].map(([field]) => field);
    expect(fields.map((field) => / required/.test(field))).toEqual([false, true]);
  });

  it("can't be sent twice while it connects", () => {
    const body = editBody({ ...EDITING, isTrying: true });
    expect([says(body), /<button[^>]* disabled>/.test(body)]).toEqual(["Connecting…", true]);
  });

  it("tells a problem as text, whatever the other side said", () => {
    const body = editBody({ ...EDITING, called: "<b>", problem: `<img src=x>"` });
    expect(says(body)).toBe("&#60;img src=x&#62;&#34;");
    expect(body).not.toContain("<b>");
  });
});
