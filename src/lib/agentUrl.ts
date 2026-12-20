/**
 * Split what a person pastes into an agent URL into the saved base URL and a
 * one-time launch/pairing link (PLAN.md §4.1).
 *
 * - A plain base URL is saved as-is (with `localhost` → `127.0.0.1`).
 * - A link with a query/fragment (DSH `?token=…`) or a pairing path
 *   (OpenCode `/auth/connect/<code>`) is treated as a pairing link: the saved
 *   base is its origin, and the full link is kept only in memory to load once.
 *   A token or pairing link is never persisted (PLAN.md §3.5).
 */
export interface SplitAgentUrl {
  /** Loopback base URL to save (no query, fragment or pairing path). */
  base: string;
  /** Full pairing/sign-in link to load once, or null when none was pasted. */
  pairing: string | null;
  /** Input is not a usable http(s) loopback URL with an explicit port. */
  invalid: boolean;
}

const PAIRING_PATH =
  /^\/(?:auth(?:\/|$)|pair(?:-accept)?(?:\/|$)|login(?:\/|$))/i;

export function splitAgentUrl(raw: string): SplitAgentUrl {
  const trimmed = raw.trim();
  if (trimmed === "") return { base: "", pairing: null, invalid: true };

  const withScheme = trimmed.includes("://") ? trimmed : `http://${trimmed}`;
  let parsed: URL;
  try {
    parsed = new URL(withScheme);
  } catch {
    return { base: trimmed, pairing: null, invalid: true };
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    return { base: trimmed, pairing: null, invalid: true };
  }
  const hostname = parsed.hostname.toLowerCase();
  if (hostname !== "127.0.0.1" && hostname !== "localhost") {
    return { base: trimmed, pairing: null, invalid: true };
  }
  if (parsed.port === "") {
    return { base: trimmed, pairing: null, invalid: true };
  }
  if (parsed.username !== "" || parsed.password !== "") {
    return { base: trimmed, pairing: null, invalid: true };
  }

  const normalised = new URL(parsed.toString());
  normalised.hostname = "127.0.0.1";

  const isPairing =
    normalised.search !== "" ||
    normalised.hash !== "" ||
    PAIRING_PATH.test(normalised.pathname);
  if (!isPairing) {
    return { base: normalised.toString(), pairing: null, invalid: false };
  }

  const pairing = normalised.toString();
  const base = new URL(normalised.toString());
  base.pathname = "/";
  base.search = "";
  base.hash = "";
  return { base: base.toString(), pairing, invalid: false };
}
