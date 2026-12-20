// Spike test agent ("dummy agent") for exercising the Agent Portal canvas.
// Emulates the sign-in shape of the real agents: an HttpOnly cookie gates the
// content, and a one-time-looking link sets a long-lived session cookie.
//
//   node scripts/spike-dummy.mjs
//
// Then, in the Agent Portal window's Agents tab, open:
//   http://127.0.0.1:43181/             -> "DUMMY AGENT — SIGNED OUT"
//   http://127.0.0.1:43181/login         -> sets the cookie, shows SIGNED IN
// Reload or restart the app: the session should persist (WebView profile).
//
// Requests are logged (without secrets) to %TEMP%\agent-portal-dummy.log so a
// spike run can be verified afterwards even if the window was not visible.
import http from "node:http";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const port = Number(process.env.SPIKE_PORT ?? 43181);
const logFile = path.join(os.tmpdir(), "agent-portal-dummy.log");

function log(line) {
  try {
    fs.appendFileSync(logFile, `${new Date().toISOString()} ${line}\n`);
  } catch {
    // logging must never break the server
  }
}

http
  .createServer((req, res) => {
    const cookie = req.headers.cookie || "";
    const signedIn = /(?:^|;\s*)agent_session=ok(?:;|$)/.test(cookie);
    log(`${req.method} ${req.url} session=${signedIn ? "ok" : "none"}`);

    if (req.url.startsWith("/login")) {
      res.writeHead(302, {
        "Set-Cookie": "agent_session=ok; Path=/; Max-Age=31536000; HttpOnly; SameSite=Lax",
        Location: "/",
      });
      res.end();
      return;
    }
    if (req.url.startsWith("/logout")) {
      res.writeHead(302, {
        "Set-Cookie": "agent_session=; Path=/; Max-Age=0",
        Location: "/",
      });
      res.end();
      return;
    }

    res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
    res.end(`<!doctype html>
<html>
<head>
<meta charset="utf-8">
<title>Dummy Agent</title>
<style>
  body { font-family: system-ui, sans-serif; margin: 0; display: grid; place-items: center; height: 100vh;
         background: ${signedIn ? "#0b3d2e" : "#4a1212"}; color: #f5f5f4; }
  main { text-align: center; padding: 32px; }
  h1 { font-size: 44px; margin: 0 0 12px; }
  p { font-size: 20px; opacity: .88; }
  a { display: inline-block; margin-top: 24px; padding: 14px 28px; border-radius: 10px; font-size: 22px;
      background: #f5f5f4; color: #111; text-decoration: none; font-weight: 600; }
  code { font-size: 18px; }
</style>
</head>
<body>
  <main>
    <h1>${signedIn ? "DUMMY AGENT — SIGNED IN" : "DUMMY AGENT — SIGNED OUT"}</h1>
    <p>Origin: <code>${req.headers.host}</code></p>
    ${
      signedIn
        ? `<p>The session cookie was accepted. Reload or restart the app to test persistence.</p>
           <a href="/logout">Sign out</a>`
        : `<p>No session cookie yet. Open the pairing link to sign in.</p>
           <a href="/login">Sign in (pairing link)</a>`
    }
  </main>
</body>
</html>`);
  })
  .listen(port, "127.0.0.1", () => {
    log(`listening on http://127.0.0.1:${port}`);
    console.log(`dummy agent on http://127.0.0.1:${port}`);
    console.log(`requests logged to ${logFile}`);
  });
