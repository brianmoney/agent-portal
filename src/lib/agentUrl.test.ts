import { describe, expect, it } from "vitest";
import { splitAgentUrl } from "./agentUrl";

describe("splitAgentUrl", () => {
  it("keeps a plain base URL and normalises localhost", () => {
    expect(splitAgentUrl("http://127.0.0.1:43080/")).toEqual({
      base: "http://127.0.0.1:43080/",
      pairing: null,
      invalid: false,
    });
    expect(splitAgentUrl("localhost:43080")).toEqual({
      base: "http://127.0.0.1:43080/",
      pairing: null,
      invalid: false,
    });
  });

  it("splits a DSH token link into the saved base and a one-time pairing link", () => {
    expect(splitAgentUrl("http://127.0.0.1:43080/?token=s3cret")).toEqual({
      base: "http://127.0.0.1:43080/",
      pairing: "http://127.0.0.1:43080/?token=s3cret",
      invalid: false,
    });
  });

  it("splits an OpenCode pairing path into the origin base", () => {
    expect(
      splitAgentUrl("http://127.0.0.1:49374/auth/connect/one-time-code"),
    ).toEqual({
      base: "http://127.0.0.1:49374/",
      pairing: "http://127.0.0.1:49374/auth/connect/one-time-code",
      invalid: false,
    });
  });

  it("normalises a localhost pairing link to the 127.0.0.1 origin", () => {
    expect(splitAgentUrl("http://localhost:43080/?token=x")).toEqual({
      base: "http://127.0.0.1:43080/",
      pairing: "http://127.0.0.1:43080/?token=x",
      invalid: false,
    });
  });

  it("keeps a non-pairing path on a plain base URL", () => {
    expect(splitAgentUrl("http://127.0.0.1:43080/admin/")).toEqual({
      base: "http://127.0.0.1:43080/admin/",
      pairing: null,
      invalid: false,
    });
  });

  it("rejects non-loopback, missing-port, credentialed and non-http URLs", () => {
    for (const bad of [
      "",
      "http://tailnet-host:43080/",
      "http://127.0.0.1/",
      "http://user:pw@127.0.0.1:43080/",
      "ftp://127.0.0.1:43080/",
      "http://[::1]:43080/",
    ]) {
      expect(splitAgentUrl(bad).invalid, bad).toBe(true);
    }
  });
});
