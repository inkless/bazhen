import { describe, expect, it } from "vitest";
import { withRules } from "./page-rules.ts";

describe("another computer's page", () => {
  it("is held to the app's rules, with its own beside them", () => {
    const ruled = withRules({
      "content-type": ["text/html"],
      "content-security-policy": ["frame-ancestors 'none'"],
      "permissions-policy": ["picture-in-picture=*"],
    });
    expect(Object.keys(ruled)).toEqual([
      "content-type",
      "Content-Security-Policy",
      "Permissions-Policy",
    ]);
    expect(ruled["Content-Security-Policy"]).toEqual([
      "frame-ancestors 'none'",
      expect.stringMatching(/^sandbox allow-scripts allow-same-origin .*; worker-src 'none'$/),
    ]);
    expect(JSON.stringify(ruled)).not.toContain("allow-modals");
    expect(ruled["Permissions-Policy"]).toEqual(["picture-in-picture=()"]);
  });
});
