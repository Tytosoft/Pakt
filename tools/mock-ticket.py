"""Ticket system for the test instance: speaks the part of the Jira REST API that Pakt uses.

    POST /rest/api/2/issue           creates a ticket (basic auth required)
    GET  /rest/api/2/issue/<key>     status of the ticket
    POST /test/close/<key>?r=Done    test: close ticket (r=Won't Do: rejected)
    GET  /test/issues                test: all tickets

Runs in the test instance's container (tools/test-stack.sh), for tests only.
"""

import base64
import json
import threading
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ISSUES = {}
LOCK = threading.Lock()
EXPECTED = "Basic " + base64.b64encode(b"pakt:testtoken").decode()


class Handler(BaseHTTPRequestHandler):
    def reply(self, status, body):
        data = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def authorized(self):
        return self.headers.get("Authorization") == EXPECTED

    def do_GET(self):
        path = urllib.parse.urlparse(self.path).path
        if path == "/test/issues":
            with LOCK:
                return self.reply(200, list(ISSUES.values()))
        if path.startswith("/rest/api/2/project/"):
            return self.reply(200, {"key": path.rsplit("/", 1)[1]}) if self.authorized() else self.reply(401, {})
        if path.startswith("/rest/api/2/issue/"):
            if not self.authorized():
                return self.reply(401, {"errorMessages": ["unauthorized"]})
            key = path.rsplit("/", 1)[1]
            with LOCK:
                issue = ISSUES.get(key)
            if not issue:
                return self.reply(404, {"errorMessages": ["not found"]})
            done = issue["status"] == "Done"
            return self.reply(200, {"key": key, "fields": {
                "status": {"name": issue["status"], "statusCategory": {"key": "done" if done else "indeterminate"}},
                "resolution": {"name": issue["resolution"]} if done else None,
            }})
        self.reply(404, {})

    def do_POST(self):
        url = urllib.parse.urlparse(self.path)
        length = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(length) if length else b""
        if url.path == "/rest/api/2/issue":
            if not self.authorized():
                return self.reply(401, {"errorMessages": ["unauthorized"]})
            fields = json.loads(raw or b"{}").get("fields", {})
            with LOCK:
                key = f"{fields.get('project', {}).get('key', 'X')}-{len(ISSUES) + 1}"
                ISSUES[key] = {"key": key, "summary": fields.get("summary", ""), "description": fields.get("description", ""),
                               "status": "Open", "resolution": ""}
            return self.reply(201, {"id": str(len(ISSUES)), "key": key, "self": f"/rest/api/2/issue/{key}"})
        if url.path.startswith("/test/close/"):
            key = url.path.rsplit("/", 1)[1]
            resolution = urllib.parse.parse_qs(url.query).get("r", ["Done"])[0]
            with LOCK:
                if key not in ISSUES:
                    return self.reply(404, {})
                ISSUES[key]["status"] = "Done"
                ISSUES[key]["resolution"] = resolution
            return self.reply(200, ISSUES[key])
        self.reply(404, {})

    def log_message(self, *args):
        pass


ThreadingHTTPServer(("0.0.0.0", 8080), Handler).serve_forever()
