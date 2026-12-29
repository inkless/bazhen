import { expect, it } from "vitest";
import { lastRelease, majorFailure, protocolVersion } from "./holder-major.ts";

it("takes the newest release for the last, by number, with a beta before what it is a beta of", () => {
  const betas = ["v0.10.0-beta.10", "v0.9.0", "v0.10.0-beta.2", "v0.2.11", "v0.9.0-beta.30"];
  expect(lastRelease(betas)).toBe("v0.10.0-beta.10");
  expect(lastRelease(["v0.10.0", ...betas])).toBe("v0.10.0");
  expect(lastRelease([...betas, "v0.10.0"])).toBe("v0.10.0");
  expect(lastRelease(["v0.10.0", "v0.10.1-beta.1", ...betas])).toBe("v0.10.1-beta.1");
});

it("takes no other tag for a release", () => {
  const others = ["v1", "before-v2.0.0", "v2.0.0-rc.1", "v2.0.0-dev", "v2.0.0-beta", "nightly", ""];
  expect(lastRelease(["v0.1.0-beta.1", ...others])).toBe("v0.1.0-beta.1");
  expect(lastRelease(others)).toBeUndefined();
});

it("reads the holder's protocol from its source, and stops where it isn't there", () => {
  expect(protocolVersion('/// Spoken.\npub const PROTOCOL_VERSION: &str = "1.9";\n')).toBe("1.9");
  expect(() => protocolVersion('const OTHER: &str = "1.9";')).toThrow("PROTOCOL_VERSION");
});

it("lets the holder's protocol grow within its major alone", () => {
  expect(majorFailure("1.10", "1.9", "v0.1.0")).toBeUndefined();
  const failure = majorFailure("2.0", "1.9", "v0.1.0");
  expect(failure).toContain("2.0, and v0.1.0 speaks 1.9");
  expect(failure).toContain("ask the repository's owner first");
  expect(majorFailure("1.0", "10.0", "v0.1.0")).toContain("speaks 10.0");
});
