import { describe, expect, it } from "vitest";
import { NOT_ADDING, addBody } from "./add-form.ts";

const labels = (body: string) => [...body.matchAll(/<label[^>]*>([^<]*)/g)].map(([, text]) => text);
const says = (body: string) => /role="status"[^>]*>([^<]*)/.exec(body)?.[1];

describe("the form to add a computer", () => {
  it("asks for what one types after ssh, and no more", () => {
    const body = addBody(NOT_ADDING, false);
    expect(labels(body)).toEqual(["What you type after ssh"]);
  });

  it("asks for a name too where the computer has none, and holds what was typed", () => {
    const body = addBody({ ...NOT_ADDING, destination: "mac", name: "mac" }, false);
    expect(labels(body)).toEqual(["What you type after ssh", "Name"]);
    expect(body).toMatch(/name="destination" value="mac"[^>]* readonly/);
  });

  it("can't be sent twice while it connects", () => {
    const body = addBody({ ...NOT_ADDING, destination: "mac", isTrying: true }, false);
    expect([says(body), /<button[^>]* disabled>/.test(body)]).toEqual(["Connecting…", true]);
  });

  it("tells a problem as text, whatever the other side said", () => {
    const problem = `<img src=x>"`;
    expect(says(addBody({ ...NOT_ADDING, problem }, false))).toBe("&#60;img src=x&#62;&#34;");
  });

  it("says how a computer is removed once there is a strip to do it in", () => {
    const how =
      "To remove a computer later, right-click it in the strip, or press Manage computers in Settings.";
    expect([false, true].map((hasStrip) => addBody(NOT_ADDING, hasStrip).includes(how))).toEqual([
      false,
      true,
    ]);
  });
});
