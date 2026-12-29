import { describe, expect, it } from "vitest";
import { DEFAULT_GALLERY_PORT, galleryConfig, galleryPort, sendHome } from "./gallery.ts";

describe("the gallery preview's port", () => {
  it("is 7902 when BAZHEN_GALLERY_PORT is unset or empty", () => {
    expect([galleryPort(undefined), galleryPort("")]).toEqual([7902, 7902]);
    expect(DEFAULT_GALLERY_PORT).toBe(7902);
  });

  it("is the one BAZHEN_GALLERY_PORT names", () => {
    expect(galleryPort("7912")).toBe(7912);
  });

  it.each(["0", "http", "7912.5", "70000", "-1"])("refuses %s", (value) => {
    expect(() => galleryPort(value)).toThrow("not a port number");
  });
});

describe("the gallery mode's config", () => {
  it("builds the gallery page alone to a folder of its own", () => {
    const { build } = galleryConfig(7902);
    expect(build.outDir).toBe("dist-gallery");
    expect(build.rolldownOptions.input).toBe("gallery.html");
  });

  it("minifies the build, but for a development one, whose warnings name components", () => {
    expect(galleryConfig(7902).build.minify).toBe(true);
    expect(galleryConfig(7902, true).build.minify).toBe(false);
  });

  it("previews on the port given, failing rather than moving, and proxies nothing", () => {
    const { preview } = galleryConfig(7912);
    expect(preview).toEqual({ port: 7912, strictPort: true, proxy: {} });
  });
});

/** What a request to the home leaves behind: the reply, and whether the server's own handlers ran. */
const through = (url: string | undefined) => {
  const sent: Record<string, string> = {};
  const res = {
    statusCode: 200,
    setHeader: (name: string, value: string) => (sent[name] = value),
    end: () => undefined,
  };
  let passed = false;
  sendHome(url, res, () => (passed = true));
  return { status: res.statusCode, location: sent["location"], passed };
};

describe("the gallery preview's home", () => {
  it("sends / to the gallery", () => {
    expect(through("/")).toEqual({ status: 302, location: "/gallery.html", passed: false });
  });

  it("leaves every other request to the server", () => {
    expect(through("/gallery.html")).toEqual({ status: 200, location: undefined, passed: true });
    expect(through(undefined).passed).toBe(true);
  });
});
