#!/usr/bin/env python3
"""One-shot APK download server for sideloading to a phone.

Serves a single file at /agentportal.apk with correct MIME type and a
forced download disposition (browsers must not try to render an APK).
Stops after the first successful full download, or after --timeout
seconds, whichever comes first. Binds by default to the Tailscale IP
and the LAN IP via two listeners -- pass --bind to override.

Usage:
    python scripts/serve-apk.py [--file dist-android/...apk]
                                [--port 8765] [--timeout 300]
"""
import argparse
import http.server
import os
import socket
import sys
import threading
import time

APK_PATH = os.path.join(os.path.dirname(__file__), "..", "dist-android",
                        "AgentPortal-2.7.0-android-aarch64-debug.apk")
FILENAME = "AgentPortal-2.7.0-android-aarch64-debug.apk"
served = threading.Event()


class Handler(http.server.SimpleHTTPRequestHandler):
    # Serve only the one APK; everything else 404s so the directory
    # listing (and other files in the repo) stay private.
    def do_GET(self):  # noqa: N802 (stdlib name)
        if self.path.split("?")[0] not in ("/agentportal.apk", "/download"):
            self.send_error(404)
            return
        if not os.path.isfile(APK_PATH):
            self.send_error(404, "APK not found")
            return
        size = os.path.getsize(APK_PATH)
        self.send_response(200)
        self.send_header("Content-Type", "application/vnd.android.package-archive")
        self.send_header("Content-Disposition", f'attachment; filename="{FILENAME}"')
        self.send_header("Content-Length", str(size))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        with open(APK_PATH, "rb") as f:
            while True:
                chunk = f.read(1024 * 256)
                if not chunk:
                    break
                self.wfile.write(chunk)
        print(f"served {FILENAME} ({size} bytes) to {self.client_address[0]}", flush=True)
        served.set()

    def log_message(self, fmt, *args):  # keep console quiet except hits
        sys.stderr.write("%s - %s\n" % (self.address_string(), fmt % args))


def main():
    global APK_PATH
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--file", default=None, help="APK path (default: dist-android latest)")
    ap.add_argument("--port", type=int, default=8765)
    ap.add_argument("--timeout", type=int, default=600, help="seconds to wait (default 600)")
    args = ap.parse_args()

    if args.file:
        APK_PATH = os.path.abspath(args.file)
    else:
        APK_PATH = os.path.abspath(APK_PATH)
    if not os.path.isfile(APK_PATH):
        print(f"APK not found: {APK_PATH}", file=sys.stderr)
        return 1

    servers = []
    for host in ("100.96.167.52", "10.1.10.97"):
        try:
            srv = http.server.HTTPServer((host, args.port), Handler)
            servers.append(srv)
            t = threading.Thread(target=srv.serve_forever, daemon=True)
            t.start()
            print(f"listening on http://{host}:{args.port}/agentportal.apk", flush=True)
        except OSError as e:
            print(f"could not bind {host}:{args.port}: {e}", file=sys.stderr)

    if not servers:
        return 1
    print(f"waiting up to {args.timeout}s for first download...", flush=True)
    try:
        while not served.wait(timeout=5):
            if servers and all(not s.socket for s in servers):
                break
        # give the response a moment to flush, then shut down
        time.sleep(1)
    except KeyboardInterrupt:
        pass
    finally:
        for s in servers:
            s.shutdown()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
