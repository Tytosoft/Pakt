"""SIEM substitute for the test instance: accepts syslog over TCP (RFC 5424 with length prefix, port 6514) and
a webhook (POST /hook with "Authorization: Bearer siem-test", port 8080).

    GET /stats        test: count and the latest entries of both paths
    GET /update.json  update feed relative to the installed version PAKT_VERSION (X.Y.Z): security update
                      X.Y.(Z+1), new series X.(Y+1).0 (also a security update), preview X.(Y+2).0-rc.1

Runs in the test instance's container (tools/test-stack.sh), for tests only.
"""

import json
import os
import socketserver
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

LOCK = threading.Lock()
WEBHOOK = []
SYSLOG = []
REJECTED = [0]

# Same calculation as in api-test.py (test_versions).
_major, _minor, _patch = (int(x) for x in os.environ.get("PAKT_VERSION", "1.0.0").split("-")[0].split(".")[:3])
INSTALLED = f"{_major}.{_minor}.{_patch}"
FIX = f"{_major}.{_minor}.{_patch + 1}"
NEXT = f"{_major}.{_minor + 1}.0"
PREVIEW = f"{_major}.{_minor + 2}.0-rc.1"


class Hook(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, status, body):
        data = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        raw = self.rfile.read(length)
        if self.path != "/hook" or self.headers.get("Authorization") != "Bearer siem-test":
            with LOCK:
                REJECTED[0] += 1
            return self.reply(401, {"error": "unauthorized"})
        events = json.loads(raw)
        with LOCK:
            WEBHOOK.extend(events)
        self.reply(200, {"ok": len(events)})

    def do_GET(self):
        if self.path == "/update.json":
            return self.reply(200, {"latest": NEXT, "channels": {"stable": NEXT, "preview": PREVIEW},
                                    "url": f"registry.example/pakt:{NEXT}", "security": True, "versions": [
                {"version": PREVIEW, "date": "2027-01-10", "channel": "preview", "notes": ["Vorschau: neue Funktion"]},
                {"version": NEXT, "date": "2026-12-15", "security": True, "supported_until": "2027-12-15", "notes": ["Testeintrag: schließt eine Lücke"]},
                {"version": FIX, "date": "2026-12-15", "security": True, "supported_until": "2027-11-30", "notes": [f"Sicherheitsupdate für {_major}.{_minor}"]},
                {"version": INSTALLED, "date": "2026-11-22", "security": True, "supported_until": "2027-11-30", "notes": ["installiert"]}]})
        if self.path == "/stats":
            with LOCK:
                return self.reply(200, {"webhook": len(WEBHOOK), "syslog": len(SYSLOG), "rejected": REJECTED[0],
                                        "webhook_last": WEBHOOK[-20:], "syslog_last": SYSLOG[-20:]})
        self.reply(404, {})


class Syslog(socketserver.StreamRequestHandler):
    def handle(self):
        data = self.rfile.read()
        pos = 0
        # Octet counting: "<length> <message>" one after another.
        while pos < len(data):
            space = data.index(b" ", pos)
            size = int(data[pos:space])
            message = data[space + 1:space + 1 + size].decode("utf-8")
            pos = space + 1 + size
            with LOCK:
                SYSLOG.append(message)


class Tcp(socketserver.ThreadingTCPServer):
    allow_reuse_address = True


threading.Thread(target=Tcp(("0.0.0.0", 6514), Syslog).serve_forever, daemon=True).start()
ThreadingHTTPServer(("0.0.0.0", 8080), Hook).serve_forever()
