import { describe, expect, it } from "vitest";
import { serveUrlForForward, splitAgentUrl } from "./agentUrl";

describe("splitAgentUrl", () => {
  it("keeps a plain loopback base URL and normalises localhost", () => {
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

  it("keeps a tailnet host base URL and defaults a bare tailnet URL to https", () => {
    expect(
      splitAgentUrl("https://brian-desktop.mastodon-moth.ts.net/"),
    ).toEqual({
      base: "https://brian-desktop.mastodon-moth.ts.net/",
      pairing: null,
      invalid: false,
    });
    expect(
      splitAgentUrl(
        "brian-desktop.mastodon-moth.ts.net/app/pair#A73AlEJfFj_2ngG9FJVvwQ",
      ),
    ).toEqual({
      base: "https://brian-desktop.mastodon-moth.ts.net/",
      pairing:
        "https://brian-desktop.mastodon-moth.ts.net/app/pair#A73AlEJfFj_2ngG9FJVvwQ",
      invalid: false,
      deepLink: false,
    });
  });

  it("upgrades http ts.net bases to https (Serve is TLS-only)", () => {
    expect(
      splitAgentUrl("http://aspereo-gpu.mastodon-moth.ts.net:40576/?token=x"),
    ).toEqual({
      base: "https://aspereo-gpu.mastodon-moth.ts.net:40576/",
      pairing: "https://aspereo-gpu.mastodon-moth.ts.net:40576/?token=x",
      invalid: false,
      deepLink: false,
    });
    // Non-ts.net hosts keep their scheme (direct tailnet-IP http stays http).
    expect(splitAgentUrl("http://100.103.120.10:40576/")).toEqual({
      base: "http://100.103.120.10:40576/",
      pairing: null,
      invalid: false,
    });
  });

  it("splits a DSH token link into the saved base and a one-time pairing link", () => {
    expect(splitAgentUrl("http://127.0.0.1:43080/?token=s3cret")).toEqual({
      base: "http://127.0.0.1:43080/",
      pairing: "http://127.0.0.1:43080/?token=s3cret",
      invalid: false,
      deepLink: false,
    });
  });

  it("splits an OpenCode pairing path into the origin base", () => {
    expect(
      splitAgentUrl("http://127.0.0.1:49374/auth/connect/one-time-code"),
    ).toEqual({
      base: "http://127.0.0.1:49374/",
      pairing: "http://127.0.0.1:49374/auth/connect/one-time-code",
      invalid: false,
      deepLink: false,
    });
  });

  it("splits a DSH lan-pair link", () => {
    expect(
      splitAgentUrl("http://127.0.0.1:43181/pair-accept?pair=abc123"),
    ).toEqual({
      base: "http://127.0.0.1:43181/",
      pairing: "http://127.0.0.1:43181/pair-accept?pair=abc123",
      invalid: false,
      deepLink: false,
    });
  });

  it("splits an ohmydsh phone-pair fragment link on a tailnet host", () => {
    expect(
      splitAgentUrl(
        "https://brian-desktop.mastodon-moth.ts.net/app/pair#A73AlEJfFj_2ngG9FJVvwQ",
      ),
    ).toEqual({
      base: "https://brian-desktop.mastodon-moth.ts.net/",
      pairing:
        "https://brian-desktop.mastodon-moth.ts.net/app/pair#A73AlEJfFj_2ngG9FJVvwQ",
      invalid: false,
      deepLink: false,
    });
  });

  it("splits an ohmydsh phone-pair fragment link on a loopback host", () => {
    expect(
      splitAgentUrl("http://localhost:43181/app/pair#A73AlEJfFj_2ngG9FJVvwQ"),
    ).toEqual({
      base: "http://127.0.0.1:43181/",
      pairing: "http://127.0.0.1:43181/app/pair#A73AlEJfFj_2ngG9FJVvwQ",
      invalid: false,
      deepLink: false,
    });
  });

  it("parses an ohmydsh app deep link (QR payload) into a web pairing link", () => {
    expect(
      splitAgentUrl(
        "ohmydsh://pair?u=https%3A%2F%2Fbrian-desktop.mastodon-moth.ts.net&c=A73AlEJfFj_2ngG9FJVvwQ",
      ),
    ).toEqual({
      base: "https://brian-desktop.mastodon-moth.ts.net/",
      pairing:
        "https://brian-desktop.mastodon-moth.ts.net/app/pair#A73AlEJfFj_2ngG9FJVvwQ",
      invalid: false,
      deepLink: true,
    });
  });

  it("pulls a pairing link out of pasted DSH terminal output", () => {
    expect(
      splitAgentUrl(
        "dsh web: http://127.0.0.1:43080/?token=s3cret (this token rotates)",
      ),
    ).toEqual({
      base: "http://127.0.0.1:43080/",
      pairing: "http://127.0.0.1:43080/?token=s3cret",
      invalid: false,
      deepLink: false,
    });
    expect(
      splitAgentUrl(
        "\u001b[36mhttps://host.ts.net/app/pair#A73AlEJfFj_2ngG9FJVvwQ\u001b[0m",
      ),
    ).toEqual({
      base: "https://host.ts.net/",
      pairing: "https://host.ts.net/app/pair#A73AlEJfFj_2ngG9FJVvwQ",
      invalid: false,
      deepLink: false,
    });
  });

  it("normalises a localhost pairing link to the 127.0.0.1 origin", () => {
    expect(splitAgentUrl("http://localhost:43080/?token=x")).toEqual({
      base: "http://127.0.0.1:43080/",
      pairing: "http://127.0.0.1:43080/?token=x",
      invalid: false,
      deepLink: false,
    });
  });

  it("keeps a non-pairing path on a plain base URL", () => {
    expect(splitAgentUrl("http://127.0.0.1:43080/admin/")).toEqual({
      base: "http://127.0.0.1:43080/admin/",
      pairing: null,
      invalid: false,
    });
  });

  it("derives the serve URL: captured authority wins, DNS sshHost falls back with the agent port", () => {
    expect(
      serveUrlForForward({
        startTailscaleServe: true,
        sshHost: "aspereo-gpu",
        remotePort: 43080,
        serveNodeName: "aspereo-gpu.mastodon-moth.ts.net:43080",
      }),
    ).toBe("https://aspereo-gpu.mastodon-moth.ts.net:43080");
    expect(
      serveUrlForForward({
        startTailscaleServe: true,
        sshHost: "aspereo-gpu.mastodon-moth.ts.net",
        remotePort: 40576,
        serveNodeName: null,
      }),
    ).toBe("https://aspereo-gpu.mastodon-moth.ts.net:40576");
    // Port 443 is the implied default and stays elided.
    expect(
      serveUrlForForward({
        startTailscaleServe: true,
        sshHost: "aspereo-gpu.mastodon-moth.ts.net",
        remotePort: 443,
        serveNodeName: null,
      }),
    ).toBe("https://aspereo-gpu.mastodon-moth.ts.net");
  });

  it("shows no serve URL when disabled, or the host is an IP literal", () => {
    expect(
      serveUrlForForward({
        startTailscaleServe: false,
        sshHost: "aspereo-gpu.mastodon-moth.ts.net",
        remotePort: 43080,
        serveNodeName: "aspereo-gpu.mastodon-moth.ts.net:43080",
      }),
    ).toBeNull();
    expect(
      serveUrlForForward({
        startTailscaleServe: true,
        sshHost: "100.103.120.10",
        remotePort: 43080,
        serveNodeName: null,
      }),
    ).toBeNull();
    expect(
      serveUrlForForward({
        startTailscaleServe: true,
        sshHost: "fd7a:115c:a1e0::2637:780c",
        remotePort: 43080,
        serveNodeName: null,
      }),
    ).toBeNull();
  });

  it("rejects missing-port loopback, credentialed, non-http and malformed links", () => {
    for (const bad of [
      "",
      "http://127.0.0.1/",
      "http://user:pw@127.0.0.1:43080/",
      "ftp://127.0.0.1:43080/",
      "https://brian-desktop.mastodon-moth.ts.net/app/pair",
      "ohmydsh://pair?u=http%3A%2F%2F127.0.0.1%3A43181",
      "ohmydsh://pair?u=javascript%3Aalert(1)&c=A73AlEJfFj_2ngG9FJVvwQ",
    ]) {
      expect(splitAgentUrl(bad).invalid, bad).toBe(true);
    }
  });
});
