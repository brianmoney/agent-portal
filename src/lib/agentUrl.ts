/**
 * Split what a person pastes into an agent URL into the saved base URL and a
 * one-time launch/pairing link (PLAN.md §4.1).
 *
 * Supported pairing links:
 * - DSH launch token:      `http(s)://host:port/?token=…` (query carries the token)
 * - OpenCode pair:         `http(s)://host:port/auth/connect/<code>`
 * - DSH lan-pair:          `http(s)://host:port/pair-accept?pair=<token>`
 * - DSH short code:        `http(s)://host:port/p/<digits>` (dsh-lan-pair style)
 * - ohmydsh phone plugin:  `https://<tailnet-host>/app/pair#<code>` (fragment!)
 * - ohmydsh app deep link: `ohmydsh://pair?u=<origin>&c=<code>` (QR payload)
 *
 * A pairing link is opened once in the canvas but never persisted: only a
 * base URL (no query, fragment or pairing path) is saved. The base may be
 * loopback (`http://127.0.0.1:<port>/`) or a tailnet host exported by the
 * agent / used in its pairing link (`https://<host>/`). Loopback sessions
 * still normalise `localhost` to `127.0.0.1` because cookies are
 * origin-scoped; loopback URLs must carry their explicit local port.
 */
export interface SplitAgentUrl {
  /** Base URL to save (no query, fragment or pairing path). */
  base: string;
  /** Full pairing/sign-in link to load once, or null when none was pasted. */
  pairing: string | null;
  /** Input is not a usable http(s) URL / pairing link. */
  invalid: boolean;
  /** Input is an ohmydsh app deep link (`ohmydsh://pair?...`). */
  deepLink?: boolean;
}

const PAIRING_PATH =
  /^\/(?:auth(?:\/|$)|pair(?:-accept|-session)?(?:\/|$)|login(?:\/|$)|p(?:\/|$))/i;
const PWA_PAIR_PATH = /\/app\/pair\/?$/i;
const PWA_CODE = /^[A-Za-z0-9_-]{16,64}$/;

function cleanHost(hostname: string): string {
  return hostname.toLowerCase().replace(/^\[|\]$/g, "");
}

function isLoopbackHost(hostname: string): boolean {
  const h = cleanHost(hostname);
  return h === "127.0.0.1" || h === "localhost" || h === "::1";
}

/** Tailscale MagicDNS names (`<host>.<tailnet>.ts.net`). Serve on these is
 * TLS-only: a plaintext http:// request earns "400 Client sent an HTTP
 * request to an HTTPS server", so http bases for ts.net hosts are upgraded
 * to https (pairing links copied from a loopback `dsh web` line otherwise
 * save a permanently-broken http://…ts.net:port base). */
function isTailnetHost(hostname: string): boolean {
  return cleanHost(hostname).endsWith(".ts.net");
}

function originRoot(url: URL): URL {
  const base = new URL(url.toString());
  base.pathname = "/";
  base.search = "";
  base.hash = "";
  return base;
}

/** Parse an `ohmydsh://pair?u=<origin>&c=<code>` app deep link. */
function parseOhmydshDeepLink(raw: string): SplitAgentUrl {
  let url: URL;
  try {
    url = new URL(raw);
  } catch {
    return { base: "", pairing: null, invalid: true };
  }
  const originRaw = url.searchParams.get("u");
  const code = url.searchParams.get("c");
  if (
    url.protocol !== "ohmydsh:" ||
    url.hostname !== "pair" ||
    !originRaw ||
    !code ||
    !PWA_CODE.test(code)
  ) {
    return { base: "", pairing: null, invalid: true };
  }
  let origin: URL;
  try {
    origin = new URL(originRaw);
  } catch {
    return { base: "", pairing: null, invalid: true };
  }
  if (origin.protocol !== "http:" && origin.protocol !== "https:") {
    return { base: "", pairing: null, invalid: true };
  }
  if (origin.username !== "" || origin.password !== "") {
    return { base: "", pairing: null, invalid: true };
  }
  // The code is redeemed against the issuing origin at the ohmydsh-pwa web
  // pairing route; the `ohmydsh://` deep link is not browser-loadable, so the
  // canvas loads the equivalent web link once.
  const pairing = new URL(origin);
  pairing.pathname = "/app/pair";
  pairing.search = "";
  pairing.hash = `#${code}`;
  return {
    base: originRoot(origin).toString(),
    pairing: pairing.toString(),
    invalid: false,
    deepLink: true,
  };
}

/** Pull the URL out of pasted terminal text (e.g. a DSH "dsh web: http://…"
 * line or a link with ANSI colour codes). */
