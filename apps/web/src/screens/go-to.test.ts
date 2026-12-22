// @vitest-environment happy-dom
import { createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { LiveGoTo } from "../shell/go-to/LiveGoTo.tsx";
import { ProjectsProvider } from "../shell/project.tsx";
import { RailFleet } from "./fleet/RailFleet.tsx";
import { mounted } from "./needs-you/needs.fixture.ts";
import { RailShells } from "./shells/RailShells.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

const nothing = () => undefined;

/** The args of each open of `view`. */
const asked = (sent: ReturnType<typeof mount>["fake"]["sent"], view: string) =>
  sent.flatMap((s) => (s.type === "open" && s.view === view ? [s.args] : []));

describe("Go to beside the rail", () => {
  it("shares the rail's subscriptions, asking for each view once", () => {
    const { fake, render } = mount();
    const props = { isOpen: true, opensAgent: true, onOpenChange: nothing, close: nothing };
    const goTo = createElement(LiveGoTo, props);
    render(
      createElement(
        ProjectsProvider,
        null,
        createElement(RailFleet),
        createElement(RailShells),
        goTo,
      ),
    );
    expect([
      document.querySelectorAll(".command-palette").length,
      asked(fake.sent, "agents"),
      asked(fake.sent, "shells"),
    ]).toEqual([1, [{ live: 200, ended: 0 }], [{ shown: 100 }]]);
  });
});
