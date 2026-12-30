// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { APP_TITLE, appWindowTitle, setWindowTitle } from "./windowTitle";

describe("appWindowTitle", () => {
  it("falls back to the plain app name without an active agent", () => {
    expect(appWindowTitle(null)).toBe(APP_TITLE);
    expect(appWindowTitle(undefined)).toBe(APP_TITLE);
    expect(appWindowTitle("")).toBe(APP_TITLE);
    expect(appWindowTitle("   ")).toBe(APP_TITLE);
  });

  it("adds the active agent name to the app title", () => {
    expect(appWindowTitle("OMD Desktop")).toBe("Agent Portal — OMD Desktop");
  });

  it("trims surrounding whitespace from the agent name", () => {
    expect(appWindowTitle("  OMD Desktop  ")).toBe(
      "Agent Portal — OMD Desktop",
    );
  });
});

describe("setWindowTitle", () => {
  it("updates document.title", () => {
    document.title = APP_TITLE;
    setWindowTitle("Agent Portal — OMD Desktop");
    expect(document.title).toBe("Agent Portal — OMD Desktop");
  });
});