function extractLink(text: string): string {
  const clean = text.replace(/\u001b\[[0-9;]*m/g, "").trim();
  const match = clean.match(/(?:https?|ohmydsh):\/\/[^\s"'<>]+/i);
  return match ? match[0] : clean;
}

export function splitAgentUrl(raw: string): SplitAgentUrl {
  const trimmed = extractLink(raw);
  if (trimmed === "") return { base: "", pairing: null, invalid: true };

  // ohmydsh phone-pair plugin QR payload: `ohmydsh://pair?u=…&c=…`.
  if (/^ohmydsh:/i.test(trimmed)) {
    return parseOhmydshDeepLink(trimmed);
  }

  const firstPart = trimmed.split("/")[0].toLowerCase();
  const looksLoopback =
    firstPart.startsWith("127.") ||
    firstPart.startsWith("localhost") ||
    firstPart.startsWith("[::1]") ||
    firstPart.startsWith("::1");
  const withScheme = trimmed.includes("://")
    ? trimmed
    : `${looksLoopback ? "http" : "https"}://${trimmed}`;
  let parsed: URL;
  try {
    parsed = new URL(withScheme);
  } catch {
    return { base: trimmed, pairing: null, invalid: true };
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    return { base: trimmed, pairing: null, invalid: true };
  }
  if (parsed.username !== "" || parsed.password !== "") {
    return { base: trimmed, pairing: null, invalid: true };
  }

  const loopbackHost = isLoopbackHost(parsed.hostname);
  if (loopbackHost && parsed.port === "") {
    return { base: trimmed, pairing: null, invalid: true };
  }

  const normalised = new URL(parsed.toString());
  // Tailnet (Serve) hosts are TLS-only — upgrade http bases (and pairing
  // links) to https so probes and opens don't earn Serve's plaintext-400.
  if (normalised.protocol === "http:" && isTailnetHost(normalised.hostname)) {
    normalised.protocol = "https:";
  }
  if (normalised.hostname.toLowerCase() === "localhost") {
    normalised.hostname = "127.0.0.1";
  }

  const path = normalised.pathname.replace(/\/+$/, "") || "/";
  const hash = normalised.hash.replace(/^#/, "");

  // ohmydsh phone-pair plugin web link: `https://<host>/app/pair#<code>`.
  // The code lives in the fragment, which never reaches the server; it is read
  // from the pasted text and loaded once in the canvas.
  if (PWA_PAIR_PATH.test(normalised.pathname)) {
    if (!PWA_CODE.test(hash)) {
      return { base: trimmed, pairing: null, invalid: true };
    }
    return {
      base: originRoot(normalised).toString(),
      pairing: normalised.toString(),
      invalid: false,
      deepLink: false,
    };
  }

  const hasPairingPart =
    normalised.search !== "" || hash !== "" || PAIRING_PATH.test(path);

  if (!hasPairingPart) {
    return { base: normalised.toString(), pairing: null, invalid: false };
  }

  // Any http(s) link with a query/fragment/pairing path is treated as a
  // one-time pairing link: load it as-is, save only its origin root base.
  return {
    base: originRoot(normalised).toString(),
    pairing: normalised.toString(),
    invalid: false,
    deepLink: false,
  };
}

/** Minimal forward shape for serve-URL derivation (display only). */
export interface ServeForwardLike {
  startTailscaleServe: boolean;
  sshHost: string;
  remotePort: number;
  serveNodeName?: string | null;
}

/**
 * Display URL for a forward's ensured `tailscale serve`
 * (`https://<node>[:<remotePort>]` — the agent is served on its own port so
 * several agents can share one host), or `null` when the forward does not
 * start a serve or no node name can be known. Prefers the authority the
 * backend captured from the host; falls back to a DNS-looking sshHost plus
 * this forward's remote port (an IP or bastion alias proves nothing, so
 * those yield `null` until the first successful ensure captures the real
 * name).
 */
export function serveUrlForForward(f: ServeForwardLike): string | null {
  if (!f.startTailscaleServe) return null;
  const captured = f.serveNodeName?.trim();
  if (captured) return `https://${captured}`;
  const host = f.sshHost.trim();
  if (!host || /\s/.test(host)) return null;
  if (/^\d{1,3}(\.\d{1,3}){3}$/.test(host)) return null; // IPv4 literal
  if (host.includes(":")) return null; // IPv6 literal (or host:port sloppiness)
  return f.remotePort === 443
    ? `https://${host}`
    : `https://${host}:${f.remotePort}`;
}
