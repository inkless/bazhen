import { describe, expect, it } from "vitest";
import { pressingIn } from "./pressing.ts";

const areEmpty = (look: string) => look.split("").map((one) => one === "x");

/** What is seen of frames, each written `x` where the browser emptied it, 10 ms apart. */
function seen(...looks: string[]) {
  const told: string[] = [];
  let isActive = true;
  const pressing = pressingIn({
    history: { back: () => told.push("back") },
    onPress: (at) => told.push(`press ${at}`),
    onStuck: () => told.push("stuck"),
    isActive: () => isActive,
  });
  const later = (look: string, now: number, page = "page") => {
    pressing.look(page, areEmpty(look), now);
    return told.splice(0).join(", ");
  };
  const all = looks.map((look, n) => later(look, n * 10));
  const actElsewhere = () => {
    isActive = false;
  };
  return { all, later, actElsewhere };
}

describe("a press seen by the frame its link goes to", () => {
  it("is told once, and its step taken back once", () => {
    expect(seen("...", ".x.", ".x.", "...", "...").all).toEqual(["", "back, press 1", "", "", ""]);
  });

  it("is told again when the link is pressed again", () => {
    expect(seen("..", "x.", "..", "x.").all).toEqual(["", "back, press 0", "", "back, press 0"]);
  });

  it("isn't lost when another comes before its step was taken back: each has a step of its own", () => {
    expect(seen("...", "x..", "x.x", "x..", "...").all).toEqual([
      "",
      "back, press 0",
      "press 2",
      "back",
      "",
    ]);
  });

  it("isn't told of frames that aren't there yet as the page loads", () => {
    expect(seen("xx", ".x", "..", ".x").all).toEqual(["", "", "", "back, press 1"]);
  });

  it("isn't told of frames that aren't filled yet as the browser loads the page again", () => {
    const { later } = seen("..", "x.", "..");
    const again = ["xx", ".x", "..", "x."].map((look, n) => later(look, 100 + n, "again"));
    expect(again).toEqual(["", "", "", "back, press 0"]);
  });

  it("isn't told by the browser's Forward, whose step is taken back all the same", () => {
    const { later, actElsewhere } = seen("..", "x.", "..");
    actElsewhere();
    expect(later("x.", 100)).toBe("back");
  });

  it("is told of a link the browser's Forward can't press, wherever the person acted", () => {
    const { later, actElsewhere } = seen("..", "x.", "..");
    actElsewhere();
    expect([later(".x", 100), later("..", 110), later("x.", 120)]).toEqual([
      "back, press 1",
      "",
      "back, press 0",
    ]);
  });

  it("takes no second step where the first fills no frame, but says so once", () => {
    const { all, later } = seen("..", "x.");
    expect([...all, later("x.", 900), later("x.", 1100), later("x.", 9000)]).toEqual([
      "",
      "back, press 0",
      "",
      "stuck",
      "",
    ]);
  });
});
